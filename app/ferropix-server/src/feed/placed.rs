// SPDX-FileCopyrightText: Cadasto B.V.
// SPDX-License-Identifier: BUSL-1.1

//! Whose a pseudonym is, as a steward says it afterwards (#1466).
//!
//! A pseudonym nobody could tell the patient of when two persons were taken apart
//! ([`crate::feed::belonging`]) is named at nobody, and a question stays open. The answer
//! gives it to one of its patients beside the one they have, by the merge that gives a pseudonym
//! back ([`crate::feed::returned`]), or leaves it at nobody. An answer that left it at the
//! first patient made no merge an undo could take back, so it is answered again instead
//! (#1470). The subscribers are told each answer once, in the one message about all its
//! patients. No specification governs it: our own design.

use sqlx::{PgConnection, Postgres, Transaction};
use uuid::Uuid;

use crate::feed::announce;
use crate::feed::apart::within;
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

/// Whether the question of the row `$row` can be answered again: a steward said that the
/// pseudonym is the first patient's, who had it, nothing was said of it since, and it is
/// theirs still. An answer that made a merge is undone instead.
macro_rules! again {
    ($row:literal) => {
        concat!(
            "(",
            $row,
            ".state = 'first' AND NOT ",
            $row,
            ".aside AND ",
            $row,
            ".by_steward AND ",
            $row,
            ".merge_id IS NULL AND ",
            $row,
            ".first_person IS NOT NULL
              AND NOT EXISTS (SELECT 1 FROM pix.pseudonym_question l
                              WHERE l.value = ",
            $row,
            ".value AND l.stated_at > ",
            $row,
            ".stated_at)
              AND EXISTS (SELECT 1 FROM pix.pseudonym h JOIN pix.person w ON w.id = h.person_id
                          WHERE h.value = ",
            $row,
            ".value AND ",
            $row,
            ".first_person IN (w.id, w.merged_into)))"
        )
    };
}

pub(crate) use again;

/// The kind of the steward action that answers a question and gives nobody a pseudonym.
pub const PLACE: &str = "pseudonym-place";

/// Whose the pseudonym of a question is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Place {
    /// The first patient's.
    First,
    /// The one of the others who is this person.
    Other(PersonId),
    /// Of more than one, or nobody can tell, for good.
    Neither,
}

impl Place {
    /// How the store spells it.
    const fn state(self) -> &'static str {
        match self {
            Self::First => "first",
            Self::Other(_) => "other",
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

/// A question as an answer reads it.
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
    /// Whether a steward said before that it is the first patient's.
    answered: bool,
    /// The first patient, as they are now.
    first: Option<Uuid>,
    /// Each other patient, as they are now.
    others: Vec<Uuid>,
}

/// Answers the question `question` with `place` for `reason`, as `context`'s actor.
///
/// It is an open one or one that can be answered again. The transaction is returned open, so
/// the caller writes the audit record before it commits.
///
/// # Errors
///
/// Returns [`DecideError::NotFound`] when no question has the id, [`DecideError::Stale`] when
/// it was answered with a merge or as this one says, a patient moved meanwhile or the answer names one who was erased, and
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
        .chain(seen.others.iter().copied())
        .collect();
    let held: Vec<PersonId> = ids.into_iter().map(PersonId::from_uuid).collect();
    merging::hold(&mut transaction, &held, Vec::new()).await?;
    if asked(&mut transaction, question).await? != seen {
        return Err(DecideError::Stale);
    }
    let persons: Vec<PersonId> = seen
        .first
        .into_iter()
        .chain(seen.others.iter().copied())
        .map(PersonId::from_uuid)
        .collect();
    let to = match place {
        Place::First => Some(PersonId::from_uuid(seen.first.ok_or(DecideError::Stale)?)),
        Place::Other(person) if seen.others.contains(&person.uuid()) => Some(person),
        Place::Other(_) => return Err(DecideError::Stale),
        Place::Neither => None,
    };

    let stays = !seen.aside && place == Place::First;
    if stays && seen.answered {
        return Err(DecideError::Stale);
    }
    let mut minted = Vec::new();
    let mut holder = PersonId::from_uuid(seen.holder);
    if !seen.aside && !stays {
        holder = belonging::withdraw(&mut transaction, seen.value).await?;
        if let Some(first) = seen.first.map(PersonId::from_uuid) {
            minted.extend(belonging::own(&mut transaction, first, seen.domain).await?);
        }
    }
    let (action, merge) = if let Some(person) = to.filter(|_| !stays) {
        let merged = give(&mut transaction, &seen, (holder, person), (reason, context));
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
         SET state = $2, aside = $3, answered_at = now(), merge_id = $4, by_steward = true
         WHERE id = $1",
    )
    .bind(question)
    .bind(place.state())
    .bind(!stays)
    .bind(merge)
    .execute(&mut *transaction)
    .await?;
    announce::pseudonyms(&mut transaction, store, &persons, seen.domain)
        .await
        .map_err(DecideError::Feed)?;
    let placed = Placed {
        action,
        persons,
        minted,
        merge,
    };
    Ok((transaction, placed))
}

/// Merges `holder`, which stands for the pseudonym of `asked`, into `person`.
async fn give(
    connection: &mut PgConnection,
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
    merge_recorded(connection, holder, person, MergeKind::Steward, recording).await
}

/// Closes the open question about `value`, which `merge` gave to `person` another way, and
/// returns its patients as they are now.
///
/// One that was answered with neither stays so, since somebody looked, and is told again: the
/// patient who got the pseudonym has it.
pub(super) async fn given(
    connection: &mut PgConnection,
    value: Uuid,
    (person, merge): (PersonId, Uuid),
) -> Result<Vec<PersonId>, StoreError> {
    let closed: Option<Uuid> = sqlx::query_scalar(concat!(
        within!(),
        " UPDATE pix.pseudonym_question SET by_steward = true, stated_in = NULL,
             answered_at = CASE WHEN state = 'open' THEN now() ELSE answered_at END,
             merge_id = CASE WHEN state = 'open' THEN $3 ELSE merge_id END, state =
             CASE WHEN state = 'neither' THEN 'neither'
                  WHEN first_person IN (SELECT id FROM within) THEN 'first'
                  WHEN EXISTS (SELECT 1 FROM pix.pseudonym_question_other o
                               WHERE o.question = pseudonym_question.id
                                 AND o.person IN (SELECT id FROM within)) THEN 'other'
                  ELSE 'neither' END
         WHERE state IN ('open', 'neither') AND id = (
             SELECT q.id FROM pix.pseudonym_question q WHERE q.value = $2
             ORDER BY q.stated_at DESC LIMIT 1)
         RETURNING id",
    ))
    .bind([person.uuid()])
    .bind(value)
    .bind(merge)
    .fetch_optional(&mut *connection)
    .await?;
    match closed {
        Some(question) => named(connection, question).await,
        None => Ok(Vec::new()),
    }
}

/// Returns who the patients of `question` are now, each once.
async fn named(connection: &mut PgConnection, question: Uuid) -> Result<Vec<PersonId>, StoreError> {
    let persons: Vec<Uuid> = sqlx::query_scalar(
        "WITH RECURSIVE up (id, merged_into) AS (
             SELECT p.id, p.merged_into FROM pix.person p WHERE p.id IN (
                 SELECT q.first_person FROM pix.pseudonym_question q WHERE q.id = $1
                 UNION ALL
                 SELECT o.person FROM pix.pseudonym_question_other o WHERE o.question = $1)
             UNION
             SELECT p.id, p.merged_into FROM pix.person p JOIN up u ON p.id = u.merged_into
         )
         SELECT id FROM up WHERE merged_into IS NULL ORDER BY id",
    )
    .bind(question)
    .fetch_all(&mut *connection)
    .await?;
    Ok(persons.into_iter().map(PersonId::from_uuid).collect())
}

/// Opens the question again that `merge` answered, once its undo left the pseudonym on
/// `merged`, which has no record: it is named at nobody only while somebody is asked (#1466). One answered
/// with neither before the merge stays so. It returns the patients of the question as they are
/// now, with the domain of the pseudonym.
pub(super) async fn reopened(
    connection: &mut PgConnection,
    merge: Uuid,
    merged: PersonId,
) -> Result<Option<(Vec<PersonId>, Uuid)>, StoreError> {
    let opened: Option<(Uuid, Uuid)> = sqlx::query_as(concat!(
        "UPDATE pix.pseudonym_question q
         SET state = CASE WHEN q.merge_id = $1 THEN 'open' ELSE q.state END,
             answered_at = CASE WHEN q.merge_id = $1 THEN NULL ELSE q.answered_at END,
             by_steward = q.merge_id IS DISTINCT FROM $1,
             aside = true, merge_id = NULL, stated_in = NULL
         FROM pix.pseudonym s
         WHERE (q.merge_id = $1 OR q.state = 'neither') AND s.value = q.value
           AND s.person_id = $2
           AND q.id = (SELECT l.id FROM pix.pseudonym_question l WHERE l.value = q.value
                       ORDER BY l.stated_at DESC LIMIT 1)
           AND ",
        withdrawn!("s"),
        " RETURNING q.id, s.domain_id",
    ))
    .bind(merge)
    .bind(merged.uuid())
    .fetch_optional(&mut *connection)
    .await?;
    let Some((question, domain)) = opened else {
        return Ok(None);
    };
    Ok(Some((named(connection, question).await?, domain)))
}

/// Sets a pseudonym aside whose patient is about to be erased, one of `gone`, when a question
/// is open that names a patient who stays: it can be theirs (#1466).
pub(super) async fn keep(connection: &mut PgConnection, gone: &[Uuid]) -> Result<(), StoreError> {
    let doubtful: Vec<Uuid> = sqlx::query_scalar(
        "SELECT q.value FROM pix.pseudonym_question q JOIN pix.pseudonym s ON s.value = q.value
         WHERE q.state = 'open' AND NOT q.aside AND s.person_id = ANY($1)
           AND (q.first_person <> ALL($1)
                OR EXISTS (SELECT 1 FROM pix.pseudonym_question_other o
                           WHERE o.question = q.id AND o.person <> ALL($1)))
         ORDER BY q.value",
    )
    .bind(gone)
    .fetch_all(&mut *connection)
    .await?;
    for value in &doubtful {
        belonging::withdraw(connection, *value).await?;
    }
    sqlx::query(
        "UPDATE pix.pseudonym_question SET aside = true
         WHERE value = ANY($1) AND state = 'open'",
    )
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
           AND q.id = (SELECT l.id FROM pix.pseudonym_question l WHERE l.value = q.value
                       ORDER BY l.stated_at DESC LIMIT 1)
           AND (q.first_person = ANY($1)
                OR EXISTS (SELECT 1 FROM pix.pseudonym_question_other o
                           WHERE o.question = q.id AND o.person = ANY($1)))
           AND coalesce(q.first_person = ANY($1), true)
           AND NOT EXISTS (SELECT 1 FROM pix.pseudonym_question_other o
                           WHERE o.question = q.id AND o.person <> ALL($1))
         ORDER BY p.id",
    )
    .bind(gone)
    .fetch_all(&mut *connection)
    .await?;
    Ok(holders.into_iter().map(PersonId::from_uuid).collect())
}

/// Reads the question `question`, open or to be answered again, each patient followed to who
/// they are now.
async fn asked(connection: &mut PgConnection, question: Uuid) -> Result<Asked, DecideError> {
    let known: bool =
        sqlx::query_scalar("SELECT EXISTS (SELECT 1 FROM pix.pseudonym_question WHERE id = $1)")
            .bind(question)
            .fetch_one(&mut *connection)
            .await?;
    if !known {
        return Err(DecideError::NotFound);
    }
    let asked: Option<Asked> = sqlx::query_as(concat!(
        "WITH RECURSIVE up (first, id, merged_into) AS (
             SELECT s.first, p.id, p.merged_into
             FROM (SELECT true, q.first_person FROM pix.pseudonym_question q WHERE q.id = $1
                   UNION ALL
                   SELECT false, o.person FROM pix.pseudonym_question_other o
                   WHERE o.question = $1) AS s (first, person)
             JOIN pix.person p ON p.id = s.person
             UNION
             SELECT u.first, p.id, p.merged_into
             FROM up u JOIN pix.person p ON p.id = u.merged_into
         ), patient (id, first) AS (
             SELECT id, bool_or(first) FROM up WHERE merged_into IS NULL GROUP BY id
         )
         SELECT q.value, s.domain_id AS domain, d.namespace, s.person_id AS holder, q.aside,
                q.state <> 'open' AS answered,
                (SELECT p.id FROM patient p WHERE p.first) AS first,
                ARRAY(SELECT p.id FROM patient p WHERE NOT p.first ORDER BY p.id) AS others
         FROM pix.pseudonym_question q
         JOIN pix.pseudonym s ON s.value = q.value
         JOIN pix.pseudonym_domain d ON d.id = s.domain_id
         WHERE q.id = $1 AND (q.state = 'open' OR ",
        again!("q"),
        ")",
    ))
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
