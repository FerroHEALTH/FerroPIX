// SPDX-FileCopyrightText: Cadasto B.V.
// SPDX-License-Identifier: BUSL-1.1

//! Whose a pseudonym is, as a steward says it afterwards (#1466).
//!
//! A pseudonym nobody could tell the patient of when two persons were taken apart
//! ([`crate::feed::belonging`]) is named at nobody, and a question stays open. The answer
//! gives it to one of the two beside the one they have, by the merge that gives a pseudonym
//! back ([`crate::feed::returned`]), or leaves it at nobody. No specification governs it:
//! our own design.

use sqlx::{PgConnection, Postgres, Transaction};
use uuid::Uuid;

use crate::feed::announce::{self, Change};
use crate::feed::belonging::{self, Minted};
use crate::feed::link::MergeKind;
use crate::feed::link::merge::{Merged, Recording, merge_recorded};
use crate::feed::returned::RETURN;
use crate::feed::steward::DecideError;
use crate::feed::write::{self, Subjects};
use crate::feed::{Context, FeedError, merging};
use crate::store::pseudonym::withdrawn;
use crate::store::record::{PersonId, RecordId};
use crate::store::{Store, StoreError};

/// The kind of the steward action that answers a question and gives nobody a pseudonym.
pub const PLACE: &str = "pseudonym-place";

/// Whose the pseudonym of a question is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Place {
    /// The first patient's.
    First,
    /// The second patient's.
    Second,
    /// Neither's.
    Neither,
}

impl Place {
    /// How the store spells it.
    const fn state(self) -> &'static str {
        match self {
            Self::First => "first",
            Self::Second => "second",
            Self::Neither => "neither",
        }
    }
}

/// What an answer changed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Placed {
    /// The steward action that records it.
    pub action: Uuid,
    /// The patients the question named, as they are now.
    pub persons: Vec<PersonId>,
    /// Who got a pseudonym: the patient of the answer, and one who had none left.
    pub minted: Vec<Minted>,
    /// The merge that an undo takes back, `None` when the pseudonym was given to nobody.
    pub merge: Option<Uuid>,
}

/// An open question as an answer reads it.
#[derive(Clone, PartialEq, Eq, sqlx::FromRow)]
struct Asked {
    /// The pseudonym.
    value: Uuid,
    /// Its pseudonymisation domain.
    domain: Uuid,
    /// The namespace of that domain.
    namespace: String,
    /// The person its row names.
    holder: Uuid,
    /// Whether it is named at nobody.
    aside: bool,
    /// The first patient, as they are now.
    first: Option<Uuid>,
    /// The second patient, as they are now.
    second: Option<Uuid>,
}

/// Answers the open question `question` with `place` for `reason`, as `context`'s actor, and
/// returns the transaction open so the caller writes the audit record before it commits.
///
/// # Errors
///
/// Returns [`DecideError::NotFound`] when no question has the id, [`DecideError::Stale`] when
/// it was answered, a patient moved meanwhile or the answer names one who was erased, and
/// [`DecideError::Feed`] when the store refuses a statement.
pub async fn answer(
    store: &Store,
    question: Uuid,
    place: Place,
    reason: &str,
    context: &Context,
) -> Result<(Transaction<'static, Postgres>, Placed), DecideError> {
    let mut transaction = store.pool().begin().await?;
    let seen = asked(&mut transaction, question).await?;
    let ids: Vec<Uuid> = std::iter::once(seen.holder)
        .chain(seen.first)
        .chain(seen.second)
        .collect();
    let held: Vec<PersonId> = ids.into_iter().map(PersonId::from_uuid).collect();
    merging::hold(&mut transaction, &held, Vec::new()).await?;
    if asked(&mut transaction, question).await? != seen {
        return Err(DecideError::Stale);
    }
    let mut persons: Vec<PersonId> = seen
        .first
        .into_iter()
        .chain(seen.second)
        .map(PersonId::from_uuid)
        .collect();
    persons.dedup();
    let to = match place {
        Place::First => Some(seen.first.ok_or(DecideError::Stale)?),
        Place::Second => Some(seen.second.ok_or(DecideError::Stale)?),
        Place::Neither => None,
    }
    .map(PersonId::from_uuid);

    let stays = !seen.aside && place == Place::First;
    let mut minted = Vec::new();
    let mut holder = PersonId::from_uuid(seen.holder);
    if !seen.aside && !stays {
        holder = belonging::withdraw(&mut transaction, seen.value).await?;
        if let Some(first) = seen.first.map(PersonId::from_uuid) {
            minted.extend(belonging::own(&mut transaction, first, seen.domain).await?);
            announce::announce(&mut transaction, store, &[Change::Updated(first)])
                .await
                .map_err(DecideError::Feed)?;
        }
    }
    let (action, merge) = if let Some(person) = to.filter(|_| !stays) {
        let merged = give(
            &mut transaction,
            store,
            &seen,
            (holder, person),
            (reason, context),
        );
        let merged = merged.await.map_err(DecideError::Feed)?;
        minted.push(Minted {
            person,
            namespace: seen.namespace.clone(),
        });
        (merged.action, Some(merged.merge))
    } else {
        let subjects = Subjects {
            person: persons.first().copied(),
            second_person: persons.get(1).copied(),
            pseudonym_domain: Some(seen.domain),
            ..Subjects::default()
        };
        let action = write::recorded(&mut transaction, PLACE, context, subjects, Some(reason));
        (action.await?, None)
    };
    sqlx::query(
        "UPDATE pix.pseudonym_question
         SET state = $2, aside = $3, answered_at = now(), merge_id = $4
         WHERE id = $1",
    )
    .bind(question)
    .bind(place.state())
    .bind(!stays)
    .bind(merge)
    .execute(&mut *transaction)
    .await?;
    let placed = Placed {
        action,
        persons,
        minted,
        merge,
    };
    Ok((transaction, placed))
}

/// Merges `holder`, which stands for the pseudonym of `asked`, into `person`, and tells the
/// subscribers.
async fn give(
    connection: &mut PgConnection,
    store: &Store,
    asked: &Asked,
    (holder, person): (PersonId, PersonId),
    (reason, context): (&str, &Context),
) -> Result<Merged, FeedError> {
    let record = made_with(connection, asked.value, person).await?;
    let recording = Recording {
        context,
        kind: RETURN,
        names: Subjects {
            record,
            pseudonym_domain: Some(asked.domain),
            ..Subjects::default()
        },
        reason: Some(reason),
    };
    let merged = merge_recorded(connection, holder, person, MergeKind::Steward, recording).await?;
    announce::minted(connection, store, person, asked.domain).await?;
    Ok(merged)
}

/// Closes the open question about `value`, which `merge` gave to `person` another way.
pub(super) async fn given(
    connection: &mut PgConnection,
    value: Uuid,
    (person, merge): (PersonId, Uuid),
) -> Result<(), StoreError> {
    sqlx::query(
        "WITH RECURSIVE within (id) AS (
             SELECT $2::uuid
             UNION
             SELECT p.id FROM pix.person p JOIN within w ON p.merged_into = w.id
         )
         UPDATE pix.pseudonym_question SET answered_at = now(), merge_id = $3, state =
             CASE WHEN first_person IN (SELECT id FROM within) THEN 'first'
                  WHEN second_person IN (SELECT id FROM within) THEN 'second'
                  ELSE 'neither' END
         WHERE value = $1 AND state = 'open'",
    )
    .bind(value)
    .bind(person.uuid())
    .bind(merge)
    .execute(&mut *connection)
    .await?;
    Ok(())
}

/// Opens the question again that `merge` answered, once its undo left the pseudonym on
/// `merged`, which has no record: it is named at nobody only while somebody is asked (#1466).
pub(super) async fn reopened(
    connection: &mut PgConnection,
    merge: Uuid,
    merged: PersonId,
) -> Result<(), StoreError> {
    sqlx::query(concat!(
        "UPDATE pix.pseudonym_question q
         SET state = 'open', answered_at = NULL, aside = true, merge_id = NULL
         FROM pix.pseudonym s
         WHERE q.merge_id = $1 AND s.value = q.value AND s.person_id = $2 AND ",
        withdrawn!("s"),
    ))
    .bind(merge)
    .bind(merged.uuid())
    .execute(&mut *connection)
    .await?;
    Ok(())
}

/// Sets a pseudonym aside whose patient is about to be erased, one of `gone`, when a question
/// is open that names a patient who stays: it can be theirs (#1466).
pub(super) async fn keep(connection: &mut PgConnection, gone: &[Uuid]) -> Result<(), StoreError> {
    let doubtful: Vec<Uuid> = sqlx::query_scalar(
        "SELECT q.value FROM pix.pseudonym_question q JOIN pix.pseudonym s ON s.value = q.value
         WHERE q.state = 'open' AND NOT q.aside AND s.person_id = ANY($1)
           AND EXISTS (SELECT 1 FROM unnest(ARRAY[q.first_person, q.second_person]) AS p (id)
                       WHERE p.id IS NOT NULL AND p.id <> ALL($1))
         ORDER BY q.value",
    )
    .bind(gone)
    .fetch_all(&mut *connection)
    .await?;
    for value in &doubtful {
        belonging::withdraw(connection, *value).await?;
    }
    sqlx::query("UPDATE pix.pseudonym_question SET aside = true WHERE value = ANY($1)")
        .bind(&doubtful)
        .execute(&mut *connection)
        .await?;
    Ok(())
}

/// Returns the persons without a record that hold a pseudonym only one of `gone` can have had:
/// no other patient of its question is left, so an erasure takes it too (GDPR Art. 17(1)).
pub(super) async fn left_by(
    connection: &mut PgConnection,
    gone: &[Uuid],
) -> Result<Vec<PersonId>, StoreError> {
    let holders: Vec<Uuid> = sqlx::query_scalar(
        "SELECT DISTINCT p.id
         FROM pix.pseudonym_question q
         JOIN pix.pseudonym s ON s.value = q.value AND s.returned
         JOIN pix.person p ON p.id = s.person_id AND p.merged_into IS NULL
         WHERE q.aside
           AND (q.first_person = ANY($1) OR q.second_person = ANY($1))
           AND coalesce(q.first_person = ANY($1), true)
           AND coalesce(q.second_person = ANY($1), true)
         ORDER BY p.id",
    )
    .bind(gone)
    .fetch_all(&mut *connection)
    .await?;
    Ok(holders.into_iter().map(PersonId::from_uuid).collect())
}

/// Reads the open question `question`, each patient followed to who they are now.
async fn asked(connection: &mut PgConnection, question: Uuid) -> Result<Asked, DecideError> {
    let state: Option<String> =
        sqlx::query_scalar("SELECT state FROM pix.pseudonym_question WHERE id = $1")
            .bind(question)
            .fetch_optional(&mut *connection)
            .await?;
    match state.as_deref() {
        None => return Err(DecideError::NotFound),
        Some("open") => {}
        Some(_) => return Err(DecideError::Stale),
    }
    let asked: Option<Asked> = sqlx::query_as(
        "WITH RECURSIVE up (named, id, merged_into) AS (
             SELECT p.id, p.id, p.merged_into
             FROM pix.pseudonym_question q
             JOIN pix.person p ON p.id IN (q.first_person, q.second_person)
             WHERE q.id = $1
             UNION
             SELECT u.named, p.id, p.merged_into
             FROM up u JOIN pix.person p ON p.id = u.merged_into
         )
         SELECT q.value, s.domain_id AS domain, d.namespace, s.person_id AS holder, q.aside,
                (SELECT u.id FROM up u
                 WHERE u.named = q.first_person AND u.merged_into IS NULL) AS first,
                (SELECT u.id FROM up u
                 WHERE u.named = q.second_person AND u.merged_into IS NULL) AS second
         FROM pix.pseudonym_question q
         JOIN pix.pseudonym s ON s.value = q.value
         JOIN pix.pseudonym_domain d ON d.id = s.domain_id
         WHERE q.id = $1 AND q.state = 'open'",
    )
    .bind(question)
    .fetch_optional(&mut *connection)
    .await?;
    asked.ok_or(DecideError::Stale)
}

/// Returns a record of `person` that was in the person `value` was made for at that time,
/// which a later separation reads whose it is by.
async fn made_with(
    connection: &mut PgConnection,
    value: Uuid,
    person: PersonId,
) -> Result<Option<RecordId>, StoreError> {
    let record: Option<Uuid> = sqlx::query_scalar(
        "WITH RECURSIVE now (id) AS (
             SELECT l.record_id FROM pix.pseudonym s
             JOIN pix.link l ON l.person_id = coalesce(s.minted_for, s.person_id)
                            AND l.valid @> s.minted_at
             WHERE s.value = $1
             UNION
             SELECT r.replaced_by FROM now n JOIN pix.source_record r ON r.id = n.id
             WHERE r.replaced_by IS NOT NULL
         )
         SELECT n.id FROM now n
         JOIN pix.link l ON l.record_id = n.id AND upper_inf(l.valid) AND l.person_id = $2
         ORDER BY n.id LIMIT 1",
    )
    .bind(value)
    .bind(person.uuid())
    .fetch_optional(&mut *connection)
    .await?;
    Ok(record.map(RecordId::from_uuid))
}
