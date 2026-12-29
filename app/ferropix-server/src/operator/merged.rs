// SPDX-FileCopyrightText: Cadasto B.V.
// SPDX-License-Identifier: BUSL-1.1

//! The merges made, the newest first, and one merge.
//!
//! `GET {base}/operator/merges` and `POST {base}/operator/merges/filter` list
//! them, and `GET {base}/operator/merges/{id}` answers one with its decision
//! and what it changed (`docs/architecture.md` §12.4).
//!
//! The query string carries only filters that identify no one (a kind, an
//! actor, a state, the page); the text that may name someone is posted. A
//! party shows what the PDQm Supplier serves for it, or, for a person merged
//! away, what the records it held state. A list page records a `view`
//! steward action and a BALP Patient Query per person it shows, and one
//! merge a `view` and a BALP Patient Read of each party, before it answers.
//! The notifications a merge names are the outbox rows its own transaction
//! wrote, while the outbox keeps them. No specification governs the
//! documents: our own design.

use axum::extract::Request;
use axum::response::Response;
use ferropix_operator_api::merge::{
    MergeFilter, MergeKind, MergeParty, MergeQuery, MergeRecord, MergeRow, MergeState, Merges,
    Notice, NoticeChannel,
};
use ferropix_operator_api::patient::Summary;
use http::StatusCode;
use ihe_atna::balp::Outcome;
use sqlx::{PgConnection, Postgres, QueryBuilder};
use uuid::Uuid;

use crate::audit::records::{self, operator::StewardAction};
use crate::feed::merging;
use crate::operator::listing::{Page, Text};
use crate::operator::merges::{NOT_FOUND, identifiers_of, pseudonyms_of, records_of};
use crate::operator::person::UTC;
use crate::operator::{Operator, OperatorError, demographics, snapshot, wire};
use crate::outcome;
use crate::problem::{self, Kind};
use crate::store::record::PersonId;

/// The filters a request names, read from its query or its body.
#[derive(Debug, Default)]
struct Filters {
    /// The kind.
    kind: Option<MergeKind>,
    /// The actor.
    actor: Option<String>,
    /// The state.
    state: Option<MergeState>,
    /// The text.
    text: Option<Text>,
}

/// The demographics a party of the merge `m` shows, for the person in
/// `{column}`: what it is served by, else the newest of the records the
/// merge took from it, a record the Source subsumed as it stood before.
macro_rules! party {
    ($column:literal) => {
        concat!(
            "(SELECT v.demographics::text FROM (
                 SELECT s.record_id, 0 AS rank, NULL::integer AS version FROM pix.person_served s
                 WHERE s.person_id = m.",
            $column,
            " UNION ALL
                 SELECT e.record_id, 1, e.version_before FROM pix.merge_effect e
                 WHERE e.merge_id = m.id AND e.from_person = m.",
            $column,
            "
             ) c
             JOIN pix.source_record r ON r.id = c.record_id
             JOIN pix.source_record_version v
               ON v.record_id = r.id AND v.version = coalesce(c.version, r.head_version)
             ORDER BY c.rank, v.received_at DESC LIMIT 1)"
        )
    };
}

/// The columns of a merge row, over the merge `m`.
const COLUMNS: &str = concat!(
    "SELECT m.id, m.survivor_id, m.merged_id, m.kind, m.made_by,
            to_char(m.made_at AT TIME ZONE 'UTC', 'YYYY-MM-DD\"T\"HH24:MI:SS\"Z\"') AS made_at,
            m.reverted_at IS NOT NULL AS undone,
            m.reverted_at IS NULL AND m.id = (
                SELECT x.id FROM pix.merge x
                WHERE (x.survivor_id = m.survivor_id OR x.merged_id = m.survivor_id)
                  AND x.reverted_at IS NULL
                ORDER BY x.made_at DESC, x.id DESC LIMIT 1) AS latest, ",
    party!("survivor_id"),
    " AS survivor_demographics, ",
    party!("merged_id"),
    " AS merged_demographics FROM pix.merge m"
);

/// Reads what the survivor and the merged person of the merge `id` show.
///
/// # Errors
///
/// Returns [`OperatorError`] when the store cannot be read or stored
/// demographics are no `Patient`.
pub(super) async fn summaries(
    connection: &mut PgConnection,
    id: Uuid,
) -> Result<(Summary, Summary), OperatorError> {
    let (survivor, merged): (Option<String>, Option<String>) = sqlx::query_as(concat!(
        "SELECT ",
        party!("survivor_id"),
        ", ",
        party!("merged_id"),
        " FROM pix.merge m WHERE m.id = $1"
    ))
    .bind(id)
    .fetch_one(&mut *connection)
    .await?;
    Ok((
        demographics::summary(survivor.as_deref())?,
        demographics::summary(merged.as_deref())?,
    ))
}

/// Answers `GET {base}/operator/merges`.
pub async fn list(operator: &Operator, request: Request) -> Response {
    let (parts, _body) = request.into_parts();
    let query: MergeQuery = match wire::query(&parts) {
        Ok(query) => query,
        Err(refused) => return *refused,
    };
    let filters = Filters {
        kind: query.kind,
        actor: query.actor,
        state: query.state,
        text: None,
    };
    let page = Page::of(query.offset, query.limit);
    answer(operator, &parts, None, &filters, page).await
}

/// Answers `POST {base}/operator/merges/filter`.
pub async fn filter(operator: &Operator, request: Request) -> Response {
    let (parts, body) = request.into_parts();
    let (posted, bytes) = match wire::posted::<MergeFilter>(&parts, body).await {
        Ok(posted) => posted,
        Err(refused) => return *refused,
    };
    let filters = Filters {
        kind: posted.kind,
        actor: posted.actor,
        state: posted.state,
        text: Text::read(&posted.text),
    };
    let page = Page::of(posted.offset, posted.limit);
    answer(operator, &parts, Some(&bytes), &filters, page).await
}

/// Answers the merge the matched route's `{id}` names.
pub async fn one(operator: &Operator, request: Request) -> Response {
    let (parts, _body) = request.into_parts();
    let Some(id) = wire::path_id(&parts) else {
        return problem::refuse(Kind::NotFound, NOT_FOUND);
    };
    let record = match read_one(operator, id).await {
        Ok(Some(record)) => record,
        Ok(None) => return problem::refuse(Kind::NotFound, NOT_FOUND),
        Err(error) => return wire::failed(&error),
    };
    let shown: Vec<&String> = std::iter::once(&record.merge.survivor)
        .chain(&record.merge.merged)
        .map(|party| &party.id)
        .collect();
    if let Err(error) = wire::record_views(operator, &parts, &shown).await {
        return wire::failed(&error);
    }
    let call = records::Call::of_request(&parts, &operator.endpoint);
    let exchanges = shown
        .iter()
        .map(|person| {
            records::operator::steward(
                &call,
                StewardAction::View,
                &format!("Patient/{person}"),
                Outcome::Success,
            )
        })
        .collect();
    if let Err(error) = wire::record(operator, &parts, exchanges).await {
        return wire::unaudited(&error);
    }
    outcome::body(StatusCode::OK, &record, wire::JSON)
}

/// Reads the page, records what it shows and answers it.
async fn answer(
    operator: &Operator,
    parts: &http::request::Parts,
    body: Option<&[u8]>,
    filters: &Filters,
    page: Page,
) -> Response {
    let merges = match read(operator, filters, page).await {
        Ok(merges) => merges,
        Err(error) => return wire::failed(&error),
    };
    let mut shown: Vec<&str> = merges
        .rows
        .iter()
        .flat_map(|row| std::iter::once(&row.survivor).chain(&row.merged))
        .map(|party| party.id.as_str())
        .collect();
    shown.sort_unstable();
    shown.dedup();
    if let Err(refused) = wire::record_shown(operator, parts, body, &shown).await {
        return *refused;
    }
    outcome::body(StatusCode::OK, &merges, wire::JSON)
}

/// Pushes the conditions of `filters` on the merge `m`.
fn push_filters(query: &mut QueryBuilder<Postgres>, filters: &Filters) {
    query.push(" WHERE true");
    if let Some(kind) = filters.kind {
        query.push(" AND m.kind = ");
        query.push_bind(kind_code(kind));
    }
    if let Some(actor) = &filters.actor {
        query.push(" AND m.made_by = ");
        query.push_bind(actor.clone());
    }
    match filters.state {
        Some(MergeState::Active) => query.push(" AND m.reverted_at IS NULL"),
        Some(MergeState::Undone) => query.push(" AND m.reverted_at IS NOT NULL"),
        None => query,
    };
    if let Some(text) = &filters.text {
        query.push(" AND (");
        text.push_ids(query, "m.id");
        query.push(" OR ");
        text.push_ids(query, "m.survivor_id");
        query.push(" OR ");
        text.push_ids(query, "m.merged_id");
        query.push(" OR ((true");
        text.push_names(query, "m.survivor_id");
        query.push(") OR (true");
        text.push_names(query, "m.merged_id");
        query.push(")))");
    }
}

/// One merge as the store holds it.
#[derive(sqlx::FromRow)]
struct Row {
    id: Uuid,
    survivor_id: Uuid,
    merged_id: Option<Uuid>,
    kind: String,
    made_by: String,
    made_at: String,
    undone: bool,
    latest: bool,
    survivor_demographics: Option<String>,
    merged_demographics: Option<String>,
}

impl Row {
    /// Returns the row as the document shows it.
    fn shown(self) -> Result<MergeRow, OperatorError> {
        Ok(MergeRow {
            id: self.id.to_string(),
            survivor: MergeParty {
                id: self.survivor_id.to_string(),
                summary: demographics::summary(self.survivor_demographics.as_deref())?,
            },
            merged: match self.merged_id {
                Some(merged) => Some(MergeParty {
                    id: merged.to_string(),
                    summary: demographics::summary(self.merged_demographics.as_deref())?,
                }),
                None => None,
            },
            kind: kind(&self.kind)?,
            made_by: self.made_by,
            made_at: self.made_at,
            state: if self.undone {
                MergeState::Undone
            } else {
                MergeState::Active
            },
            latest: self.latest,
        })
    }
}

/// Reads the page of merges `filters` admit.
async fn read(operator: &Operator, filters: &Filters, page: Page) -> Result<Merges, OperatorError> {
    let mut snapshot = snapshot(&operator.store).await?;
    let mut count: QueryBuilder<Postgres> = QueryBuilder::new("SELECT count(*) FROM pix.merge m");
    push_filters(&mut count, filters);
    let total: i64 = count.build_query_scalar().fetch_one(&mut *snapshot).await?;
    let mut rows: QueryBuilder<Postgres> = QueryBuilder::new(COLUMNS);
    push_filters(&mut rows, filters);
    rows.push(" ORDER BY m.made_at DESC, m.id DESC LIMIT ");
    rows.push_bind(i64::from(page.limit));
    rows.push(" OFFSET ");
    rows.push_bind(i64::from(page.offset));
    let rows: Vec<Row> = rows.build_query_as().fetch_all(&mut *snapshot).await?;
    snapshot.commit().await?;
    let total = crate::operator::count(total);
    let next = page.next(rows.len(), total);
    Ok(Merges {
        total,
        offset: page.offset,
        next,
        rows: rows
            .into_iter()
            .map(Row::shown)
            .collect::<Result<Vec<_>, _>>()?,
    })
}

/// The decision and the undo of one merge as the store holds them.
#[derive(sqlx::FromRow)]
struct Decision {
    reason: Option<String>,
    reverted_by: Option<String>,
    reverted_at: Option<String>,
    revert_reason: Option<String>,
    candidate: Option<Uuid>,
    score: Option<f64>,
    request_id: Option<String>,
}

/// Reads the merge `id` with its decision and what it changed, or `None`
/// when the store holds none.
async fn read_one(operator: &Operator, id: Uuid) -> Result<Option<MergeRecord>, OperatorError> {
    let mut snapshot = snapshot(&operator.store).await?;
    let row: Option<Row> =
        sqlx::query_as(sqlx::AssertSqlSafe(format!("{COLUMNS} WHERE m.id = $1")))
            .bind(id)
            .fetch_optional(&mut *snapshot)
            .await?;
    let Some(row) = row else {
        return Ok(None);
    };
    let decision: Decision = sqlx::query_as(sqlx::AssertSqlSafe(format!(
        "SELECT m.reason, m.reverted_by,
                to_char(m.reverted_at AT TIME ZONE 'UTC', '{UTC}') AS reverted_at,
                m.revert_reason, a.candidate_id AS candidate, c.score, a.request_id
         FROM pix.merge m
         LEFT JOIN LATERAL (
             SELECT s.candidate_id, s.request_id FROM pix.steward_action s
             WHERE s.merge_id = m.id ORDER BY s.at, s.id LIMIT 1
         ) a ON true
         LEFT JOIN pix.candidate c ON c.id = a.candidate_id
         WHERE m.id = $1"
    )))
    .bind(id)
    .fetch_one(&mut *snapshot)
    .await?;
    let sealer = operator.store.sealer();
    let moved_records: Vec<Uuid> = sqlx::query_scalar(
        "SELECT record_id FROM pix.merge_effect WHERE merge_id = $1 ORDER BY record_id",
    )
    .bind(id)
    .fetch_all(&mut *snapshot)
    .await?;
    let moved = records_of(&mut snapshot, sealer, &moved_records).await?;
    let survivor_identifiers = identifiers_of(&mut snapshot, sealer, row.survivor_id).await?;
    let pseudonyms = match row.merged_id {
        Some(merged) => pseudonyms_of(&mut snapshot, merged).await?,
        None => Vec::new(),
    };
    let notices = notices(&mut snapshot, id).await?;
    let closed: Vec<Uuid> = sqlx::query_scalar(
        "SELECT c.id FROM pix.merge m
         JOIN pix.candidate c ON c.status = 'linked' AND c.decided_at = m.made_at
         WHERE m.id = $1 AND c.id IS DISTINCT FROM $2
           AND EXISTS (SELECT 1 FROM pix.merge_effect e
                       JOIN pix.source_record r ON e.record_id IN (r.id, r.replaced_by)
                       WHERE e.merge_id = m.id AND r.id IN (c.record_a, c.record_b))
         ORDER BY c.id",
    )
    .bind(id)
    .bind(decision.candidate)
    .fetch_all(&mut *snapshot)
    .await?;
    let first_undo = if row.undone {
        None
    } else {
        merging::latest(&mut snapshot, PersonId::from_uuid(row.survivor_id))
            .await?
            .filter(|latest| *latest != id)
    };
    snapshot.commit().await?;
    Ok(Some(MergeRecord {
        merge: row.shown()?,
        reason: decision.reason,
        candidate: decision.candidate.map(|candidate| candidate.to_string()),
        score: decision.score,
        request_id: decision.request_id,
        undone_by: decision.reverted_by,
        undone_at: decision.reverted_at,
        undo_reason: decision.revert_reason,
        first_undo: first_undo.map(|merge| merge.to_string()),
        moved,
        survivor_identifiers: u64::try_from(survivor_identifiers.len()).unwrap_or(u64::MAX),
        pseudonyms,
        notices,
        closed: closed.iter().map(Uuid::to_string).collect(),
    }))
}

/// Reads the notifications the transaction of the merge `id` wrote that the
/// outbox still keeps.
async fn notices(connection: &mut PgConnection, id: Uuid) -> Result<Vec<Notice>, OperatorError> {
    let rows: Vec<(String, String, Option<String>, Option<String>)> =
        sqlx::query_as(sqlx::AssertSqlSafe(format!(
            "SELECT o.channel, coalesce(o.consumer, o.destination),
                    to_char(o.delivered_at AT TIME ZONE 'UTC', '{UTC}'),
                    to_char(o.abandoned_at AT TIME ZONE 'UTC', '{UTC}')
             FROM pix.merge m JOIN pix.outbox o ON o.xact = m.xact
             WHERE m.id = $1 AND o.channel IN ('pmir', 'hl7v2')
             ORDER BY o.created_at, o.id"
        )))
        .bind(id)
        .fetch_all(&mut *connection)
        .await?;
    rows.into_iter()
        .map(|(channel, destination, delivered_at, abandoned_at)| {
            Ok(Notice {
                channel: match channel.as_str() {
                    "pmir" => NoticeChannel::Pmir,
                    "hl7v2" => NoticeChannel::Hl7v2,
                    _ => return Err(OperatorError::Unadmitted("outbox channel")),
                },
                destination,
                delivered_at,
                abandoned_at,
            })
        })
        .collect()
}

/// Returns the store's spelling of `kind`.
const fn kind_code(kind: MergeKind) -> &'static str {
    match kind {
        MergeKind::Steward => "steward",
        MergeKind::Source => "source",
        MergeKind::Deterministic => "deterministic",
        MergeKind::Probabilistic => "probabilistic",
    }
}

/// Returns the kind the store spells `stored`.
fn kind(stored: &str) -> Result<MergeKind, OperatorError> {
    match stored {
        "steward" => Ok(MergeKind::Steward),
        "source" => Ok(MergeKind::Source),
        "deterministic" => Ok(MergeKind::Deterministic),
        "probabilistic" => Ok(MergeKind::Probabilistic),
        _ => Err(OperatorError::Unadmitted("merge kind")),
    }
}
