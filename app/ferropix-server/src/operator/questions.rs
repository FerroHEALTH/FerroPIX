// SPDX-FileCopyrightText: Cadasto B.V.
// SPDX-License-Identifier: BUSL-1.1

//! The messages about another person that wait for a steward, and their answer
//! ([`crate::feed::waiting`], #1428).
//!
//! `GET {base}/operator/questions` lists the open questions, those that report a
//! death first and then the oldest, or the answered ones, and
//! `GET {base}/operator/questions/{id}` shows both persons with what
//! waits and whom "one patient" can join. Both show the patient who has the number, so they are
//! recorded as a read of that person, and the page as one of whom it can join too; the person of
//! the messages is in no index, and no record names them. An answer and
//! its undo carry the version the steward read and a reason, are refused `409` when what
//! they read changed, and write one steward action and a BALP Patient Update before they
//! commit. No specification governs this: our own design.

use std::collections::BTreeMap;

use axum::extract::Request;
use axum::response::Response;
use ferropix_operator_api::patient::{Channel, Masked, Summary};
use ferropix_operator_api::question::{
    Answer, Answered, Joins, MAX_LIMIT, NumberPair, PAGE, Question, QuestionQuery, QuestionRow,
    Questions, State, Undo, Verdict, WaitingMessage,
};
use http::StatusCode;
use http::request::Parts;
use ihe_atna::balp::Outcome;
use sqlx::{PgConnection, Postgres, Transaction};
use uuid::Uuid;

use crate::audit::records::{self, operator::StewardAction};
use crate::feed::steward::DecideError;
use crate::feed::waiting::reports::{self, Numbers};
use crate::feed::waiting::{self, Waiting, answer, neither};
use crate::feed::{FeedError, Feeder, minted_records};
use crate::operator::merges::{context, reasoned};
use crate::operator::person::UTC;
use crate::operator::{
    Operator, OperatorError, candidates, count, demographics, domain_ref, snapshot, wire,
};
use crate::outcome;
use crate::problem::{self, Kind};
use crate::store::record::{self, RecordId};

/// The detail of an id that names no question.
pub const NO_SUCH_QUESTION: &str = "no question has this id, or its number was removed since";

/// The detail of an answer on what changed since it was read.
pub const STALE: &str =
    "the question was answered, or a message or the record changed since it was read; reload it";

/// The detail of an answer about a number whose domain was retired since the message came.
pub const RETIRED: &str =
    "the domain of the number was retired, so no message under it is applied; nothing was changed";

/// The detail of an answer whose messages do not say which patient of the number they mean.
pub const UNCLEAR: &str = "the number had another patient, and a message that waits does not say which of them it means; nothing was changed: have the source send the new name with the birth date as it was, and then the birth date";

/// The detail of an answer whose messages hold a number that is refused.
pub const NUMBER_REFUSED: &str = "a number in a message that waits is not taken any more: its domain refuses it, or it was erased; nothing was changed: have the source send the new name with the birth date as it was, and then the birth date";

/// The detail of an answer whose messages are refused for another reason.
pub const NOT_APPLIED: &str = "a message that waits is not taken any more; nothing was changed: have the source send the new name with the birth date as it was, and then the birth date";

/// The detail of an answer that would leave two patients one person.
pub const STILL_JOINED: &str = "the other patient is still in this person, by a merge or by a record of their own, so two patients would stay one person; nothing was changed: on the page of the person, undo the latest merge when it is of the time of the answer or of when the number got the other patient, or else take the record of the other patient out, and then answer or undo again";

/// The detail of an answer that names no message.
pub const NOT_A_MESSAGE: &str = "an answer names the last message that waits";

/// The questions there are: none of a removed number, and of one that was merged into another
/// only what still waits.
const ASKED: &str = "(r.active OR q.state = 'open') AND r.removed_at IS NULL";

/// Whether the number of an open question passed on to another patient while it stood.
const PASSED: &str = "(q.state = 'open' AND r.former > 0)";

/// Answers one page of the questions.
pub async fn list(operator: &Operator, request: Request) -> Response {
    let (parts, _body) = request.into_parts();
    let query: QuestionQuery = match wire::query(&parts) {
        Ok(query) => query,
        Err(refused) => return *refused,
    };
    wire::shown(operator, &parts, read_list(operator, &query).await).await
}

/// Answers the question the matched route's `{id}` names.
pub async fn one(operator: &Operator, request: Request) -> Response {
    let (parts, _body) = request.into_parts();
    let Some(id) = wire::path_id(&parts) else {
        return problem::refuse(Kind::NotFound, NO_SUCH_QUESTION);
    };
    let (question, others) = match read_one(operator, id).await {
        Ok(Some(read)) => read,
        Ok(None) => return problem::refuse(Kind::NotFound, NO_SUCH_QUESTION),
        Err(error) => return wire::failed(&error),
    };
    let mut persons = vec![question.record.person.clone()];
    persons.extend(others.iter().map(Uuid::to_string));
    if let Err(refused) = wire::record_read(operator, &parts, &persons).await {
        return *refused;
    }
    outcome::body(StatusCode::OK, &question, wire::JSON)
}

/// Gives the answer the request posts to the question the matched route's `{id}` names.
pub async fn answer(operator: &Operator, request: Request) -> Response {
    let done = Box::pin(answered(operator, request)).await;
    done.unwrap_or_else(|refused| *refused)
}

/// [`answer()`], with a refusal of what was posted as the error.
async fn answered(operator: &Operator, request: Request) -> Result<Response, Box<Response>> {
    let stated = |posted: &Answer| posted.reason.clone();
    let (parts, question, posted, reason) = reasoned(request, NO_SUCH_QUESTION, stated).await?;
    let Some(message) = wire::uuid(&posted.message) else {
        return Err(Box::new(problem::refuse(
            Kind::InvalidRequest,
            NOT_A_MESSAGE,
        )));
    };
    let given = answer::Answer {
        question,
        version: posted.version,
        message,
        reason,
    };
    let feeder = Feeder::new(operator.store.clone(), &operator.matching);
    let context = context(&parts);
    let made = match posted.verdict {
        Verdict::OnePatient => answer::one(&feeder, &given, &context).await,
        Verdict::AnotherPatient => answer::another(&feeder, &given, &context).await,
        Verdict::Neither => neither::neither(&operator.store, &given, &context).await,
    };
    Ok(finish(operator, &parts, made).await)
}

/// Undoes the answer to the question the matched route's `{id}` names.
pub async fn undo(operator: &Operator, request: Request) -> Response {
    let done = Box::pin(undone(operator, request)).await;
    done.unwrap_or_else(|refused| *refused)
}

/// [`undo`], with a refusal of what was posted as the error.
async fn undone(operator: &Operator, request: Request) -> Result<Response, Box<Response>> {
    let stated = |posted: &Undo| posted.reason.clone();
    let (parts, question, posted, reason) = reasoned(request, NO_SUCH_QUESTION, stated).await?;
    let undo = answer::Undo {
        question,
        version: posted.version,
        reason,
    };
    let feeder = Feeder::new(operator.store.clone(), &operator.matching);
    let made = answer::undo(&feeder, &undo, &context(&parts)).await;
    Ok(finish(operator, &parts, made).await)
}

/// Commits what was `made` with its audit record, and answers it.
async fn finish(
    operator: &Operator,
    parts: &Parts,
    made: Result<(Transaction<'static, Postgres>, answer::Answered), DecideError>,
) -> Response {
    let (transaction, answered) = match made {
        Ok(made) => made,
        Err(DecideError::NotFound) => return problem::refuse(Kind::NotFound, NO_SUCH_QUESTION),
        Err(DecideError::Stale) => return problem::refuse(Kind::Stale, STALE),
        Err(DecideError::StillJoined) => {
            return problem::refuse(Kind::StillOnePerson, STILL_JOINED);
        }
        Err(DecideError::Feed(error)) if error.retryable() => {
            return problem::refuse(Kind::Stale, STALE);
        }
        Err(DecideError::Feed(FeedError::UnknownDomain)) => {
            return problem::refuse(Kind::Retired, RETIRED);
        }
        Err(DecideError::Feed(error)) if error.refuses_change() => {
            return problem::refuse(Kind::MessageRefused, unapplied(&error));
        }
        Err(error) => {
            tracing::error!(error = %ferrohealth_server::run::chain(&error), "an answer to a question could not be applied");
            return wire::failed(&OperatorError::Unadmitted("waiting message"));
        }
    };
    let Some(person) = answered.person else {
        return wire::failed(&OperatorError::Unadmitted("record without a person"));
    };
    let person = person.uuid().to_string();
    let call = records::Call::of_request(parts, &operator.endpoint);
    let patient = format!("Patient/{person}");
    let exchange =
        records::operator::steward(&call, StewardAction::Decide, &patient, Outcome::Success);
    let mut exchanges = vec![exchange];
    exchanges.extend(minted_records(&call, &answered.minted));
    if let Err(refused) = wire::commit(operator, transaction, &exchanges).await {
        return *refused;
    }
    operator.store.announced();
    tracing::info!("a steward answered a question about a waiting message or undid the answer");
    let answer = Answered {
        action: answered.action.to_string(),
        person,
        written: answered.written,
    };
    outcome::body(StatusCode::OK, &answer, wire::JSON)
}

/// Returns why `error` refuses a message that waits, with what helps.
const fn unapplied(error: &FeedError) -> &'static str {
    match error {
        FeedError::HolderUnclear(_) => UNCLEAR,
        FeedError::Identifier { .. } | FeedError::Erased(_) => NUMBER_REFUSED,
        _ => NOT_APPLIED,
    }
}

/// Returns where a question stands that the store spells `stored`.
fn state(stored: &str) -> Result<State, OperatorError> {
    match stored {
        "open" => Ok(State::Open),
        "one" => Ok(State::OnePatient),
        "another" => Ok(State::AnotherPatient),
        "neither" => Ok(State::Neither),
        _ => Err(OperatorError::Unadmitted("question state")),
    }
}

/// One question as the list reads it.
#[derive(sqlx::FromRow)]
struct ListRow {
    id: Uuid,
    record_id: Uuid,
    state: String,
    joined: bool,
    passed: bool,
    whose: bool,
    domain_id: Uuid,
    system: String,
    name: String,
    kind: String,
    demographics: String,
    person: Uuid,
    asked_at: String,
    last_at: String,
    times: i32,
    answered_at: Option<String>,
}

/// Reads the page `query` asks for, and the persons it shows.
async fn read_list(
    operator: &Operator,
    query: &QuestionQuery,
) -> Result<(Questions, Vec<Uuid>), OperatorError> {
    let limit = query.limit.unwrap_or(PAGE).clamp(1, MAX_LIMIT);
    let mut snapshot = snapshot(&operator.store).await?;
    let (which, order) = if query.answered {
        ("q.state <> 'open'", "q.answered_at DESC, q.id DESC")
    } else {
        ("q.state = 'open'", "q.death DESC, q.asked_at, q.id")
    };
    let total: i64 = sqlx::query_scalar(sqlx::AssertSqlSafe(format!(
        "SELECT count(*) FROM pix.holder_question q
         JOIN pix.source_record r ON r.id = q.record_id
         WHERE {which} AND {ASKED}"
    )))
    .fetch_one(&mut *snapshot)
    .await?;
    let total = count(total);
    let rows: Vec<ListRow> = sqlx::query_as(sqlx::AssertSqlSafe(format!(
        "SELECT q.id, q.record_id, q.state, NOT r.active AS joined, {PASSED} AS passed,
                q.whose, d.id AS domain_id, d.system, d.name, d.kind,
                v.demographics::text AS demographics,
                (SELECT l.person_id FROM pix.link l WHERE l.record_id = r.id
                 ORDER BY upper_inf(l.valid) DESC, lower(l.valid) DESC LIMIT 1) AS person,
                to_char(q.asked_at AT TIME ZONE 'UTC', '{UTC}') AS asked_at,
                to_char(q.last_at AT TIME ZONE 'UTC', '{UTC}') AS last_at, q.times,
                to_char(q.answered_at AT TIME ZONE 'UTC', '{UTC}') AS answered_at
         FROM pix.holder_question q
         JOIN pix.source_record r ON r.id = q.record_id
         JOIN pix.source_record_version v ON v.record_id = r.id AND v.version = r.head_version
         JOIN pix.identifier_domain d ON d.id = r.domain_id
         WHERE {which} AND {ASKED}
         ORDER BY {order} LIMIT $1 OFFSET $2"
    )))
    .bind(i64::from(limit))
    .bind(i64::from(query.offset))
    .fetch_all(&mut *snapshot)
    .await?;
    let ids: Vec<Uuid> = rows.iter().map(|row| row.id).collect();
    let waiting = waiting::messages(&mut snapshot, operator.store.sealer(), &ids).await?;
    let mut persons: Vec<Uuid> = rows.iter().map(|row| row.person).collect();
    persons.sort_unstable();
    persons.dedup();
    let mut page = Vec::with_capacity(rows.len());
    for row in rows {
        let waiting = waiting.get(&row.id).map_or(&[][..], Vec::as_slice);
        let held = RecordId::from_uuid(row.record_id);
        let lives = answer::alive(&mut snapshot, &operator.store, held, waiting).await?;
        page.push(listed(row, waiting, lives)?);
    }
    let rows = page;
    let shown = u64::try_from(rows.len()).unwrap_or(u64::MAX);
    let next = (u64::from(query.offset).saturating_add(shown) < total)
        .then(|| query.offset.saturating_add(limit));
    let page = Questions {
        total,
        offset: query.offset,
        next,
        rows,
    };
    Ok((page, persons))
}

/// Returns the row of the list that `row` is, with the person of the messages `waiting`, which
/// ask whether the patient lives when `lives` says so.
fn listed(row: ListRow, waiting: &[Waiting], lives: bool) -> Result<QuestionRow, OperatorError> {
    let who = if row.whose {
        waiting::together
    } else {
        waiting::said
    };
    let said = || -> Summary { demographics::shown(demographics::of(&who(waiting))) };
    Ok(QuestionRow {
        id: row.id.to_string(),
        state: state(&row.state)?,
        joined: row.joined,
        passed: row.passed,
        whose: row.whose,
        domain: domain_ref(row.domain_id, row.system, row.name, &row.kind)?,
        held: demographics::summary(Some(&row.demographics))?,
        said: (!waiting.is_empty()).then(said),
        death: reports::death(waiting),
        lives,
        asked_at: row.asked_at,
        last_at: row.last_at,
        times: u64::try_from(row.times).unwrap_or_default(),
        answered_at: row.answered_at,
    })
}

/// One question as its page reads it.
#[derive(sqlx::FromRow)]
#[expect(
    clippy::struct_excessive_bools,
    reason = "each field is one fact of the question, which its page reads by its name"
)]
struct Fields {
    record_id: Uuid,
    head_version: i32,
    state: String,
    joined: bool,
    passed: bool,
    whose: bool,
    passes_on: bool,
    answered_version: Option<i32>,
    asked_at: String,
    last_at: String,
    times: i32,
    answered_at: Option<String>,
    before_sealed: Option<Vec<u8>>,
}

/// Reads the question `id` with the persons its answer can join, `None` when the store holds
/// none that can be answered.
async fn read_one(
    operator: &Operator,
    id: Uuid,
) -> Result<Option<(Question, Vec<Uuid>)>, OperatorError> {
    let mut snapshot = snapshot(&operator.store).await?;
    let fields: Option<Fields> = sqlx::query_as(sqlx::AssertSqlSafe(format!(
        "SELECT q.record_id, r.head_version, q.state, NOT r.active AS joined, {PASSED} AS passed,
                q.whose, q.whose AND (q.state <> 'open' OR (r.active AND r.former = 0)) AS passes_on,
                q.answered_version, q.times, q.before_sealed,
                to_char(q.asked_at AT TIME ZONE 'UTC', '{UTC}') AS asked_at,
                to_char(q.last_at AT TIME ZONE 'UTC', '{UTC}') AS last_at,
                to_char(q.answered_at AT TIME ZONE 'UTC', '{UTC}') AS answered_at
         FROM pix.holder_question q JOIN pix.source_record r ON r.id = q.record_id
         WHERE q.id = $1 AND {ASKED}"
    )))
    .bind(id)
    .fetch_optional(&mut *snapshot)
    .await?;
    let Some(fields) = fields else {
        return Ok(None);
    };
    let keys = operator.store.sealer();
    let before = fields
        .before_sealed
        .map(|sealed| answer::before(keys, id, &sealed))
        .transpose()?;
    let (record, version) = (fields.record_id, fields.head_version);
    let held = RecordId::from_uuid(record);
    let changed = match fields.answered_version {
        Some(written) => answer::differ(&mut snapshot, held, (written, version)).await?,
        None => false,
    };
    let waiting = waiting::messages(&mut snapshot, keys, &[id]).await?;
    let waiting: Vec<Waiting> = waiting.into_values().flatten().collect();
    let domains = record::domains(&mut *snapshot).await?;
    let carried = reports::carried(&mut snapshot, keys, held, &domains).await?;
    let numbers = if let Some(before) = &before {
        (reports::stated(keys, &domains, [before]), carried)
    } else {
        let patients = waiting.iter().map(|one| &one.patient);
        (carried, reports::stated(keys, &domains, patients))
    };
    let lives = answer::alive(&mut snapshot, &operator.store, held, &waiting).await?;
    let asked = !waiting.is_empty() && !fields.joined && !fields.passed;
    let (others, joins) = if asked {
        joinable(&mut snapshot, record, &numbers.1).await?
    } else {
        (Vec::new(), None)
    };
    let shown = !waiting.is_empty() || before.is_some();
    let numbers = if shown {
        compared(&mut snapshot, &numbers).await?
    } else {
        Vec::new()
    };
    let now: String = sqlx::query_scalar(
        "SELECT demographics::text FROM pix.source_record_version
         WHERE record_id = $1 AND version = $2",
    )
    .bind(record)
    .bind(version)
    .fetch_one(&mut *snapshot)
    .await?;
    let now = crate::store::demographics::patient(&now)?;
    let who = if fields.whose {
        waiting::together
    } else {
        waiting::said
    };
    let said = (!waiting.is_empty()).then(|| demographics::of(&who(&waiting)));
    let death = reports::death(&waiting);
    let stores = answer::stores(&mut snapshot, held, (&now, lives), &waiting).await?;
    let died = death.is_some() || reports::reported(&now).is_some();
    let question = Question {
        id: id.to_string(),
        state: state(&fields.state)?,
        joined: fields.joined,
        passed: fields.passed,
        passes_on: fields.passes_on,
        asked_at: fields.asked_at,
        last_at: fields.last_at,
        times: u64::try_from(fields.times).unwrap_or_default(),
        answered_at: fields.answered_at,
        record: candidates::record(&mut snapshot, keys, record, version).await?,
        held_death: reports::reported(&now),
        numbers,
        said,
        death,
        stores,
        lives,
        messages: waiting.iter().map(|one| message(one, died)).collect(),
        before: before.as_ref().map(demographics::of),
        before_death: before.as_ref().and_then(reports::reported),
        changed,
        joins,
    };
    Ok(Some((question, others)))
}

/// Returns the persons other than that of `record` who have one of the numbers `stated`, and
/// what the page says of them, `None` when there are none.
///
/// It says whom an answer can join: the matching can still keep them apart.
async fn joinable(
    connection: &mut PgConnection,
    record: Uuid,
    stated: &Numbers,
) -> Result<(Vec<Uuid>, Option<Joins>), OperatorError> {
    let (domains, digests): (Vec<Uuid>, Vec<&[u8]>) = stated
        .iter()
        .flat_map(|(domain, numbers)| numbers.keys().map(|hmac| (*domain, hmac.as_slice())))
        .unzip();
    let (persons, records, sources, pseudonyms): (Vec<Uuid>, i64, Vec<String>, bool) =
        sqlx::query_as(
            "WITH RECURSIVE said (domain_id, hmac) AS (
                 SELECT * FROM unnest($2::uuid[], $3::bytea[])
             ), standing (id, version, domain_id, hmac, person_id) AS NOT MATERIALIZED (
                 SELECT r.id, r.head_version, r.domain_id, r.identifier_hmac, l.person_id
                 FROM pix.source_record r
                 JOIN pix.link l ON l.record_id = r.id AND upper_inf(l.valid)
                 WHERE r.active AND r.removed_at IS NULL
             ), own (person_id) AS (
                 SELECT person_id FROM pix.link WHERE record_id = $1 AND upper_inf(valid)
             ), other (person_id) AS (
                 SELECT s.person_id FROM said n
                 JOIN standing s ON s.domain_id = n.domain_id AND s.hmac = n.hmac
                 UNION
                 SELECT s.person_id FROM said n
                 JOIN pix.carried_identifier c
                   ON c.domain_id = n.domain_id AND c.identifier_hmac = n.hmac
                 JOIN standing s ON s.id = c.record_id AND s.version = c.version
                 EXCEPT
                 SELECT person_id FROM own
             ), line (other, id) AS (
                 (SELECT false, person_id FROM own UNION ALL SELECT true, person_id FROM other)
                 UNION
                 SELECT l.other, p.id FROM pix.person p JOIN line l ON p.merged_into = l.id
             )
             SELECT ARRAY(SELECT person_id FROM other ORDER BY person_id),
                    (SELECT count(*) FROM standing s JOIN other o ON o.person_id = s.person_id),
                    ARRAY(SELECT DISTINCT d.name FROM standing s
                          JOIN other o ON o.person_id = s.person_id
                          JOIN pix.identifier_domain d ON d.id = s.domain_id
                          ORDER BY d.name),
                    EXISTS (SELECT 1 FROM line a
                            JOIN pix.pseudonym held ON held.person_id = a.id
                            JOIN pix.pseudonym given ON given.domain_id = held.domain_id
                            JOIN line b ON b.id = given.person_id
                            WHERE b.other AND NOT a.other)",
        )
        .bind(record)
        .bind(domains)
        .bind(digests)
        .fetch_one(connection)
        .await?;
    let joins = (!persons.is_empty()).then(|| Joins {
        sources,
        records: count(records),
        pseudonyms,
    });
    Ok((persons, joins))
}

/// Returns the numbers `first` and `second` hold, side by side by their domain.
async fn compared(
    connection: &mut PgConnection,
    (first, second): &(Numbers, Numbers),
) -> Result<Vec<NumberPair>, OperatorError> {
    let rows: Vec<(Uuid, String, String, String)> = sqlx::query_as(
        "SELECT id, system, name, kind FROM pix.identifier_domain ORDER BY name, id",
    )
    .fetch_all(connection)
    .await?;
    let mut pairs = Vec::new();
    for (id, system, name, kind) in rows {
        let (one, other) = (first.get(&id), second.get(&id));
        if one.or(other).is_none() {
            continue;
        }
        let masked = |numbers: Option<&BTreeMap<[u8; 32], Masked>>| {
            numbers.map_or_else(Vec::new, |all| all.values().cloned().collect())
        };
        pairs.push(NumberPair {
            domain: domain_ref(id, system, name, &kind)?,
            first: masked(one),
            second: masked(other),
            same: one
                .zip(other)
                .map(|(one, other)| one.keys().eq(other.keys())),
        });
    }
    Ok(pairs)
}

/// Returns `waiting` as the page of its question on the patient `held` shows it.
fn message(waiting: &Waiting, died: bool) -> WaitingMessage {
    WaitingMessage {
        id: waiting.id.to_string(),
        received_at: waiting
            .received_at
            .strftime("%Y-%m-%dT%H:%M:%SZ")
            .to_string(),
        channel: match waiting.channel() {
            record::Channel::V2 => Channel::V2,
            record::Channel::Fhir | record::Channel::Pmir => Channel::Fhir,
        },
        kinds: waiting.kinds(died),
        death: reports::reported(&waiting.patient),
        demographics: demographics::of(&waiting.patient),
    }
}
