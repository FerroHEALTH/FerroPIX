// SPDX-FileCopyrightText: Cadasto B.V.
// SPDX-License-Identifier: BUSL-1.1

//! The persons that hold two different numbers where a person has one.
//!
//! `GET {base}/operator/persons/two-numbers` counts them, the persons list
//! filters on them, and a person's document names the numbers with the
//! domains whose records state them. No match, link or merge a steward makes
//! joins two such persons any more (`docs/architecture.md` §5.1), but a
//! Source's own merge still does, a Source may change the number of a record
//! already linked, and a store may hold such a person from before.
//!
//! The numbers are compared by their HMAC, so the count and the list open no
//! sealed value; only the person's document opens those it masks. The count
//! names no person, so it records no view. It reads every record's head, so
//! the console asks for it apart from the dashboard. No specification governs
//! the finding: our own design.

use axum::response::Response;
use ferropix_operator_api::patient::{DomainRef, Masked};
use ferropix_operator_api::person::{NumberConflict, StatedNumber};
use ferropix_operator_api::persons::TwoNumbers;
use http::StatusCode;
use sqlx::{PgConnection, Postgres, QueryBuilder};
use uuid::Uuid;

use crate::operator::{Operator, OperatorError, domain_kind, opened, snapshot, wire};
use crate::outcome;
use crate::store::seal::Sealer;
use crate::store::{held, record};

/// Answers `GET {base}/operator/persons/two-numbers`.
pub async fn count(operator: &Operator) -> Response {
    match counted(operator).await {
        Ok(persons) => outcome::body(StatusCode::OK, &TwoNumbers { persons }, wire::JSON),
        Err(error) => wire::failed(&error),
    }
}

/// Counts the persons, each once however many domains it holds two numbers in.
async fn counted(operator: &Operator) -> Result<u64, OperatorError> {
    let mut snapshot = snapshot(&operator.store).await?;
    let single: Vec<Uuid> = record::single_domains(&record::domains(&mut *snapshot).await?)
        .into_iter()
        .collect();
    let mut query: QueryBuilder<Postgres> =
        QueryBuilder::new("SELECT count(DISTINCT t.person_id) FROM (");
    held::push_holding_two(&mut query, &single);
    query.push(") t");
    let persons: i64 = query.build_query_scalar().fetch_one(&mut *snapshot).await?;
    snapshot.commit().await?;
    Ok(crate::operator::count(persons))
}

/// One number a record of the person states: the number's domain and value,
/// and the record's domain.
#[derive(sqlx::FromRow)]
struct StatedRow {
    domain_id: Uuid,
    system: String,
    name: String,
    kind: String,
    hmac: Vec<u8>,
    sealed: Option<Vec<u8>>,
    plain: Option<String>,
    by_id: Uuid,
    by_system: String,
    by_name: String,
    by_kind: String,
}

/// Reads the domains that give a person one number in which `person` holds
/// several, each number masked with the domains whose records state it.
///
/// # Errors
///
/// Returns [`OperatorError`] when the store cannot be read or a sealed value
/// does not open.
pub(super) async fn of_person(
    connection: &mut PgConnection,
    sealer: &Sealer,
    person: Uuid,
) -> Result<Vec<NumberConflict>, OperatorError> {
    let single: Vec<Uuid> = record::single_domains(&record::domains(&mut *connection).await?)
        .into_iter()
        .collect();
    let rows: Vec<StatedRow> = sqlx::query_as(
        "SELECT DISTINCT ON (d.system, i.hmac, s.system)
                d.id AS domain_id, d.system, d.name, d.kind, i.hmac, i.sealed, i.plain,
                s.id AS by_id, s.system AS by_system, s.name AS by_name, s.kind AS by_kind
         FROM pix.link l
         JOIN pix.source_record r ON r.id = l.record_id
         JOIN pix.identifier_domain s ON s.id = r.domain_id
         CROSS JOIN LATERAL (
             SELECT r.domain_id, r.identifier_hmac AS hmac, r.identifier_sealed AS sealed,
                    r.identifier_value AS plain
             UNION ALL
             SELECT c.domain_id, c.identifier_hmac, c.identifier_sealed, c.identifier_value
             FROM pix.carried_identifier c
             WHERE c.record_id = r.id AND c.version = r.head_version
         ) i
         JOIN pix.identifier_domain d ON d.id = i.domain_id
         WHERE l.person_id = $1 AND upper_inf(l.valid) AND d.id = ANY($2)
         ORDER BY d.system, i.hmac, s.system",
    )
    .bind(person)
    .bind(&single)
    .fetch_all(&mut *connection)
    .await?;
    let mut found = Vec::new();
    for stated in rows.chunk_by(|left, right| left.domain_id == right.domain_id) {
        let numbers: Vec<&[StatedRow]> = stated
            .chunk_by(|left, right| left.hmac == right.hmac)
            .collect();
        if numbers.len() < 2 {
            continue;
        }
        let Some(domain) = stated.first() else {
            continue;
        };
        found.push(NumberConflict {
            domain: DomainRef {
                id: domain.domain_id.to_string(),
                system: domain.system.clone(),
                name: domain.name.clone(),
                kind: domain_kind(&domain.kind)?,
            },
            numbers: numbers
                .into_iter()
                .filter_map(|rows| rows.first().map(|first| number(sealer, first, rows)))
                .collect::<Result<_, OperatorError>>()?,
        });
    }
    Ok(found)
}

/// Returns the number `first` holds, masked, with the domains of `rows`.
fn number(
    sealer: &Sealer,
    first: &StatedRow,
    rows: &[StatedRow],
) -> Result<StatedNumber, OperatorError> {
    let value = opened(
        sealer,
        first.domain_id,
        first.sealed.as_deref(),
        first.plain.as_deref(),
    )?;
    Ok(StatedNumber {
        last: Masked::of(value.expose()),
        stated_by: rows
            .iter()
            .map(|row| {
                Ok(DomainRef {
                    id: row.by_id.to_string(),
                    system: row.by_system.clone(),
                    name: row.by_name.clone(),
                    kind: domain_kind(&row.by_kind)?,
                })
            })
            .collect::<Result<_, OperatorError>>()?,
    })
}
