// SPDX-FileCopyrightText: Cadasto B.V.
// SPDX-License-Identifier: BUSL-1.1

//! `GET {base}/operator/persons` and `POST {base}/operator/persons/filter`:
//! every person, the latest change first (`docs/architecture.md` §12.4).
//!
//! The query string carries only filters that identify no one (a domain, a
//! state, whether two numbers are held, a number many hold, the page); the text that may name someone is posted. Each row
//! shows the name, birth date and sex the PDQm Supplier serves, the live
//! records and their domains, and the time the person last changed, which
//! `pix.person.changed_at` keeps. A page records a `view` steward action
//! and a BALP Patient Query per person it shows, or one Query record when
//! it shows none, before it answers. No specification governs the list:
//! our own design.

use std::collections::BTreeMap;

use axum::extract::Request;
use axum::response::Response;
use ferropix_operator_api::patient::DomainRef;
use ferropix_operator_api::persons::{PersonFilter, PersonQuery, PersonRow, PersonState, Persons};
use http::StatusCode;
use sqlx::{PgConnection, Postgres, QueryBuilder};
use uuid::Uuid;

use crate::operator::listing::{Page, Text};
use crate::operator::person::UTC;
use crate::operator::{
    Operator, OperatorError, demographics, domain_kind, shared_numbers, snapshot, wire,
};
use crate::outcome;
use crate::pdqm::patient::shown;
use crate::problem::{self, Kind};
use crate::store::{held, record};

/// The filters a request names, read from its query or its body.
#[derive(Debug, Default)]
struct Filters {
    /// The domain's system.
    domain: Option<String>,
    /// The state.
    state: Option<PersonState>,
    /// Whether only persons that hold two different numbers are listed.
    two_numbers: bool,
    /// The number many persons hold whose holders alone are listed.
    shared_number: Option<Uuid>,
    /// The text.
    text: Option<Text>,
}

/// What a filter by a number's id is told when it is no id.
const NOT_A_NUMBER_ID: &str = "shared_number is not the id of a number";

/// Reads the id of a number a filter names, none when it names none.
fn number(id: Option<&str>) -> Result<Option<Uuid>, ()> {
    id.map(|id| wire::uuid(id).ok_or(())).transpose()
}

/// Answers `GET {base}/operator/persons`.
pub async fn list(operator: &Operator, request: Request) -> Response {
    let (parts, _body) = request.into_parts();
    let query: PersonQuery = match wire::query(&parts) {
        Ok(query) => query,
        Err(refused) => return *refused,
    };
    let Ok(shared_number) = number(query.shared_number.as_deref()) else {
        return problem::refuse(Kind::InvalidRequest, NOT_A_NUMBER_ID);
    };
    let filters = Filters {
        domain: query.domain,
        state: query.state,
        two_numbers: query.two_numbers,
        shared_number,
        text: None,
    };
    let page = Page::of(query.offset, query.limit);
    answer(operator, &parts, None, &filters, page).await
}

/// Answers `POST {base}/operator/persons/filter`.
pub async fn filter(operator: &Operator, request: Request) -> Response {
    let (parts, body) = request.into_parts();
    let (posted, bytes) = match wire::posted::<PersonFilter>(&parts, body).await {
        Ok(posted) => posted,
        Err(refused) => return *refused,
    };
    let Ok(shared_number) = number(posted.shared_number.as_deref()) else {
        return problem::refuse(Kind::InvalidRequest, NOT_A_NUMBER_ID);
    };
    let filters = Filters {
        domain: posted.domain,
        state: posted.state,
        two_numbers: posted.two_numbers,
        shared_number,
        text: Text::read(&posted.text),
    };
    let page = Page::of(posted.offset, posted.limit);
    answer(operator, &parts, Some(&bytes), &filters, page).await
}

/// Reads the page, records what it shows and answers it.
async fn answer(
    operator: &Operator,
    parts: &http::request::Parts,
    body: Option<&[u8]>,
    filters: &Filters,
    page: Page,
) -> Response {
    let persons = match read(operator, filters, page).await {
        Ok(persons) => persons,
        Err(error) => return wire::failed(&error),
    };
    let shown: Vec<&str> = persons.rows.iter().map(|row| row.id.as_str()).collect();
    if let Err(refused) = wire::record_shown(operator, parts, body, &shown).await {
        return *refused;
    }
    outcome::body(StatusCode::OK, &persons, wire::JSON)
}

/// Pushes the conditions of `filters` on the person `p` and its served row
/// `s`, with `single` the domains that give a person one number.
fn push_filters(query: &mut QueryBuilder<Postgres>, filters: &Filters, single: &[Uuid]) {
    query.push(" WHERE true");
    match filters.state {
        Some(PersonState::Active) => query.push(" AND s.person_id IS NOT NULL"),
        Some(PersonState::Inactive) => {
            query.push(" AND p.status = 'active' AND s.person_id IS NULL")
        }
        Some(PersonState::Merged) => query.push(" AND p.status = 'merged'"),
        None => query,
    };
    if let Some(domain) = &filters.domain {
        query.push(
            " AND EXISTS (SELECT 1 FROM pix.link l
               JOIN pix.source_record r ON r.id = l.record_id
               JOIN pix.identifier_domain d ON d.id = r.domain_id
               WHERE l.person_id = p.id AND upper_inf(l.valid) AND r.active
                 AND r.removed_at IS NULL AND d.retired_at IS NULL AND d.system = ",
        );
        query.push_bind(domain.clone());
        query.push(")");
    }
    if filters.two_numbers {
        query.push(" AND p.id IN (");
        held::push_holding_two(query, single);
        query.push(")");
    }
    if let Some(number) = filters.shared_number {
        query.push(" AND p.id IN (");
        shared_numbers::push_holders(query, number);
        query.push(")");
    }
    if let Some(text) = &filters.text {
        query.push(" AND ");
        text.push_person(query, "p.id");
    }
}

/// One person of a page as the store holds it.
#[derive(sqlx::FromRow)]
struct Row {
    id: Uuid,
    status: String,
    live: bool,
    changed_at: String,
    demographics: Option<String>,
}

/// Reads the page of persons `filters` admit.
async fn read(
    operator: &Operator,
    filters: &Filters,
    page: Page,
) -> Result<Persons, OperatorError> {
    let mut snapshot = snapshot(&operator.store).await?;
    let single: Vec<Uuid> = if filters.two_numbers {
        record::single_domains(&record::domains(&mut *snapshot).await?)
            .into_iter()
            .collect()
    } else {
        Vec::new()
    };
    let mut count: QueryBuilder<Postgres> = QueryBuilder::new(
        "SELECT count(*) FROM pix.person p
         LEFT JOIN pix.person_served s ON s.person_id = p.id",
    );
    push_filters(&mut count, filters, &single);
    let total: i64 = count.build_query_scalar().fetch_one(&mut *snapshot).await?;
    let mut rows: QueryBuilder<Postgres> = QueryBuilder::new(format!(
        "SELECT p.id, p.status, s.person_id IS NOT NULL AS live,
                to_char(p.changed_at AT TIME ZONE 'UTC', '{UTC}') AS changed_at,
                (SELECT ({shown})::text
                 FROM pix.source_record r
                 JOIN pix.source_record_version v ON v.record_id = r.id AND v.version = r.head_version
                 WHERE r.id = s.record_id) AS demographics
         FROM pix.person p
         LEFT JOIN pix.person_served s ON s.person_id = p.id",
        shown = shown!(),
    ));
    push_filters(&mut rows, filters, &single);
    rows.push(" ORDER BY p.changed_at DESC, p.id DESC LIMIT ");
    rows.push_bind(i64::from(page.limit));
    rows.push(" OFFSET ");
    rows.push_bind(i64::from(page.offset));
    let rows: Vec<Row> = rows.build_query_as().fetch_all(&mut *snapshot).await?;
    let ids: Vec<Uuid> = rows.iter().map(|row| row.id).collect();
    let mut held = held(&mut snapshot, &ids).await?;
    snapshot.commit().await?;
    let total = crate::operator::count(total);
    let next = page.next(rows.len(), total);
    let rows = rows
        .into_iter()
        .map(|row| {
            let (records, domains) = held.remove(&row.id).unwrap_or_default();
            Ok(PersonRow {
                id: row.id.to_string(),
                state: match (row.status.as_str(), row.live) {
                    ("merged", _) => PersonState::Merged,
                    ("active", true) => PersonState::Active,
                    ("active", false) => PersonState::Inactive,
                    _ => return Err(OperatorError::Unadmitted("person status")),
                },
                summary: demographics::summary(row.demographics.as_deref())?,
                records,
                domains,
                changed_at: row.changed_at,
            })
        })
        .collect::<Result<Vec<_>, OperatorError>>()?;
    Ok(Persons {
        total,
        offset: page.offset,
        next,
        rows,
    })
}

/// The live records of each of `persons`: how many, and their domains by
/// system, a retired one included, whose records the person still holds.
async fn held(
    connection: &mut PgConnection,
    persons: &[Uuid],
) -> Result<BTreeMap<Uuid, (u64, Vec<DomainRef>)>, OperatorError> {
    let rows: Vec<(Uuid, Uuid, String, String, String, i64)> = sqlx::query_as(
        "SELECT l.person_id, d.id, d.system, d.name, d.kind, count(*)
         FROM pix.link l
         JOIN pix.source_record r ON r.id = l.record_id
         JOIN pix.identifier_domain d ON d.id = r.domain_id
         WHERE l.person_id = ANY($1) AND upper_inf(l.valid) AND r.active
           AND r.removed_at IS NULL
         GROUP BY l.person_id, d.id
         ORDER BY l.person_id, d.system",
    )
    .bind(persons)
    .fetch_all(&mut *connection)
    .await?;
    let mut held: BTreeMap<Uuid, (u64, Vec<DomainRef>)> = BTreeMap::new();
    for (person, domain, system, name, kind, records) in rows {
        let entry = held.entry(person).or_default();
        entry.0 = entry.0.saturating_add(crate::operator::count(records));
        entry.1.push(DomainRef {
            id: domain.to_string(),
            system,
            name,
            kind: domain_kind(&kind)?,
        });
    }
    Ok(held)
}
