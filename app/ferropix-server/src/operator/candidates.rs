// SPDX-FileCopyrightText: Cadasto B.V.
// SPDX-License-Identifier: BUSL-1.1

//! The review queue, one candidate with its evidence, and the steward's
//! decision (`docs/architecture.md` §5.3 and §12.4).
//!
//! The queue lists the open candidates and the deferred ones whose date has
//! come, the grade first, then the score, then the age, each with what its
//! records state now; reading it records a
//! `view` steward action and a BALP Patient Query per person it shows, and
//! none for a page that shows no one, and reading one candidate a `view`
//! steward action and a BALP Patient Read of each person it shows something of, a third child and
//! the earlier patient of a merged record included. A decision carries the versions
//! the steward read and a reason, and is refused `409` when the candidate
//! was decided or a record moved since; it is one steward action and one
//! BALP Patient Update of the person it leaves the records in (the first
//! record's person for a decision that links nothing), written before it
//! commits. No
//! specification governs the queue: our own design.

use std::collections::BTreeSet;

use crate::outcome;
use axum::extract::Request;
use axum::response::Response;
use ferropix_operator_api::candidate::{
    Birth, Candidate, CandidateQuery, CandidateRecord, CandidateRow, Candidates, Decided, Decision,
    Evidence, MAX_LIMIT, PAGE, Side, Status, Thresholds, Verdict,
};
use ferropix_operator_api::patient::{DomainRef, Grade, PersonStatus};
use ferropix_operator_api::person::IdentifierRow;
use fhir_types::r4::patient::Patient;
use http::StatusCode;
use ihe_atna::balp::Outcome;
use sqlx::PgConnection;
use uuid::Uuid;

use crate::audit::records::{self, operator::StewardAction};
use crate::feed::steward::{self, DecideError};
use crate::feed::waiting::reports::reported;
use crate::feed::{self, Context};
use crate::matching::subject::{MultipleBirth, Subject};
use crate::operator::person::{UTC, carried, records as person_records};
use crate::operator::questions::STILL_JOINED;
use crate::operator::{
    Operator, OperatorError, demographics, domain_kind, former, grade, pair, snapshot, wire,
};
use crate::problem::{self, Kind};
use crate::store::StoreError;
use crate::store::record::Channel;

/// The detail of an id that names no candidate.
pub const NO_SUCH_CANDIDATE: &str = "no candidate has this id";

/// The detail of a decision made on what changed since it was read.
pub const STALE: &str =
    "the candidate was decided or a record changed since it was read; reload it";

/// The detail of a link of two persons that hold different identifiers where
/// a person has one.
pub const TWO_IDENTIFIERS: &str = "the two persons hold different identifiers in a domain that gives a person one, so they cannot be made one person";

/// The detail of a decision without a reason, or one too long.
pub const NO_REASON: &str = "a decision needs a reason of at most 500 characters";

/// The detail of a deferral without a day after today.
pub const NO_DAY: &str =
    "a deferral needs a day after today as YYYY-MM-DD, and only a deferral takes one";

/// The longest reason a decision takes, in characters.
const REASON: usize = 500;

/// The order of the queue: the grade first, then the score, then the age.
pub(super) const QUEUE_ORDER: &str =
    "CASE c.grade WHEN 'certain' THEN 3 WHEN 'probable' THEN 2 ELSE 1 END DESC,
     c.score DESC, c.created_at, c.id";

/// Which candidates the queue holds: the open ones and the deferred ones
/// whose date has come.
pub(super) const IN_QUEUE: &str =
    "(c.status = 'open' OR (c.status = 'deferred' AND c.deferred_until <= now()))";

/// Answers one page of the queue the request's filters admit.
pub async fn list(operator: &Operator, request: Request) -> Response {
    let (parts, _body) = request.into_parts();
    let query: CandidateQuery = match wire::query(&parts) {
        Ok(query) => query,
        Err(refused) => return *refused,
    };
    wire::shown(operator, &parts, read_queue(operator, &query).await).await
}

/// Answers the candidate the matched route's `{id}` names.
pub async fn one(operator: &Operator, request: Request) -> Response {
    let (parts, _body) = request.into_parts();
    let Some(id) = wire::path_id(&parts) else {
        return problem::refuse(Kind::NotFound, NO_SUCH_CANDIDATE);
    };
    let (candidate, seen) = match read_one(operator, id).await {
        Ok(Some(read)) => read,
        Ok(None) => return problem::refuse(Kind::NotFound, NO_SUCH_CANDIDATE),
        Err(error) => return wire::failed(&error),
    };
    let mut persons = vec![candidate.a.person.clone(), candidate.b.person.clone()];
    persons.extend(candidate.others.iter().map(|other| other.person.clone()));
    persons.extend(seen.iter().map(Uuid::to_string));
    persons.sort_unstable();
    persons.dedup();
    if let Err(refused) = wire::record_read(operator, &parts, &persons).await {
        return *refused;
    }
    outcome::body(StatusCode::OK, &candidate, wire::JSON)
}

/// Makes the decision the request posts on the candidate the matched
/// route's `{id}` names.
pub async fn decide(operator: &Operator, request: Request) -> Response {
    let (parts, body) = request.into_parts();
    let Some(id) = wire::path_id(&parts) else {
        return problem::refuse(Kind::NotFound, NO_SUCH_CANDIDATE);
    };
    let (decision, _bytes) = match wire::posted::<Decision>(&parts, body).await {
        Ok(posted) => posted,
        Err(refused) => return *refused,
    };
    let decision = match checked(id, &decision) {
        Ok(decision) => decision,
        Err(refused) => return *refused,
    };
    let context = Context {
        actor: wire::actor(&parts),
        channel: Channel::Fhir,
        zone: None,
        request_id: wire::request_id(&parts),
    };
    let (transaction, decided) =
        match steward::decide(&operator.store, &operator.scorer, &decision, &context).await {
            Ok(made) => made,
            Err(DecideError::NotFound) => {
                return problem::refuse(Kind::NotFound, NO_SUCH_CANDIDATE);
            }
            Err(DecideError::Stale) => {
                return problem::refuse(Kind::Stale, STALE);
            }
            Err(DecideError::IdentifierConflict) => {
                return problem::refuse(Kind::IdentifierConflict, TWO_IDENTIFIERS);
            }
            Err(DecideError::StillJoined) => {
                return problem::refuse(Kind::StillOnePerson, STILL_JOINED);
            }
            // NOTE: docs/architecture.md §4.3, a deadlock the database broke changed nothing, and the
            // pair moved with the transaction that won it.
            Err(DecideError::Feed(error)) if error.retryable() => {
                return problem::refuse(Kind::Stale, STALE);
            }
            Err(DecideError::Feed(error)) => {
                return wire::failed(&OperatorError::Unadmitted(feed_error(&error)));
            }
        };
    let call = records::Call::of_request(&parts, &operator.endpoint);
    let Some(person) = decided.person.or_else(|| decided.persons.first().copied()) else {
        return wire::failed(&OperatorError::Unadmitted(
            "candidate record without a person",
        ));
    };
    let exchanges = vec![records::operator::steward(
        &call,
        StewardAction::Decide,
        &format!("Patient/{}", person.uuid()),
        Outcome::Success,
    )];
    if let Err(refused) = wire::commit(operator, transaction, &exchanges).await {
        return *refused;
    }
    operator.store.announced();
    tracing::info!(
        verdict = verdict_name(decision.verdict),
        merged = decided.merge.is_some(),
        "a steward decided a candidate"
    );
    let next = match next_after(operator, id).await {
        Ok(next) => next,
        Err(error) => return wire::failed(&error),
    };
    outcome::body(
        StatusCode::OK,
        &Decided {
            candidate: id.to_string(),
            status: match decision.verdict {
                steward::Verdict::Link => Status::Linked,
                steward::Verdict::NotAMatch => Status::NotAMatch,
                steward::Verdict::Defer { .. } => Status::Deferred,
            },
            action: decided.action.to_string(),
            merge: decided.merge.map(|merge| merge.to_string()),
            person: decided.person.map(|person| person.uuid().to_string()),
            next,
        },
        wire::JSON,
    )
}

/// Returns the decision of `posted` on the candidate `id`, refusing a
/// reason that is blank or too long and a deferral without a day after
/// today.
fn checked(id: Uuid, posted: &Decision) -> Result<steward::Decision, Box<Response>> {
    let reason = posted.reason.trim();
    if reason.is_empty() || reason.chars().count() > REASON {
        return Err(Box::new(problem::refuse(Kind::ReasonRequired, NO_REASON)));
    }
    let no_day = || Box::new(problem::refuse(Kind::InvalidRequest, NO_DAY));
    let verdict = match (posted.verdict, posted.until.as_deref()) {
        (Verdict::Link, None) => steward::Verdict::Link,
        (Verdict::NotAMatch, None) => steward::Verdict::NotAMatch,
        (Verdict::Defer, Some(until)) => {
            let until: jiff::civil::Date = until.parse().map_err(|_unread| no_day())?;
            let today = jiff::ZonedDateTime::now()
                .with_time_zone(jiff::tz::TimeZone::UTC)
                .date();
            if until <= today {
                return Err(no_day());
            }
            steward::Verdict::Defer { until }
        }
        _ => return Err(no_day()),
    };
    Ok(steward::Decision {
        candidate: id,
        verdict,
        a_version: posted.a_version,
        b_version: posted.b_version,
        reason: reason.to_owned(),
    })
}

/// The name a log line gives a verdict.
const fn verdict_name(verdict: steward::Verdict) -> &'static str {
    match verdict {
        steward::Verdict::Link => "link",
        steward::Verdict::NotAMatch => "not-a-match",
        steward::Verdict::Defer { .. } => "defer",
    }
}

/// The kind of error a refused decision's log line names.
fn feed_error(error: &feed::FeedError) -> &'static str {
    tracing::error!(error = %ferrohealth_server::run::chain(error), "a steward decision could not be made");
    "decision"
}

/// One queue row as the store holds it.
#[derive(sqlx::FromRow)]
pub(super) struct QueueRow {
    id: Uuid,
    score: f64,
    grade: String,
    status: String,
    created_at: String,
    deferred_until: Option<String>,
    a_domain: Uuid,
    a_system: String,
    a_name: String,
    a_kind: String,
    a_demographics: String,
    b_domain: Uuid,
    b_system: String,
    b_name: String,
    b_kind: String,
    b_demographics: String,
    changed: bool,
}

/// The candidates `c` with their two records and the records' domains, which a
/// `WHERE` follows.
macro_rules! queue_from {
    () => {
        " FROM pix.candidate c
         JOIN pix.source_record ra ON ra.id = c.record_a
         JOIN pix.identifier_domain da ON da.id = ra.domain_id
         JOIN pix.source_record rb ON rb.id = c.record_b
         JOIN pix.identifier_domain db ON db.id = rb.domain_id
         "
    };
}

/// The filters of the queue on [`queue_from`], `$1` to `$3`, after which
/// candidates `{which}` names.
const FILTERS: &str = "($1::text IS NULL OR c.grade = $1)
           AND ($2::text IS NULL OR da.system = $2 OR db.system = $2)
           AND ($3::integer IS NULL OR c.created_at <= now() - make_interval(days => $3))";

/// The `SELECT` of a [`QueueRow`] from candidate `c`, what its two records
/// state now, whether that is what it was scored on, and their domains, which
/// a `WHERE`, an `ORDER BY` and a `LIMIT` follow. It names the format of a time
/// as `{UTC}`.
macro_rules! queue_rows {
    () => {
        concat!(
            "SELECT c.id, c.score, c.grade, c.status,
                to_char(c.created_at AT TIME ZONE 'UTC', '{UTC}') AS created_at,
                to_char(c.deferred_until AT TIME ZONE 'UTC', '{UTC}') AS deferred_until,
                da.id AS a_domain, da.system AS a_system, da.name AS a_name, da.kind AS a_kind,
                (SELECT v.demographics::text FROM pix.source_record_version v
                 WHERE v.record_id = ra.id AND v.version = ra.head_version) AS a_demographics,
                db.id AS b_domain, db.system AS b_system, db.name AS b_name, db.kind AS b_kind,
                (SELECT v.demographics::text FROM pix.source_record_version v
                 WHERE v.record_id = rb.id AND v.version = rb.head_version) AS b_demographics,
                EXISTS (
                    SELECT 1
                    FROM (VALUES (ra.id, c.a_version, ra.head_version),
                                 (rb.id, c.b_version, rb.head_version)) AS s (record, scored, head)
                    JOIN pix.source_record_version v ON v.record_id = s.record AND v.version = s.scored
                    JOIN pix.source_record_version h ON h.record_id = s.record AND h.version = s.head
                    WHERE s.scored <> s.head AND v.demographics <> h.demographics
                ) AS changed",
            $crate::operator::candidates::queue_from!()
        )
    };
}
pub(super) use {queue_from, queue_rows};

impl TryFrom<QueueRow> for CandidateRow {
    type Error = OperatorError;

    fn try_from(row: QueueRow) -> Result<Self, Self::Error> {
        Ok(Self {
            id: row.id.to_string(),
            a: side(
                row.a_domain,
                row.a_system,
                row.a_name,
                &row.a_kind,
                &row.a_demographics,
            )?,
            b: side(
                row.b_domain,
                row.b_system,
                row.b_name,
                &row.b_kind,
                &row.b_demographics,
            )?,
            score: row.score,
            grade: grade(&row.grade)?,
            status: status(&row.status)?,
            changed: row.changed,
            created_at: row.created_at,
            deferred_until: row.deferred_until,
        })
    }
}

/// Reads the persons the records of the candidates of `rows` are linked
/// to now, each once: the persons those rows show.
///
/// # Errors
///
/// Returns [`OperatorError`] when the store cannot be read.
pub(super) async fn shown_persons(
    connection: &mut PgConnection,
    rows: &[QueueRow],
) -> Result<Vec<Uuid>, OperatorError> {
    let ids: Vec<Uuid> = rows.iter().map(|row| row.id).collect();
    Ok(sqlx::query_scalar(
        "SELECT DISTINCT l.person_id
         FROM pix.candidate c
         JOIN pix.link l ON l.record_id IN (c.record_a, c.record_b) AND upper_inf(l.valid)
         WHERE c.id = ANY($1)
         ORDER BY l.person_id",
    )
    .bind(&ids)
    .fetch_all(&mut *connection)
    .await?)
}

/// Reads the page of the queue `query` admits, and the persons it shows.
async fn read_queue(
    operator: &Operator,
    query: &CandidateQuery,
) -> Result<(Candidates, Vec<Uuid>), OperatorError> {
    let limit = query.limit.unwrap_or(PAGE).clamp(1, MAX_LIMIT);
    let mut snapshot = snapshot(&operator.store).await?;
    let which = if query.deferred {
        "(c.status = 'deferred' AND c.deferred_until > now())"
    } else {
        IN_QUEUE
    };
    let grade = query.grade.map(grade_code);
    // NOTE: no specification governs this: our own design; more days than the store counts
    // is no filter it can apply, so it applies none.
    let days = query
        .older_than_days
        .and_then(|days| i32::try_from(days).ok());
    // The total is counted apart from the page, so a page past the end still has it.
    let total: i64 = sqlx::query_scalar(sqlx::AssertSqlSafe(format!(
        concat!(
            "SELECT count(*)",
            queue_from!(),
            "WHERE {which} AND {FILTERS}"
        ),
        which = which,
        FILTERS = FILTERS,
    )))
    .bind(grade)
    .bind(query.domain.as_deref())
    .bind(days)
    .fetch_one(&mut *snapshot)
    .await?;
    let total = crate::operator::count(total);
    let rows: Vec<QueueRow> = sqlx::query_as(sqlx::AssertSqlSafe(format!(
        concat!(
            queue_rows!(),
            "WHERE {which} AND {FILTERS}
         ORDER BY {QUEUE_ORDER}
         LIMIT $4 OFFSET $5"
        ),
        which = which,
        FILTERS = FILTERS,
        QUEUE_ORDER = QUEUE_ORDER,
        UTC = UTC,
    )))
    .bind(grade)
    .bind(query.domain.as_deref())
    .bind(days)
    .bind(i64::from(limit))
    .bind(i64::from(query.offset))
    .fetch_all(&mut *snapshot)
    .await?;
    let persons = shown_persons(&mut snapshot, &rows).await?;
    let last_decision_at: Option<String> = sqlx::query_scalar(sqlx::AssertSqlSafe(format!(
        "SELECT to_char(max(decided_at) AT TIME ZONE 'UTC', '{UTC}') FROM pix.candidate
         WHERE status <> 'withdrawn'"
    )))
    .fetch_one(&mut *snapshot)
    .await?;
    let candidates = rows
        .into_iter()
        .map(CandidateRow::try_from)
        .collect::<Result<Vec<_>, _>>()?;
    let shown = u64::try_from(candidates.len()).unwrap_or(u64::MAX);
    let next = (u64::from(query.offset).saturating_add(shown) < total)
        .then(|| query.offset.saturating_add(limit));
    Ok((
        Candidates {
            total,
            offset: query.offset,
            next,
            rows: candidates,
            last_decision_at,
        },
        persons,
    ))
}

/// Returns one side of a queue row.
fn side(
    domain: Uuid,
    system: String,
    name: String,
    kind: &str,
    stored: &str,
) -> Result<Side, OperatorError> {
    let patient = crate::store::demographics::patient(stored)?;
    Ok(Side {
        domain: DomainRef {
            id: domain.to_string(),
            system,
            name,
            kind: domain_kind(kind)?,
        },
        summary: demographics::shown(demographics::of(&patient)),
        death: reported(&patient),
    })
}

/// One candidate as the store holds it.
#[derive(sqlx::FromRow)]
struct CandidateFields {
    record_a: Uuid,
    record_b: Uuid,
    a_version: i32,
    b_version: i32,
    score: f64,
    grade: String,
    evidence: Option<Vec<u8>>,
    status: String,
    created_at: String,
    decided_by: Option<String>,
    decided_at: Option<String>,
    reason: Option<String>,
    deferred_until: Option<String>,
}

/// The score a candidate shows, as the store keeps one.
struct Shown {
    score: f64,
    grade: String,
    evidence: Option<Vec<u8>>,
}

/// Reads the candidate `id`, or `None` when the store holds none: a decided one
/// as it was decided, and a waiting one with what its records state now, scored
/// again when that changed. It comes with the persons it shows something of without naming them.
async fn read_one(
    operator: &Operator,
    id: Uuid,
) -> Result<Option<(Candidate, BTreeSet<Uuid>)>, OperatorError> {
    let mut snapshot = snapshot(&operator.store).await?;
    let fields: Option<CandidateFields> = sqlx::query_as(sqlx::AssertSqlSafe(format!(
        "SELECT record_a, record_b, a_version, b_version, score, grade, evidence,
                status, to_char(created_at AT TIME ZONE 'UTC', '{UTC}') AS created_at,
                decided_by, to_char(decided_at AT TIME ZONE 'UTC', '{UTC}') AS decided_at, reason,
                to_char(deferred_until AT TIME ZONE 'UTC', '{UTC}') AS deferred_until
         FROM pix.candidate WHERE id = $1"
    )))
    .bind(id)
    .fetch_optional(&mut *snapshot)
    .await?;
    let Some(fields) = fields else {
        return Ok(None);
    };
    let sealer = operator.store.sealer();
    let status = status(&fields.status)?;
    let pair = match status {
        Status::Open | Status::Deferred => feed::pair::read(&mut snapshot, id).await?,
        Status::Linked | Status::NotAMatch | Status::Withdrawn => None,
    };
    let versions = pair
        .as_ref()
        .map_or((fields.a_version, fields.b_version), |pair| {
            (pair.a.version, pair.b.version)
        });
    let changed = pair.as_ref().is_some_and(feed::pair::Pair::changed);
    let gone = pair.as_ref().is_some_and(feed::pair::Pair::gone);
    let shown = match pair.filter(|_| changed) {
        Some(pair) => {
            let scored = feed::pair::rescored(&mut snapshot, &operator.scorer, &pair).await?;
            Shown {
                score: scored.score,
                grade: scored.grade.code().to_owned(),
                evidence: Some(
                    crate::store::evidence::pack(&scored.evidence).map_err(StoreError::from)?,
                ),
            }
        }
        None => Shown {
            score: fields.score,
            grade: fields.grade,
            evidence: fields.evidence,
        },
    };
    let a = record(&mut snapshot, sealer, fields.record_a, versions.0).await?;
    let b = record(&mut snapshot, sealer, fields.record_b, versions.1).await?;
    let (previous, next) = neighbours(&mut snapshot, id).await?;
    let merges = a.person != b.person;
    let link = pair::effect(&mut snapshot, sealer, &a, &b).await?;
    let others = pair::others(&mut snapshot, id, fields.record_a, fields.record_b).await?;
    let (others, beside): (Vec<_>, Vec<_>) = others.into_iter().unzip();
    let waits = matches!(status, Status::Open | Status::Deferred);
    let mut candidate = Candidate {
        id: id.to_string(),
        status,
        changed,
        gone,
        score: shown.score,
        grade: grade(&shown.grade)?,
        evidence: evidence(shown.evidence.as_deref())?,
        a,
        b,
        thresholds: Thresholds {
            certain: operator.matching.link_at,
            probable: operator.matching.review_at,
            possible: operator.matching.possible_at,
        },
        merges,
        link,
        others,
        another_child: None,
        created_at: fields.created_at,
        decided_by: fields.decided_by,
        decided_at: fields.decided_at,
        reason: fields.reason,
        deferred_until: fields.deferred_until,
        next,
        previous,
    };
    let shown = ((fields.record_a, versions.0), (fields.record_b, versions.1));
    let seen = former::tell(&mut snapshot, &mut candidate, shown, &beside, waits).await?;
    Ok(Some((candidate, seen)))
}

/// One record of a candidate as the store holds it.
#[derive(sqlx::FromRow)]
struct RecordFields {
    head_version: i32,
    domain_id: Uuid,
    system: String,
    name: String,
    kind: String,
    demographics: String,
    began_at: String,
    person: Uuid,
    person_status: String,
}

/// Returns what `patient` states of a multiple birth, as the matching reads it.
fn birth(patient: &Patient) -> Birth {
    match Subject::from_patient(patient, BTreeSet::new()).multiple_birth {
        None => Birth::NotStated,
        Some(MultipleBirth::Unread) => Birth::Unread,
        Some(MultipleBirth::Single) => Birth::Single,
        Some(MultipleBirth::Several) => Birth::Several,
        Some(MultipleBirth::Order(order)) => Birth::Order(order),
    }
}

/// Reads the record `id` at `version`, its person and that person's
/// identifiers, masked.
pub(super) async fn record(
    connection: &mut PgConnection,
    sealer: &crate::store::seal::Sealer,
    id: Uuid,
    version: i32,
) -> Result<CandidateRecord, OperatorError> {
    let fields: RecordFields = sqlx::query_as(sqlx::AssertSqlSafe(format!(
        "SELECT r.head_version, d.id AS domain_id, d.system, d.name, d.kind,
                v.demographics::text AS demographics,
                to_char(r.created_at AT TIME ZONE 'UTC', '{UTC}') AS began_at,
                p.id AS person, p.status AS person_status
         FROM pix.source_record r
         JOIN pix.identifier_domain d ON d.id = r.domain_id
         JOIN pix.source_record_version v ON v.record_id = r.id AND v.version = $2
         JOIN LATERAL (
             SELECT l.person_id FROM pix.link l WHERE l.record_id = r.id
             ORDER BY upper_inf(l.valid) DESC, lower(l.valid) DESC LIMIT 1
         ) latest ON true
         JOIN pix.person p ON p.id = latest.person_id
         WHERE r.id = $1"
    )))
    .bind(id)
    .bind(version)
    .fetch_one(&mut *connection)
    .await?;
    let (own, _records) = person_records(connection, sealer, fields.person).await?;
    let carried = carried(connection, sealer, &[fields.person]).await?;
    let live: Vec<IdentifierRow> = own.into_iter().filter(|row| row.link.is_some()).collect();
    let records = u64::try_from(live.len()).unwrap_or(u64::MAX);
    let identifiers = live.into_iter().chain(carried).collect();
    let patient = crate::store::demographics::patient(&fields.demographics)?;
    Ok(CandidateRecord {
        id: id.to_string(),
        version,
        head_version: fields.head_version,
        domain: DomainRef {
            id: fields.domain_id.to_string(),
            system: fields.system,
            name: fields.name,
            kind: domain_kind(&fields.kind)?,
        },
        demographics: demographics::of(&patient),
        birth: birth(&patient),
        death: reported(&patient),
        before: Vec::new(),
        began_at: fields.began_at,
        person: fields.person.to_string(),
        person_status: match fields.person_status.as_str() {
            "active" => PersonStatus::Active,
            "merged" => PersonStatus::Merged,
            _ => return Err(OperatorError::Unadmitted("person status")),
        },
        identifiers,
        records,
    })
}

/// Returns the candidates before and after `id` in the queue's order.
async fn neighbours(
    connection: &mut PgConnection,
    id: Uuid,
) -> Result<(Option<String>, Option<String>), OperatorError> {
    let row: Option<(Option<Uuid>, Option<Uuid>)> = sqlx::query_as(sqlx::AssertSqlSafe(format!(
        "SELECT previous, next FROM (
             SELECT c.id,
                    lag(c.id) OVER (ORDER BY {QUEUE_ORDER}) AS previous,
                    lead(c.id) OVER (ORDER BY {QUEUE_ORDER}) AS next
             FROM pix.candidate c WHERE {IN_QUEUE} OR c.id = $1
         ) ordered WHERE id = $1"
    )))
    .bind(id)
    .fetch_optional(&mut *connection)
    .await?;
    let (previous, next) = row.unwrap_or((None, None));
    Ok((
        previous.map(|id| id.to_string()),
        next.map(|id| id.to_string()),
    ))
}

/// Returns the first candidate in the queue's order once `id` was decided.
async fn next_after(operator: &Operator, id: Uuid) -> Result<Option<String>, OperatorError> {
    let mut snapshot = snapshot(&operator.store).await?;
    let (_previous, next) = neighbours(&mut snapshot, id).await?;
    if next.is_some() {
        return Ok(next);
    }
    let first: Option<Uuid> = sqlx::query_scalar(sqlx::AssertSqlSafe(format!(
        "SELECT c.id FROM pix.candidate c WHERE {IN_QUEUE} ORDER BY {QUEUE_ORDER} LIMIT 1"
    )))
    .fetch_optional(&mut *snapshot)
    .await?;
    Ok(first.map(|id| id.to_string()))
}

/// Returns the status the store spells `stored`.
fn status(stored: &str) -> Result<Status, OperatorError> {
    match stored {
        "open" => Ok(Status::Open),
        "linked" => Ok(Status::Linked),
        "not-a-match" => Ok(Status::NotAMatch),
        "deferred" => Ok(Status::Deferred),
        "withdrawn" => Ok(Status::Withdrawn),
        _ => Err(OperatorError::Unadmitted("candidate status")),
    }
}

/// Returns the store's spelling of `grade`.
const fn grade_code(grade: Grade) -> &'static str {
    match grade {
        Grade::Certain => "certain",
        Grade::Probable => "probable",
        Grade::Possible => "possible",
        Grade::CertainlyNot => "certainly-not",
    }
}

/// Reads the stored evidence as the document's: the scorer's evidence
/// unpacked, then read through its JSON form, so the document is the one
/// the evidence stored as JSON read as.
pub(super) fn evidence(stored: Option<&[u8]>) -> Result<Evidence, OperatorError> {
    let unadmitted = || OperatorError::Unadmitted("candidate evidence");
    let unpacked = crate::store::evidence::unpack(stored.ok_or_else(unadmitted)?)
        .map_err(|_unread| unadmitted())?;
    serde_json::to_value(&unpacked)
        .and_then(serde_json::from_value)
        .map_err(|_unread| unadmitted())
}

#[cfg(test)]
mod tests {
    use ferropix_operator_api::candidate::Agreement;

    use super::evidence;

    #[test]
    fn the_scorer_s_evidence_reads_as_the_document_s() {
        let matching = crate::config::section::matching::Matching::default();
        let scorer = crate::matching::scorer::Scorer::new(&matching);
        let patient = |family: &str| {
            let text = format!(
                r#"{{"resourceType":"Patient","name":[{{"family":"{family}","given":["Ada"]}}],"birthDate":"1980-02-29","gender":"female"}}"#
            );
            crate::store::demographics::patient(&text).expect("a patient")
        };
        let a = crate::matching::subject::Subject::from_patient(
            &patient("Proefsma"),
            std::collections::BTreeSet::new(),
        );
        let b = crate::matching::subject::Subject::from_patient(
            &patient("Proefsmaa"),
            std::collections::BTreeSet::new(),
        );
        let found = scorer.score(&a, &b, None);
        let stored = crate::store::evidence::pack(&found.evidence).expect("the evidence packs");
        let read = evidence(Some(&stored)).expect("the stored evidence reads as the document's");
        let json = serde_json::to_string(&found.evidence).expect("the evidence writes");
        let before: ferropix_operator_api::candidate::Evidence =
            serde_json::from_str(&json).expect("the evidence as JSON reads");
        assert_eq!(
            before, read,
            "the packed evidence reads as the document the JSON read as"
        );
        assert_eq!(read.fields.len(), found.evidence.fields.len());
        assert!(
            read.fields
                .iter()
                .any(|field| field.field == "family_name" && field.agreement != Agreement::Absent)
        );
    }
}
