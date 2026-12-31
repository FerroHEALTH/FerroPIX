// SPDX-FileCopyrightText: Cadasto B.V.
// SPDX-License-Identifier: BUSL-1.1

//! The question whose a pseudonym is, while records move between persons (#1466, #1470).
//!
//! A question names every patient the pseudonym can be of (#1473): the first, and each other
//! one whose record left. When a record that made one of them possible leaves it, that patient
//! is out of the question and the one the record went to takes its place: the question is
//! closed for the others and asked anew, so that each patient has a last word of their own.
//! When all are one patient, nothing is in doubt. No specification governs this: our own design.

use sqlx::PgConnection;
use uuid::Uuid;

use crate::feed::apart::within;
use crate::store::StoreError;
use crate::store::record::{PersonId, RecordId};

use super::belonging::Sides;

/// Asks a steward which of `sides` the pseudonym `value` is of, `aside` when it is named at
/// nobody meanwhile.
///
/// A question that is open about it stays the one, and the patient who leaves is in it too.
/// It is stated anew, since that patient can have been told before that it is not theirs.
pub(super) async fn ask(
    connection: &mut PgConnection,
    value: Uuid,
    sides: Sides,
    aside: bool,
) -> Result<(), StoreError> {
    sqlx::query(
        "WITH asked AS (
             INSERT INTO pix.pseudonym_question (value, first_person, aside)
             VALUES ($1, $2, $4)
             ON CONFLICT (value) WHERE state = 'open'
             DO UPDATE SET aside = pseudonym_question.aside OR EXCLUDED.aside, stated_in = NULL
             RETURNING id
         )
         INSERT INTO pix.pseudonym_question_other (question, person)
         SELECT id, $3 FROM asked ON CONFLICT DO NOTHING",
    )
    .bind(value)
    .bind(sides.staying.uuid())
    .bind(sides.leaving.uuid())
    .bind(aside)
    .execute(&mut *connection)
    .await?;
    Ok(())
}

/// Asks the open question about `value`, which `now` has and another patient was the first of,
/// of those it can be of from here on.
pub(super) async fn passed(
    connection: &mut PgConnection,
    value: Uuid,
    now: PersonId,
) -> Result<(), StoreError> {
    let open: Option<Open> = sqlx::query_as(concat!(
        within!(),
        " SELECT q.id, q.value, true AS first, q.aside, false AS rest
         FROM pix.pseudonym_question q
         WHERE q.value = $2 AND q.state = 'open' AND NOT q.aside
           AND coalesce(q.first_person NOT IN (SELECT id FROM within), true)",
    ))
    .bind([now.uuid()])
    .bind(value)
    .fetch_optional(&mut *connection)
    .await?;
    if let Some(open) = open {
        replace(connection, &open, (now, now)).await?;
    }
    Ok(())
}

/// Follows the records `moved`, which left one of `sides` for the other, in the open questions
/// that name the person they left, and returns the pseudonyms set aside of which the doubt is
/// over, each of the patient it is of now.
///
/// The patient they went to takes the place of the one they left, and stands beside them when a
/// record that counts is there still. A record counts when it was in the person as the pseudonym
/// was made, or in the one of its first patient at any time until the question: its results can
/// stand under it as well.
///
/// One that its first patient has meanwhile is left to them ([`passed`]).
pub(super) async fn follow(
    connection: &mut PgConnection,
    moved: &[RecordId],
    sides: Sides,
) -> Result<Vec<(Uuid, PersonId)>, StoreError> {
    let moved: Vec<Uuid> = moved.iter().map(|record| record.uuid()).collect();
    let open: Vec<Open> = sqlx::query_as(concat!(
        within!(),
        ", asked AS (
             SELECT q.*, coalesce(q.first_person IN (SELECT id FROM within), false) AS first
             FROM pix.pseudonym_question q
             WHERE q.state = 'open'
               AND (EXISTS (SELECT 1 FROM pix.pseudonym_question_other o
                            WHERE o.question = q.id AND o.person IN (SELECT id FROM within))
                    OR (q.aside AND q.first_person IN (SELECT id FROM within)))
         ), made (question, record) AS (
             SELECT a.id, l.record_id
             FROM asked a JOIN pix.pseudonym s ON s.value = a.value
             JOIN pix.link l ON l.person_id = coalesce(s.minted_for, s.person_id)
                            AND l.valid @> s.minted_at
             UNION
             SELECT a.id, l.record_id
             FROM asked a JOIN pix.pseudonym s ON s.value = a.value
             JOIN pix.person h ON h.id = s.person_id
             JOIN pix.link l ON l.person_id IN (h.id, h.merged_into)
                            AND lower(l.valid) < a.stated_at
                            AND (upper_inf(l.valid) OR upper(l.valid) > s.minted_at)
             WHERE NOT a.aside
             UNION
             SELECT a.id, l.record_id
             FROM asked a JOIN pix.pseudonym s ON s.value = a.value
             JOIN pix.link l ON l.person_id IN (s.minted_for, a.first_person)
                            AND lower(l.valid) < a.stated_at
                            AND (upper_inf(l.valid) OR upper(l.valid) > s.minted_at)
             WHERE a.aside
             UNION
             SELECT m.question, r.replaced_by
             FROM made m JOIN pix.source_record r ON r.id = m.record
             WHERE r.replaced_by IS NOT NULL
         )
         SELECT a.id, a.value, a.first, a.aside, EXISTS (
                    SELECT 1 FROM made m JOIN pix.link l ON l.record_id = m.record
                    WHERE m.question = a.id AND m.record <> ALL($2)
                      AND l.person_id = ANY($1) AND upper_inf(l.valid)) AS rest
         FROM asked a
         WHERE EXISTS (SELECT 1 FROM made m WHERE m.question = a.id AND m.record = ANY($2))
         ORDER BY a.id",
    ))
    .bind([sides.staying.uuid()])
    .bind(&moved)
    .fetch_all(&mut *connection)
    .await?;
    let mut known = Vec::new();
    for one in &open {
        if one.rest {
            beside(connection, one.id, sides.leaving).await?;
        } else if !replace(connection, one, (sides.staying, sides.leaving)).await? && one.aside {
            known.push((one.value, sides.leaving));
        }
    }
    Ok(known)
}

/// Names `person` in the open question `question` too, unless they are in it, and states it
/// anew.
async fn beside(
    connection: &mut PgConnection,
    question: Uuid,
    person: PersonId,
) -> Result<(), StoreError> {
    sqlx::query(concat!(
        within!(),
        ", named AS (
             INSERT INTO pix.pseudonym_question_other (question, person)
             SELECT q.id, $1[1] FROM pix.pseudonym_question q
             WHERE q.id = $2
               AND coalesce(q.first_person NOT IN (SELECT id FROM within), true)
               AND NOT EXISTS (SELECT 1 FROM pix.pseudonym_question_other o
                               WHERE o.question = q.id AND o.person IN (SELECT id FROM within))
             RETURNING question
         )
         UPDATE pix.pseudonym_question SET stated_in = NULL
         WHERE id IN (SELECT question FROM named)",
    ))
    .bind([person.uuid()])
    .bind(question)
    .execute(&mut *connection)
    .await?;
    Ok(())
}

/// One open question of which a patient changes.
#[derive(sqlx::FromRow)]
struct Open {
    /// The question.
    id: Uuid,
    /// Its pseudonym.
    value: Uuid,
    /// Whether the patient who changes is the first.
    first: bool,
    /// Whether the pseudonym is named at nobody.
    aside: bool,
    /// Whether a record that counts stays with the patient who changes.
    rest: bool,
}

/// One patient who stays in a question.
#[derive(sqlx::FromRow)]
struct Stays {
    /// The person, as they are now.
    person: Uuid,
    /// Whether they are the first.
    first: bool,
}

/// Closes `one` for the patients who stay in it and asks it anew with `now` in the place of
/// `left`, and returns whether it can be of different patients still.
///
/// When the first patient changes, each other one stays, whoever `left` is.
async fn replace(
    connection: &mut PgConnection,
    one: &Open,
    (left, now): (PersonId, PersonId),
) -> Result<bool, StoreError> {
    let stay: Vec<Stays> = sqlx::query_as(concat!(
        within!(),
        ", closed AS (
             UPDATE pix.pseudonym_question
             SET state = CASE WHEN $3 THEN 'other' ELSE 'first' END, answered_at = now()
             WHERE id = $2
         ), up (first, id, merged_into) AS (
             SELECT s.first, p.id, p.merged_into
             FROM (SELECT true, q.first_person FROM pix.pseudonym_question q
                   WHERE q.id = $2 AND NOT $3
                   UNION ALL
                   SELECT false, o.person FROM pix.pseudonym_question_other o
                   WHERE o.question = $2
                     AND ($3 OR o.person NOT IN (SELECT id FROM within))) AS s (first, person)
             JOIN pix.person p ON p.id = s.person
             UNION
             SELECT u.first, p.id, p.merged_into FROM up u JOIN pix.person p ON p.id = u.merged_into
         )
         SELECT id AS person, bool_or(first) AS first FROM up
         WHERE merged_into IS NULL GROUP BY id ORDER BY id",
    ))
    .bind([left.uuid()])
    .bind(one.id)
    .bind(one.first)
    .fetch_all(&mut *connection)
    .await?;
    let now = now.uuid();
    if !stay.is_empty() && stay.iter().all(|patient| patient.person == now) {
        return Ok(false);
    }
    let first = if one.first {
        Some(now)
    } else {
        let mut stay = stay.iter();
        stay.find(|patient| patient.first)
            .map(|patient| patient.person)
    };
    let mut others: Vec<Uuid> = stay.iter().map(|patient| patient.person).collect();
    others.push(now);
    others.retain(|person| Some(*person) != first);
    sqlx::query(
        "WITH asked AS (
             INSERT INTO pix.pseudonym_question (value, first_person, aside)
             VALUES ($1, $2, $3) RETURNING id
         )
         INSERT INTO pix.pseudonym_question_other (question, person)
         SELECT DISTINCT a.id, o.person FROM asked a, unnest($4::uuid[]) AS o (person)",
    )
    .bind(one.value)
    .bind(first)
    .bind(one.aside)
    .bind(others)
    .execute(&mut *connection)
    .await?;
    Ok(true)
}
