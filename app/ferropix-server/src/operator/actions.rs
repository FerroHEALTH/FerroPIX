// SPDX-FileCopyrightText: Cadasto B.V.
// SPDX-License-Identifier: BUSL-1.1

//! The audit trail: `GET {base}/operator/actions`, a page of steward and
//! system actions the newest first, and `POST {base}/operator/actions/export`,
//! the same filter answered as CSV.
//!
//! The filter narrows by actor, kind, person and time; a page skips `offset`
//! actions, holds at most [`MAX_LIMIT`] and counts every action the filter
//! matches, and an export holds at most [`EXPORT_LIMIT`] with the action the
//! rest are older than in [`EXPORT_NEXT`]. An export is itself a steward action and
//! writes a BALP Export record before it answers, so the trail records who
//! took it away. A cell that a spreadsheet would read as a formula is
//! prefixed with `'`. These rules are our own design.

use crate::outcome;
use axum::body::Body;
use axum::extract::Request;
use axum::response::{IntoResponse, Response};
use ferropix_operator_api::actions::{
    Action, ActionFilter, Actions, By, DEFAULT_LIMIT, EXPORT_LIMIT, EXPORT_NEXT, MAX_LIMIT,
};
use http::{HeaderValue, StatusCode, header};
use ihe_atna::balp::Outcome;
use uuid::Uuid;

use crate::audit::records;
use crate::operator::{Operator, OperatorError, Recorded, count, record_action, snapshot, wire};
use crate::problem::{self, Kind};

/// The media type of an export (RFC 4180 §3).
pub const CSV: &str = "text/csv; charset=utf-8";

/// The header row of an export.
const HEADER: &str = "id,kind,actor,at,person,record,candidate,merge,domain,pseudonym_domain,reason,request_id,by,second_person\r\n";

/// A filter whose values have been read.
#[derive(Debug, Clone, Default)]
struct Filter {
    actor: Option<String>,
    kind: Option<String>,
    person: Option<Uuid>,
    from: Option<String>,
    to: Option<String>,
    before: Option<Uuid>,
}

impl Filter {
    /// Reads `filter`, or `None` when an id or an instant does not read.
    fn of(filter: &ActionFilter) -> Option<Self> {
        let instant = |text: &Option<String>| -> Option<Option<String>> {
            match text {
                None => Some(None),
                Some(text) => text
                    .parse::<jiff::Timestamp>()
                    .ok()
                    .map(|instant| Some(instant.to_string())),
            }
        };
        let id = |text: &Option<String>| -> Option<Option<Uuid>> {
            match text {
                None => Some(None),
                Some(text) => wire::uuid(text).map(Some),
            }
        };
        Some(Self {
            actor: filter.actor.clone(),
            kind: filter.kind.clone(),
            person: id(&filter.person)?,
            from: instant(&filter.from)?,
            to: instant(&filter.to)?,
            before: id(&filter.before)?,
        })
    }
}

/// Whether the action of the row is FerroPIX's own, made on a Source's feed or
/// at the server's start.
///
/// A steward's link, merge and undo always hold the reason they gave, and one
/// the system made never does.
macro_rules! by_system {
    () => {
        "(kind IN ('feed', 'candidate', 'remove', 'resolve-duplicate', 'auto-link',
                   'correct-number', 'withdraw-pair')
          OR (kind IN ('link', 'merge', 'unmerge') AND reason IS NULL))"
    };
}

pub(super) use by_system;

/// Returns whose doing an action is, as [`by_system`] reads it.
pub(super) const fn by(system: bool) -> By {
    if system { By::System } else { By::Person }
}

/// One action as the store holds it.
#[derive(sqlx::FromRow)]
struct ActionRow {
    id: Uuid,
    kind: String,
    actor: String,
    system: bool,
    at: String,
    person_id: Option<Uuid>,
    second_person_id: Option<Uuid>,
    record_id: Option<Uuid>,
    candidate_id: Option<Uuid>,
    merge_id: Option<Uuid>,
    domain_id: Option<Uuid>,
    pseudonym_domain_id: Option<Uuid>,
    reason: Option<String>,
    request_id: Option<String>,
}

impl From<ActionRow> for Action {
    fn from(row: ActionRow) -> Self {
        Self {
            id: row.id.to_string(),
            kind: row.kind,
            actor: row.actor,
            by: by(row.system),
            at: row.at,
            person: row.person_id.map(|id| id.to_string()),
            second_person: row.second_person_id.map(|id| id.to_string()),
            record: row.record_id.map(|id| id.to_string()),
            candidate: row.candidate_id.map(|id| id.to_string()),
            merge: row.merge_id.map(|id| id.to_string()),
            domain: row.domain_id.map(|id| id.to_string()),
            pseudonym_domain: row.pseudonym_domain_id.map(|id| id.to_string()),
            reason: row.reason,
            request_id: row.request_id,
        }
    }
}

/// Answers a page of the trail.
pub async fn list(operator: &Operator, request: Request) -> Response {
    let (parts, _body) = request.into_parts();
    let filter: ActionFilter = match wire::query(&parts) {
        Ok(filter) => filter,
        Err(refused) => return *refused,
    };
    let Some(read) = Filter::of(&filter) else {
        return problem::refuse(Kind::InvalidRequest, wire::NOT_THE_QUERY);
    };
    let limit = filter.limit.unwrap_or(DEFAULT_LIMIT).clamp(1, MAX_LIMIT);
    let offset = filter.offset.unwrap_or(0);
    match page(operator, &read, offset, limit).await {
        Ok((actions, total)) => {
            outcome::body(StatusCode::OK, &Actions { actions, total }, wire::JSON)
        }
        Err(error) => wire::failed(&error),
    }
}

/// Answers an export of the trail and records it.
pub async fn export(operator: &Operator, request: Request) -> Response {
    let (parts, body) = request.into_parts();
    let (filter, _bytes) = match wire::posted::<ActionFilter>(&parts, body).await {
        Ok(read) => read,
        Err(refused) => return *refused,
    };
    let Some(read) = Filter::of(&filter) else {
        return problem::refuse(Kind::InvalidRequest, wire::NOT_THE_QUERY);
    };
    let limit = filter.limit.unwrap_or(EXPORT_LIMIT).clamp(1, EXPORT_LIMIT);
    let offset = filter.offset.unwrap_or(0);
    let (actions, total) = match page(operator, &read, offset, limit).await {
        Ok(page) => page,
        Err(error) => return wire::failed(&error),
    };
    let recorded = Recorded {
        kind: "export",
        actor: wire::actor(&parts),
        person: read.person,
        request_id: wire::request_id(&parts),
        ..Recorded::default()
    };
    if let Err(error) = record_action(operator.store.pool(), &recorded).await {
        return wire::failed(&error);
    }
    let call = records::Call::of_request(&parts, &operator.endpoint);
    let person = read.person.map(|person| format!("Patient/{person}"));
    let exchange =
        records::operator::export(&call, actions.len(), person.as_deref(), Outcome::Success);
    if let Err(error) = wire::record(operator, &parts, vec![exchange]).await {
        return wire::unaudited(&error);
    }
    let through = u64::try_from(actions.len())
        .unwrap_or(u64::MAX)
        .saturating_add(offset.into());
    let last = actions.last().map(|action| action.id.clone());
    let mut response = (StatusCode::OK, Body::from(csv(&actions))).into_response();
    let headers = response.headers_mut();
    headers.insert(header::CONTENT_TYPE, HeaderValue::from_static(CSV));
    headers.insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    headers.insert(
        header::CONTENT_DISPOSITION,
        HeaderValue::from_static("attachment; filename=\"ferropix-actions.csv\""),
    );
    if through < total
        && let Some(id) = last.and_then(|id| HeaderValue::from_str(&id).ok())
    {
        headers.insert(EXPORT_NEXT, id);
    }
    response
}

/// The `WHERE` clause of a filter, its values bound as `$1` to `$6`.
macro_rules! trail_filter {
    () => {
        "WHERE ($1::text IS NULL OR actor = $1)
           AND ($2::text IS NULL OR kind = $2)
           AND ($3::uuid IS NULL OR person_id = $3 OR second_person_id = $3)
           AND ($4::text IS NULL OR at >= $4::timestamptz)
           AND ($5::text IS NULL OR at < $5::timestamptz)
           AND ($6::uuid IS NULL OR id < $6)"
    };
}

/// Reads at most `limit` actions `filter` admits after skipping `offset`,
/// the newest first, and the actions it admits in all, from one snapshot.
async fn page(
    operator: &Operator,
    filter: &Filter,
    offset: u32,
    limit: u32,
) -> Result<(Vec<Action>, u64), OperatorError> {
    let mut snapshot = snapshot(&operator.store).await?;
    let rows: Vec<ActionRow> = sqlx::query_as(concat!(
        "SELECT id, kind, actor, ",
        by_system!(),
        " AS system,
                to_char(at AT TIME ZONE 'UTC', 'YYYY-MM-DD\"T\"HH24:MI:SS.US\"Z\"') AS at,
                person_id, second_person_id, record_id, candidate_id, merge_id, domain_id,
                pseudonym_domain_id, reason, request_id
         FROM pix.steward_action ",
        trail_filter!(),
        " ORDER BY id DESC LIMIT $7 OFFSET $8"
    ))
    .bind(filter.actor.as_deref())
    .bind(filter.kind.as_deref())
    .bind(filter.person)
    .bind(filter.from.as_deref())
    .bind(filter.to.as_deref())
    .bind(filter.before)
    .bind(i64::from(limit))
    .bind(i64::from(offset))
    .fetch_all(&mut *snapshot)
    .await?;
    let (total,): (i64,) = sqlx::query_as(concat!(
        "SELECT count(*) FROM pix.steward_action ",
        trail_filter!()
    ))
    .bind(filter.actor.as_deref())
    .bind(filter.kind.as_deref())
    .bind(filter.person)
    .bind(filter.from.as_deref())
    .bind(filter.to.as_deref())
    .bind(filter.before)
    .fetch_one(&mut *snapshot)
    .await?;
    snapshot.commit().await?;
    Ok((rows.into_iter().map(Action::from).collect(), count(total)))
}

/// Returns `actions` as CSV with its header row (RFC 4180 §2).
#[must_use]
pub fn csv(actions: &[Action]) -> String {
    let mut text = String::from(HEADER);
    for action in actions {
        let cells = [
            Some(action.id.as_str()),
            Some(action.kind.as_str()),
            Some(action.actor.as_str()),
            Some(action.at.as_str()),
            action.person.as_deref(),
            action.record.as_deref(),
            action.candidate.as_deref(),
            action.merge.as_deref(),
            action.domain.as_deref(),
            action.pseudonym_domain.as_deref(),
            action.reason.as_deref(),
            action.request_id.as_deref(),
            Some(match action.by {
                By::Person => "person",
                By::System => "system",
            }),
            action.second_person.as_deref(),
        ];
        let line: Vec<String> = cells
            .iter()
            .map(|cell| cell.map_or_default(field))
            .collect();
        text.push_str(&line.join(","));
        text.push_str("\r\n");
    }
    text
}

/// Returns `value` as one CSV field: quoted when it holds a separator, a
/// quote or a line break, and prefixed with `'` when a spreadsheet would
/// read it as a formula.
fn field(value: &str) -> String {
    let guarded = if value.starts_with(['=', '+', '-', '@', '\t', '\r']) {
        format!("'{value}")
    } else {
        value.to_owned()
    };
    if guarded.contains([',', '"', '\n', '\r']) {
        format!("\"{}\"", guarded.replace('"', "\"\""))
    } else {
        guarded
    }
}

#[cfg(test)]
mod tests {
    use ferropix_operator_api::actions::{Action, ActionFilter, By};

    use super::{Filter, csv};

    #[test]
    fn a_reason_with_a_separator_is_quoted_and_a_formula_is_defused() {
        let action = Action {
            id: String::from("a-1"),
            kind: String::from("view"),
            actor: String::from("=steward"),
            by: By::Person,
            at: String::from("2026-10-24T10:00:00.000000Z"),
            person: Some(String::from("p-1")),
            second_person: None,
            record: None,
            candidate: None,
            merge: None,
            domain: None,
            pseudonym_domain: None,
            reason: Some(String::from("asked, \"twice\"\nby phone")),
            request_id: None,
        };
        let text = csv(&[action]);
        let mut lines = text.split("\r\n");
        assert_eq!(
            Some(
                "id,kind,actor,at,person,record,candidate,merge,domain,pseudonym_domain,reason,request_id,by,second_person"
            ),
            lines.next()
        );
        assert_eq!(
            "a-1,view,'=steward,2026-10-24T10:00:00.000000Z,p-1,,,,,,\"asked, \"\"twice\"\"\nby phone\",,person,",
            text.split_once("\r\n")
                .map_or_default(|(_, rest)| rest.trim_end())
        );
    }

    #[test]
    fn a_filter_whose_id_or_instant_does_not_read_is_refused() {
        assert!(Filter::of(&ActionFilter::default()).is_some());
        for filter in [
            ActionFilter {
                person: Some(String::from("not-a-uuid")),
                ..ActionFilter::default()
            },
            ActionFilter {
                from: Some(String::from("yesterday")),
                ..ActionFilter::default()
            },
            ActionFilter {
                before: Some(String::from("10000")),
                ..ActionFilter::default()
            },
        ] {
            assert!(Filter::of(&filter).is_none(), "{filter:?}");
        }
        let read = Filter::of(&ActionFilter {
            from: Some(String::from("2026-10-24T10:00:00+02:00")),
            ..ActionFilter::default()
        })
        .expect("an RFC 3339 instant reads");
        assert_eq!(Some("2026-10-24T08:00:00Z"), read.from.as_deref());
    }
}
