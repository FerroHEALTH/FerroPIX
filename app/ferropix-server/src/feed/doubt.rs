// SPDX-FileCopyrightText: Cadasto B.V.
// SPDX-License-Identifier: BUSL-1.1

//! The question whose a pseudonym is, while records move between persons (#1466, #1470).
//!
//! A question names two patients. When a record that made one of them possible leaves it, that
//! patient is out of the question and the one the record went to takes its place: the question
//! is closed for the other patient and asked anew, so that each patient has a last word of
//! their own. When the two are one patient, nothing is in doubt. No specification governs
//! this: our own design.

use sqlx::PgConnection;
use uuid::Uuid;

use crate::feed::apart::within;
use crate::store::StoreError;
use crate::store::record::{PersonId, RecordId};

use super::belonging::Sides;

/// Asks a steward which of `sides` the pseudonym `value` is of, `aside` when it is named at
/// nobody meanwhile. A question that is open about it stays the one.
pub(super) async fn ask(
    connection: &mut PgConnection,
    value: Uuid,
    sides: Sides,
    aside: bool,
) -> Result<(), StoreError> {
    sqlx::query(
        "INSERT INTO pix.pseudonym_question (value, first_person, second_person, aside)
         VALUES ($1, $2, $3, $4)
         ON CONFLICT (value) WHERE state = 'open'
         DO UPDATE SET aside = pseudonym_question.aside OR EXCLUDED.aside",
    )
    .bind(value)
    .bind(sides.staying.uuid())
    .bind(sides.leaving.uuid())
    .bind(aside)
    .execute(&mut *connection)
    .await?;
    Ok(())
}

/// Asks the open question about `value`, which left its first patient for `now`, of the two it
/// can be of from here on.
pub(super) async fn passed(
    connection: &mut PgConnection,
    value: Uuid,
    now: PersonId,
) -> Result<(), StoreError> {
    let open: Option<Open> = sqlx::query_as(
        "SELECT q.id, q.value, true AS first, q.aside, q.second_person AS other
         FROM pix.pseudonym_question q
         WHERE q.value = $1 AND q.state = 'open' AND NOT q.aside",
    )
    .bind(value)
    .fetch_optional(&mut *connection)
    .await?;
    if let Some(open) = open {
        replace(connection, &open, now).await?;
    }
    Ok(())
}

/// Follows the records `moved`, which left one of `sides` for the other, in the open questions
/// that name the person they left for no other record, and returns the pseudonyms set aside of
/// which the doubt is over, each of the patient it is of now.
///
/// A record counts when it was in the person as the pseudonym was made. About one that its first
/// patient has, one that was there at any time until the question counts too: its results can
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
               AND (q.second_person IN (SELECT id FROM within)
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
                            AND lower(l.valid) < a.asked_at
                            AND (upper_inf(l.valid) OR upper(l.valid) > s.minted_at)
             WHERE NOT a.aside
             UNION
             SELECT m.question, r.replaced_by
             FROM made m JOIN pix.source_record r ON r.id = m.record
             WHERE r.replaced_by IS NOT NULL
         )
         SELECT a.id, a.value, a.first, a.aside,
                CASE WHEN a.first THEN a.second_person ELSE a.first_person END AS other
         FROM asked a
         WHERE EXISTS (SELECT 1 FROM made m WHERE m.question = a.id AND m.record = ANY($2))
           AND NOT EXISTS (
               SELECT 1 FROM made m JOIN pix.link l ON l.record_id = m.record
               WHERE m.question = a.id AND m.record <> ALL($2)
                 AND l.person_id = ANY($1) AND upper_inf(l.valid))
         ORDER BY a.id",
    ))
    .bind([sides.staying.uuid()])
    .bind(&moved)
    .fetch_all(&mut *connection)
    .await?;
    let mut known = Vec::new();
    for one in &open {
        if !replace(connection, one, sides.leaving).await? && one.aside {
            known.push((one.value, sides.leaving));
        }
    }
    Ok(known)
}

/// One open question of which a patient changes.
#[derive(sqlx::FromRow)]
struct Open {
    /// The question.
    id: Uuid,
    /// Its pseudonym.
    value: Uuid,
    /// Whether the patient who changes is the first of the two.
    first: bool,
    /// Whether the pseudonym is named at nobody.
    aside: bool,
    /// The patient who stays in it, `None` once erased.
    other: Option<Uuid>,
}

/// Closes `one` for the patient who stays in it and asks it anew with `now` in the place of
/// the other, and returns whether the two are of different patients still.
async fn replace(
    connection: &mut PgConnection,
    one: &Open,
    now: PersonId,
) -> Result<bool, StoreError> {
    let asked: Option<Uuid> = sqlx::query_scalar(
        "WITH RECURSIVE closed AS (
             UPDATE pix.pseudonym_question
             SET state = CASE WHEN $2 THEN 'second' ELSE 'first' END, answered_at = now()
             WHERE id = $1
         ), up (id, merged_into) AS (
             SELECT p.id, p.merged_into FROM pix.person p WHERE p.id = $3
             UNION
             SELECT p.id, p.merged_into FROM pix.person p JOIN up u ON p.id = u.merged_into
         )
         SELECT $4::uuid WHERE NOT EXISTS (SELECT 1 FROM up WHERE id = $4)",
    )
    .bind(one.id)
    .bind(one.first)
    .bind(one.other)
    .bind(now.uuid())
    .fetch_optional(&mut *connection)
    .await?;
    let Some(now) = asked else {
        return Ok(false);
    };
    let (first, second) = if one.first {
        (Some(now), one.other)
    } else {
        (one.other, Some(now))
    };
    sqlx::query(
        "INSERT INTO pix.pseudonym_question (value, first_person, second_person, aside)
         VALUES ($1, $2, $3, $4)",
    )
    .bind(one.value)
    .bind(first)
    .bind(second)
    .bind(one.aside)
    .execute(&mut *connection)
    .await?;
    Ok(true)
}
