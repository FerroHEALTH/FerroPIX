// SPDX-FileCopyrightText: Cadasto B.V.
// SPDX-License-Identifier: BUSL-1.1

//! The questions about whose a pseudonym is, and a steward's answer to one.
//!
//! `GET {base}/operator/pseudonyms/questions` lists the pseudonyms nobody could tell the patient
//! of when two persons were taken apart, and `POST .../{id}/answer` says whose one is
//! ([`crate::feed::placed`]).
//!
//! The list masks the pseudonym and is recorded as shown for each patient it names. No
//! specification governs the routes: our own design.

use std::collections::BTreeMap;

use axum::extract::Request;
use axum::response::Response;
use ferropix_operator_api::patient::{Masked, Summary};
use ferropix_operator_api::pseudonym::{
    Place, PlaceAnswer, PlaceAnswered, PseudonymQuestion, PseudonymQuestionQuery,
    PseudonymQuestions, QUESTIONS, QuestionedPatient,
};
use http::StatusCode;
use ihe_atna::balp::Outcome;
use sqlx::PgConnection;
use uuid::Uuid;

use crate::audit::records::{self, operator::StewardAction};
use crate::feed::minted_records;
use crate::feed::placed::{self, again};
use crate::feed::steward::DecideError;
use crate::operator::merges::{context, reasoned};
use crate::operator::person::UTC;
use crate::operator::{Operator, OperatorError, count, demographics, search, snapshot, wire};
use crate::outcome;
use crate::pdqm::patient::{ServedRow, served, shown};
use crate::problem::{self, Kind};
use crate::store::record::PersonId;
use crate::store::xref::{asked, identifiers_of};

/// The detail of an id that names no question.
const NO_SUCH_QUESTION: &str = "no question about a pseudonym has this id";

/// The detail of a list asked by what is no id.
const NOT_IDS: &str = "`ids` names questions about a pseudonym, separated by commas";

/// The detail of an answer that names no patient.
const NOT_WHOSE: &str = "`whose` is `first`, `neither` or the id of one of the other patients";

/// The detail of a question that was answered, or whose patients moved, meanwhile.
const STALE: &str =
    "the question was answered or its patients changed meanwhile; read the list again";

/// Answers the open questions, those about a pseudonym its patient has first and then the
/// oldest, and the ones that can be answered again; with `ids` those questions alone.
pub async fn list(operator: &Operator, request: Request) -> Response {
    let (parts, _body) = request.into_parts();
    let query: PseudonymQuestionQuery = match wire::query(&parts) {
        Ok(query) => query,
        Err(refused) => return *refused,
    };
    let ids = match query.ids.map(|ids| {
        ids.split(',')
            .map(wire::uuid)
            .collect::<Option<Vec<Uuid>>>()
    }) {
        Some(None) => return problem::refuse(Kind::InvalidRequest, NOT_IDS),
        Some(ids) => ids,
        None => None,
    };
    wire::shown(operator, &parts, read(operator, ids.as_deref()).await).await
}

/// Answers the question the matched route's `{id}` names as the request says.
pub async fn answer(operator: &Operator, request: Request) -> Response {
    let stated = |posted: &PlaceAnswer| posted.reason.clone();
    let (parts, question, posted, reason) = match reasoned(request, NO_SUCH_QUESTION, stated).await
    {
        Ok(asked) => asked,
        Err(refused) => return *refused,
    };
    let place = match posted.whose {
        Place::First => placed::Place::First,
        Place::Neither => placed::Place::Neither,
        Place::Other(person) => match wire::uuid(&person) {
            Some(person) => placed::Place::Other(PersonId::from_uuid(person)),
            None => return problem::refuse(Kind::InvalidRequest, NOT_WHOSE),
        },
    };
    let context = context(&parts);
    let made = placed::answer(&operator.store, question, place, &reason, &context).await;
    let (transaction, placed) = match made {
        Ok(made) => made,
        Err(DecideError::NotFound) => return problem::refuse(Kind::NotFound, NO_SUCH_QUESTION),
        Err(DecideError::Stale) => return problem::refuse(Kind::Stale, STALE),
        Err(DecideError::Feed(error)) if error.retryable() => {
            return problem::refuse(Kind::Stale, STALE);
        }
        Err(error) => {
            tracing::error!(error = %ferrohealth_server::run::chain(&error), "a question about a pseudonym could not be answered");
            return wire::failed(&OperatorError::Unadmitted("pseudonym question"));
        }
    };
    let call = records::Call::of_request(&parts, &operator.endpoint);
    let mut exchanges: Vec<_> = placed
        .persons
        .iter()
        .map(|person| {
            let patient = format!("Patient/{}", person.uuid());
            records::operator::steward(&call, StewardAction::Decide, &patient, Outcome::Success)
        })
        .collect();
    exchanges.extend(minted_records(&call, &placed.minted));
    if let Err(refused) = wire::commit(operator, transaction, &exchanges).await {
        return *refused;
    }
    operator.store.announced();
    tracing::info!("a steward said whose a pseudonym is");
    let answer = PlaceAnswered {
        action: placed.action.to_string(),
        merge: placed.merge.map(|merge| merge.to_string()),
    };
    outcome::body(StatusCode::OK, &answer, wire::JSON)
}

/// One question as the list reads it, each patient followed to who they are now.
#[derive(sqlx::FromRow)]
struct Row {
    id: Uuid,
    namespace: String,
    name: String,
    value: Uuid,
    made_at: String,
    asked_at: String,
    aside: bool,
    made_for: Vec<Uuid>,
    first: Option<Uuid>,
    others: Vec<Uuid>,
}

/// Reads the open questions and those that can be answered again, of `ids` alone when given, and
/// the persons they show.
async fn read(
    operator: &Operator,
    ids: Option<&[Uuid]>,
) -> Result<(PseudonymQuestions, Vec<Uuid>), OperatorError> {
    let mut snapshot = snapshot(&operator.store).await?;
    let total: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM pix.pseudonym_question
         WHERE state = 'open' AND ($1::uuid[] IS NULL OR id = ANY($1))",
    )
    .bind(ids)
    .fetch_one(&mut *snapshot)
    .await?;
    let open = rows(
        &mut snapshot,
        "q.state = 'open'",
        "q.aside, q.asked_at, q.id",
        ids,
    )
    .await?;
    let answered = rows(&mut snapshot, again!("q"), "q.answered_at DESC, q.id", ids).await?;
    let mut persons: Vec<Uuid> = open
        .iter()
        .chain(&answered)
        .flat_map(|row| row.first.into_iter().chain(row.others.iter().copied()))
        .collect();
    persons.sort_unstable();
    persons.dedup();
    let served: Vec<ServedRow> = sqlx::query_as(served!(many, whole))
        .bind(&persons)
        .fetch_all(&mut *snapshot)
        .await?;
    let domains = search::domains(&mut snapshot).await?;
    let held = identifiers_of(&mut snapshot, operator.store.sealer(), &persons).await?;
    let mut patients = BTreeMap::new();
    for (person, stored, ..) in served {
        let held = held.get(&person).into_iter().flatten();
        let patient = QuestionedPatient {
            person: person.to_string(),
            summary: demographics::summary(Some(&stored))?,
            numbers: search::masked(&domains, held.filter(|one| !one.over))?,
        };
        patients.insert(person, patient);
    }
    let list = |rows: Vec<Row>| rows.into_iter().map(|row| listed(row, &patients)).collect();
    let questions = PseudonymQuestions {
        total: count(total),
        rows: list(open),
        answered: list(answered),
    };
    Ok((questions, persons))
}

/// Reads the first questions `q` in `order` for which `which` holds, of `ids` alone when given, both SQL of this module.
async fn rows(
    connection: &mut PgConnection,
    which: &'static str,
    order: &'static str,
    ids: Option<&[Uuid]>,
) -> Result<Vec<Row>, sqlx::Error> {
    sqlx::query_as(sqlx::AssertSqlSafe(format!(
        "WITH RECURSIVE listed AS (
             SELECT q.* FROM pix.pseudonym_question q WHERE {which} AND ($2::uuid[] IS NULL OR q.id = ANY($2))
             ORDER BY {order} LIMIT $1
         ), up (question, first, id, merged_into) AS (
             SELECT s.question, s.first, p.id, p.merged_into
             FROM (SELECT q.id, true, q.first_person FROM listed q
                   UNION ALL
                   SELECT o.question, false, o.person
                   FROM listed q JOIN pix.pseudonym_question_other o ON o.question = q.id
             ) AS s (question, first, person) JOIN pix.person p ON p.id = s.person
             UNION
             SELECT u.question, u.first, p.id, p.merged_into
             FROM up u JOIN pix.person p ON p.id = u.merged_into
         ), patient (question, id, first) AS (
             SELECT question, id, bool_or(first) FROM up WHERE merged_into IS NULL
             GROUP BY question, id
         ), made (question, record) AS (
             SELECT q.id, l.record_id
             FROM listed q JOIN pix.pseudonym n ON n.value = q.value
             JOIN pix.link l ON l.person_id = coalesce(n.minted_for, n.person_id)
                            AND l.valid @> n.minted_at
             UNION
             SELECT m.question, r.replaced_by
             FROM made m JOIN pix.source_record r ON r.id = m.record
             WHERE r.replaced_by IS NOT NULL
         )
         SELECT q.id, d.namespace, d.name, q.value, q.aside,
                (SELECT p.id FROM patient p WHERE p.question = q.id AND p.first) AS first,
                ARRAY(SELECT p.id FROM patient p WHERE p.question = q.id AND NOT p.first
                      ORDER BY p.id) AS others,
                ARRAY(SELECT p.id FROM patient p WHERE p.question = q.id AND EXISTS (
                          SELECT 1 FROM made m JOIN pix.link l ON l.record_id = m.record
                          WHERE m.question = q.id AND l.person_id = p.id
                            AND upper_inf(l.valid))) AS made_for,
                to_char(n.minted_at AT TIME ZONE 'UTC', '{UTC}') AS made_at,
                to_char(q.asked_at AT TIME ZONE 'UTC', '{UTC}') AS asked_at
         FROM listed q
         JOIN pix.pseudonym n ON n.value = q.value
         JOIN pix.pseudonym_domain d ON d.id = n.domain_id
         ORDER BY {order}"
    )))
    .bind(i64::from(QUESTIONS))
    .bind(ids)
    .fetch_all(connection)
    .await
}

/// Returns the row of the list that `row` is.
fn listed(row: Row, patients: &BTreeMap<Uuid, QuestionedPatient>) -> PseudonymQuestion {
    let patient = |person: Uuid| {
        let shown = patients.get(&person).cloned();
        shown.unwrap_or_else(|| QuestionedPatient {
            person: person.to_string(),
            summary: Summary::default(),
            numbers: Vec::new(),
        })
    };
    PseudonymQuestion {
        id: row.id.to_string(),
        namespace: row.namespace,
        name: row.name,
        last: Masked::of(&row.value.to_string()),
        made_at: row.made_at,
        asked_at: row.asked_at,
        aside: row.aside,
        made_for: match row.made_for.as_slice() {
            [one] if row.first == Some(*one) => Some(Place::First),
            [one] => Some(Place::Other(one.to_string())),
            _ => None,
        },
        first: row.first.map(patient),
        others: row.others.into_iter().map(patient).collect(),
    }
}
