// SPDX-FileCopyrightText: Cadasto B.V.
// SPDX-License-Identifier: BUSL-1.1

//! What a steward answers to a question on a record ([`super`], #1428): one patient, another
//! patient, or the undo of either.
//!
//! Each is one transaction, and is refused when what the steward was shown changed. No
//! specification governs this: our own design.

use ferropix_operator_api::question::Stores;
use fhir_types::r4::identifier::Identifier;
use fhir_types::r4::patient::Patient;
use fhir_types::r4::period::Period;
use fhir_types::r4::primitives::{DateTime, String as Text, Uri};
use sqlx::{Connection as _, PgConnection, Postgres, Transaction};
use uuid::Uuid;

use super::person::{self, Told, digests, firsts, subject};
use super::{Open, Waiting, malformed, messages, open, opened, sealed, stand};
use crate::feed::attempt::{Said, current};
use crate::feed::belonging::Minted;
use crate::feed::steward::DecideError;
use crate::feed::waiting::{death, reports};
use crate::feed::write::{self, Subjects};
use crate::feed::{Context, FeedError, Feeder, store};
use crate::matching::features;
use crate::store::record::{self, PersonId, RecordId};
use crate::store::seal::Sealer;
use crate::store::{Store, StoreError, demographics};

/// The kind of the steward action that both are one patient.
pub const ONE: &str = "one-patient";
/// The kind of the answer that both are different patients.
pub const ANOTHER: &str = "another-patient";
/// The kind of the undo of [`ONE`].
pub const ONE_UNDONE: &str = "one-patient-undo";
/// The kind of the undo of [`ANOTHER`].
pub const ANOTHER_UNDONE: &str = "another-patient-undo";

/// A steward's answer to a question, on what they were shown.
#[derive(Debug, Clone)]
pub struct Answer {
    /// The question.
    pub question: Uuid,
    /// The version of the record they were shown.
    pub version: i32,
    /// The last message that waited.
    pub message: Uuid,
    /// Why.
    pub reason: String,
}

/// Returns the last message that waits for `question`.
pub(super) async fn last(
    connection: &mut PgConnection,
    question: Uuid,
) -> Result<Option<Uuid>, StoreError> {
    let sql = "SELECT id FROM pix.waiting_message WHERE question_id = $1 ORDER BY id DESC LIMIT 1";
    let last = sqlx::query_scalar(sql).bind(question);
    Ok(last.fetch_optional(connection).await?)
}

/// The undo of an answer, by a steward who was shown what the record holds now.
#[derive(Debug, Clone)]
pub struct Undo {
    /// The question.
    pub question: Uuid,
    /// The version of the record they were shown.
    pub version: i32,
    /// Why.
    pub reason: String,
}

/// What an answer changed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Answered {
    /// The steward action that records it.
    pub action: Uuid,
    /// The person the record is in.
    pub person: Option<PersonId>,
    /// Whether it changed what the record holds: what waited can be older than what its
    /// Source sent since.
    pub written: bool,
    /// The pseudonyms made for a patient who had none left.
    pub minted: Vec<Minted>,
}

/// The record a question is about, locked with its question in the order a feed takes them.
pub(super) struct Asked {
    pub(super) record: RecordId,
    pub(super) version: i32,
    person: Option<PersonId>,
    before: Option<Vec<u8>>,
}

/// Locks the record of `question` and the question, which has to be in `state`. A merge of the
/// number closed the link of the record, whose person is the one of the latest link then.
pub(super) async fn asked(
    connection: &mut PgConnection,
    question: Uuid,
    state: &str,
) -> Result<Asked, DecideError> {
    type Held = (Uuid, i32, bool, Option<Uuid>);
    let held: Option<Held> = sqlx::query_as(
        "SELECT r.id, r.head_version, r.active AND r.removed_at IS NULL,
                (SELECT l.person_id FROM pix.link l WHERE l.record_id = r.id
                 ORDER BY upper_inf(l.valid) DESC, lower(l.valid) DESC LIMIT 1)
         FROM pix.source_record r
         WHERE r.id = (SELECT q.record_id FROM pix.holder_question q WHERE q.id = $1)
         FOR UPDATE OF r",
    )
    .bind(question)
    .fetch_optional(&mut *connection)
    .await?;
    let (record, version, _present, person) = held.ok_or(DecideError::NotFound)?;
    let before: Option<Option<Vec<u8>>> = sqlx::query_scalar(
        "SELECT before_sealed FROM pix.holder_question WHERE id = $1 AND state = $2 FOR UPDATE",
    )
    .bind(question)
    .bind(state)
    .fetch_optional(connection)
    .await?;
    Ok(Asked {
        record: RecordId::from_uuid(record),
        version,
        person: person.map(PersonId::from_uuid),
        before: before.ok_or(DecideError::Stale)?,
    })
}

/// Records the answer of kind `kind` to a question on `asked`.
pub(super) async fn recorded(
    connection: &mut PgConnection,
    (kind, asked): (&str, &Asked),
    reason: &str,
    context: &Context,
) -> Result<Answered, DecideError> {
    let subjects = Subjects {
        person: asked.person,
        record: Some(asked.record),
        ..Subjects::default()
    };
    let action = write::recorded(connection, kind, context, subjects, Some(reason)).await?;
    Ok(Answered {
        action,
        person: asked.person,
        written: true,
        minted: Vec::new(),
    })
}

/// Returns the patient the record of `question` held before both were said to be one, as [`one`]
/// kept them `sealed`.
///
/// # Errors
/// Returns [`StoreError`] when it does not open.
pub fn before(keys: &Sealer, question: Uuid, sealed: &[u8]) -> Result<Patient, StoreError> {
    let (_system, _value, patient) = opened(keys, question, sealed)?;
    Ok(patient)
}

/// Returns the patient the head of `record` holds as a message that states all of them, with
/// each identifier their Source stated and its period.
pub(in crate::feed) async fn whole(
    connection: &mut PgConnection,
    keys: &Sealer,
    record: RecordId,
) -> Result<Patient, FeedError> {
    let domains = record::domains(&mut *connection).await?;
    let (_, carried, version) = current(&mut *connection, keys, record, &domains).await?;
    let text: String = sqlx::query_scalar(
        "SELECT demographics::text FROM pix.source_record_version
         WHERE record_id = $1 AND version = $2",
    )
    .bind(record.uuid())
    .bind(version)
    .fetch_one(connection)
    .await
    .map_err(store)?;
    let mut patient = demographics::patient(&text)?;
    let stated = carried.iter().filter(|one| one.given.is_none());
    patient.identifier = stated
        .filter_map(|one| {
            let domain = domains.iter().find(|domain| domain.id == one.domain)?;
            let period = one.validity.as_ref().map(|validity| {
                let (start, end) = validity.period.split_once('/').unwrap_or_default();
                let date = |text: &str| {
                    (!text.is_empty()).then(|| DateTime {
                        value: Some(text.to_owned()),
                        ..DateTime::default()
                    })
                };
                Period {
                    start: date(start),
                    end: date(end),
                    ..Period::default()
                }
            });
            Some(Identifier {
                system: Some(Uri {
                    value: Some(domain.system.clone()),
                    ..Uri::default()
                }),
                value: Some(Text {
                    value: Some(one.value.expose().to_owned()),
                    ..Text::default()
                }),
                period,
                ..Identifier::default()
            })
        })
        .collect();
    Ok(patient)
}

/// Whether the versions `a` and `b` of `record` hold another patient or other identifiers.
///
/// # Errors
/// Returns [`StoreError`] when the statement fails.
pub async fn differ(
    connection: &mut PgConnection,
    record: RecordId,
    (a, b): (i32, i32),
) -> Result<bool, StoreError> {
    let differ = sqlx::query_scalar(
        "WITH numbers AS (
             SELECT version, array_agg((domain_id, identifier_hmac)::text
                                       ORDER BY domain_id, identifier_hmac) AS held
             FROM pix.carried_identifier WHERE record_id = $1 AND version IN ($2, $3)
             GROUP BY version)
         SELECT a.demographics <> b.demographics OR x.held IS DISTINCT FROM y.held
         FROM pix.source_record_version a
         JOIN pix.source_record_version b ON b.record_id = a.record_id AND b.version = $3
         LEFT JOIN numbers x ON x.version = a.version
         LEFT JOIN numbers y ON y.version = b.version
         WHERE a.record_id = $1 AND a.version = $2",
    )
    .bind(record.uuid())
    .bind(a)
    .bind(b)
    .fetch_one(connection)
    .await?;
    Ok(differ)
}

/// Returns whether the person of `record` has another record with a number that `record` had in
/// the version `from` and lost in the version `to`: it joined by that number, so it is of the
/// patient `record` no longer states.
///
/// No specification governs this: our own design.
async fn joined(
    connection: &mut PgConnection,
    record: RecordId,
    (from, to): (i32, i32),
) -> Result<bool, StoreError> {
    let joined = sqlx::query_scalar(
        "WITH lost (domain_id, hmac) AS (
             SELECT domain_id, identifier_hmac FROM pix.carried_identifier
             WHERE record_id = $1 AND version = $2
             EXCEPT
             SELECT domain_id, identifier_hmac FROM pix.carried_identifier
             WHERE record_id = $1 AND version = $3
         ), beside (id, version, domain_id, hmac) AS (
             SELECT r.id, r.head_version, r.domain_id, r.identifier_hmac
             FROM pix.link own
             JOIN pix.link l ON l.person_id = own.person_id AND upper_inf(l.valid)
             JOIN pix.source_record r ON r.id = l.record_id
             WHERE own.record_id = $1 AND upper_inf(own.valid) AND l.record_id <> $1
         )
         SELECT EXISTS (
             SELECT 1 FROM beside b JOIN lost n ON n.domain_id = b.domain_id AND n.hmac = b.hmac
         ) OR EXISTS (
             SELECT 1 FROM beside b
             JOIN pix.carried_identifier c ON c.record_id = b.id AND c.version = b.version
             JOIN lost n ON n.domain_id = c.domain_id AND n.hmac = c.identifier_hmac
         )",
    )
    .bind(record.uuid())
    .bind(from)
    .bind(to)
    .fetch_one(connection)
    .await?;
    Ok(joined)
}

/// Returns whether a merge stands that the answer "one patient" to `question` made: its two
/// persons stay one until it is reverted, whichever of their records was taken out since. An
/// answer and its merges are of one transaction, and so of one moment.
///
/// No specification governs this: our own design.
async fn merged(connection: &mut PgConnection, question: Uuid) -> Result<bool, StoreError> {
    let merged = sqlx::query_scalar(
        "SELECT EXISTS (
             SELECT 1 FROM pix.holder_question q
             JOIN pix.link l ON l.record_id = q.record_id
             JOIN pix.merge m ON m.survivor_id = l.person_id AND m.made_at = q.answered_at
             WHERE q.id = $1 AND m.reverted_at IS NULL
         )",
    )
    .bind(question)
    .fetch_one(connection)
    .await?;
    Ok(merged)
}

/// Says that both are one patient: applies what waits, all of it or nothing, and keeps the
/// patient the record held, so that it can be undone. The caller commits.
///
/// # Errors
/// Returns [`DecideError::NotFound`] for a question the store does not hold,
/// [`DecideError::Stale`] when it was answered, its number passed on or either patient changed
/// since they were shown, [`DecideError::StillJoined`] when another patient's record would stay with the
/// person, and [`DecideError::Feed`] when a message is refused or a statement fails.
pub async fn one(
    feeder: &Feeder,
    answer: &Answer,
    context: &Context,
) -> Result<(Transaction<'static, Postgres>, Answered), DecideError> {
    let store: &Store = &feeder.store;
    let keys = store.sealer();
    let mut transaction = store.pool().begin().await?;
    let waiting = messages(&mut transaction, keys, &[answer.question]).await?;
    let mut waiting = waiting.into_values().next().unwrap_or_default();
    let (Some(first), Some(newest)) = (waiting.first(), waiting.last()) else {
        return Err(DecideError::Stale);
    };
    if newest.id != answer.message {
        return Err(DecideError::Stale);
    }
    let (record, whose): (Uuid, bool) =
        sqlx::query_as("SELECT record_id, whose FROM pix.holder_question WHERE id = $1")
            .bind(answer.question)
            .fetch_optional(&mut *transaction)
            .await?
            .ok_or(DecideError::NotFound)?;
    let current: Option<i32> = sqlx::query_scalar(
        "SELECT head_version FROM pix.source_record
         WHERE id = $1 AND active AND removed_at IS NULL AND former = 0",
    )
    .bind(record)
    .fetch_optional(&mut *transaction)
    .await?;
    if current != Some(answer.version) {
        return Err(DecideError::Stale);
    }
    let record = RecordId::from_uuid(record);
    let held = whole(&mut transaction, keys, record).await?;
    let words = death::words(keys, record, &waiting)?;
    let lives = alive(&mut transaction, store, record, &waiting).await?;
    let number = (first.system.as_str(), first.value.expose());
    let before = sealed(keys, answer.question, number, &held)?;
    let kept = (!lives && reports::keep_death(&mut waiting, &held)).then_some(words);
    // The feed takes its locks first, and what was shown is asked again under them.
    let said = of(record, whose);
    let minted = feeder.take(&mut transaction, &waiting, said).await?;
    let asked = asked(&mut transaction, answer.question, "open").await?;
    let last = last(&mut transaction, answer.question).await?;
    let written = i32::try_from(waiting.len()).ok();
    let written = written.and_then(|written| answer.version.checked_add(written));
    if last != Some(answer.message) || written != Some(asked.version) {
        return Err(DecideError::Stale);
    }
    if joined(&mut transaction, record, (answer.version, asked.version)).await? {
        return Err(DecideError::StillJoined);
    }
    sqlx::query("DELETE FROM pix.waiting_message WHERE question_id = $1")
        .bind(answer.question)
        .execute(&mut *transaction)
        .await?;
    sqlx::query(
        "UPDATE pix.holder_question
         SET state = 'one', answered_at = now(), death = false, before_sealed = $2, key_id = $3,
             answered_version = $4, denied = '{}',
             kept_death = CASE WHEN $5::bytea[] IS NOT NULL THEN $5 || denied END
         WHERE id = $1",
    )
    .bind(answer.question)
    .bind(before)
    .bind(keys.key_id().as_bytes().as_slice())
    .bind(asked.version)
    .bind(kept)
    .execute(&mut *transaction)
    .await?;
    if lives {
        death::forget(&mut transaction, record).await?;
    }
    stand(&mut transaction, asked.record).await?;
    let answered = recorded(&mut transaction, (ONE, &asked), &answer.reason, context).await?;
    let written = differ(&mut transaction, record, (answer.version, asked.version)).await?;
    let answered = Answered {
        written,
        minted,
        ..answered
    };
    Ok((transaction, answered))
}

/// Says that the two are different patients: deletes what waits. The caller commits.
///
/// When the question asks whose the number is, it passes to a new record first, on which what waits
/// is applied in its order, and each other question on the one who had it is asked of the new one.
///
/// # Errors
/// As [`one`].
pub async fn another(
    feeder: &Feeder,
    answer: &Answer,
    context: &Context,
) -> Result<(Transaction<'static, Postgres>, Answered), DecideError> {
    let keys = feeder.store.sealer();
    let mut transaction = feeder.store.pool().begin().await?;
    let waiting = messages(&mut transaction, keys, &[answer.question]).await?;
    let waiting = waiting.into_values().next().unwrap_or_default();
    // The feed takes its locks first, and what was shown is asked again under them.
    let passes = passes(&mut transaction, answer.question).await?;
    // The next patient had the number when the first message about them came.
    let since = waiting.first().map(|first| first.received_at);
    let minted = if let Some((from, since)) = passes.zip(since) {
        let said = Said::After(from, since);
        feeder.take(&mut transaction, &waiting, said).await?
    } else {
        Vec::new()
    };
    let asked = asked(&mut transaction, answer.question, "open").await?;
    let last = last(&mut transaction, answer.question).await?;
    if last != Some(answer.message) {
        return Err(DecideError::Stale);
    }
    if asked.version != answer.version || waiting.last().map(|last| last.id) != Some(answer.message)
    {
        return Err(DecideError::Stale);
    }
    let held = whole(&mut transaction, keys, asked.record).await?;
    let waits = (waiting.as_slice(), &held);
    let given = told_apart(&mut transaction, &feeder.store, asked.record, waits).await?;
    let stays = alive(&mut transaction, &feeder.store, asked.record, &waiting).await?;
    let stays = stays
        .then(|| death::words(keys, asked.record, &waiting))
        .transpose()?;
    apart(&mut transaction, answer.question, (given, stays)).await?;
    if passes.is_some() {
        hand_over(&mut transaction, asked.record).await?;
    }
    stand(&mut transaction, asked.record).await?;
    let answered = recorded(&mut transaction, (ANOTHER, &asked), &answer.reason, context).await?;
    Ok((transaction, Answered { minted, ..answered }))
}

/// Says that messages are of the patient `record` holds, as the answer to a question that asks
/// `whose` the number is or not.
const fn of(record: RecordId, whose: bool) -> Said {
    if whose {
        Said::Has(record)
    } else {
        Said::Of(record)
    }
}

/// The record that passes its number on when `question` is answered with another patient, `None`
/// when that is of no patient without a question, or passed on already.
pub(super) async fn passes(
    connection: &mut PgConnection,
    question: Uuid,
) -> Result<Option<RecordId>, StoreError> {
    let record: Option<Uuid> = sqlx::query_scalar(
        "SELECT r.id FROM pix.holder_question q JOIN pix.source_record r ON r.id = q.record_id
         WHERE q.id = $1 AND q.state = 'open' AND q.whose
           AND r.active AND r.removed_at IS NULL AND r.former = 0",
    )
    .bind(question)
    .fetch_optional(connection)
    .await?;
    Ok(record.map(RecordId::from_uuid))
}

/// Asks each open question on the record `from`, whose number passed on, of the patient who has
/// it now.
async fn hand_over(connection: &mut PgConnection, from: RecordId) -> Result<(), StoreError> {
    let next: Option<Uuid> = sqlx::query_scalar(
        "UPDATE pix.holder_question q SET record_id = n.id
         FROM pix.source_record r
         JOIN pix.source_record n ON n.domain_id = r.domain_id
             AND n.identifier_hmac = r.identifier_hmac AND n.former = 0
         WHERE r.id = $1 AND q.record_id = r.id AND q.state = 'open'
         RETURNING n.id",
    )
    .bind(from.uuid())
    .fetch_optional(&mut *connection)
    .await?;
    if let Some(next) = next {
        stand(connection, RecordId::from_uuid(next)).await?;
    }
    Ok(())
}

/// The digests of what tells the person of `waiting` apart from the patient `held` of `record`.
async fn told_apart(
    connection: &mut PgConnection,
    store: &Store,
    record: RecordId,
    (waiting, held): (&[Waiting], &Patient),
) -> Result<Vec<Vec<u8>>, StoreError> {
    let domains = store.domains().read(&mut *connection).await?;
    let told = Told::of(connection, record).await?;
    let read = (store.sealer(), &*domains, told);
    Ok(digests(read, record, (&person::of(waiting), held)))
}

/// Whether all that `waiting` asks on `record` is whether the patient held lives (#1495).
///
/// An answer kept their death, nothing tells the two apart, and a message says that they live.
/// "One patient" then takes the death out, and "another patient" says that it stays.
///
/// # Errors
/// Returns [`StoreError`] when a statement fails or the patient held does not read.
pub async fn alive(
    connection: &mut PgConnection,
    store: &Store,
    record: RecordId,
    waiting: &[Waiting],
) -> Result<bool, StoreError> {
    if !waiting
        .iter()
        .any(|one| death::lives(&one.patient, one.stated))
    {
        return Ok(false);
    }
    let kept: bool = sqlx::query_scalar("SELECT death_kept FROM pix.source_record WHERE id = $1")
        .bind(record.uuid())
        .fetch_one(&mut *connection)
        .await?;
    if !kept {
        return Ok(false);
    }
    let held = whole(&mut *connection, store.sealer(), record).await;
    let held = held.map_err(|error| match error {
        FeedError::Store(error) => error,
        _ => malformed(),
    })?;
    let born_apart = features::born_apart(&subject(&person::of(waiting)), &subject(&held));
    let given = told_apart(connection, store, record, (waiting, &held)).await?;
    Ok(given.is_empty() && !born_apart && reports::reported(&held).is_some())
}

/// Returns what each answer stores of the death `waiting` reports for `record`, whose head holds
/// the patient `held`, `None` when it reports none; `lives` is what [`alive`] says of them.
///
/// # Errors
/// Returns [`StoreError`] when a statement fails.
pub async fn stores(
    connection: &mut PgConnection,
    record: RecordId,
    (held, lives): (&Patient, bool),
    waiting: &[Waiting],
) -> Result<Option<Stores>, StoreError> {
    let applied = write::history(connection, record).await?;
    Ok(reports::stores(waiting, (held, applied), lives))
}

/// Closes `question` with the answer that the person told apart by the digests `given` is another
/// patient, or that the patient died all the same, with the digests `stays` of the messages
/// that deny it.
async fn apart(
    connection: &mut PgConnection,
    question: Uuid,
    (given, stays): (Vec<Vec<u8>>, Option<Vec<Vec<u8>>>),
) -> Result<(), StoreError> {
    sqlx::query("DELETE FROM pix.waiting_message WHERE question_id = $1")
        .bind(question)
        .execute(&mut *connection)
        .await?;
    sqlx::query(
        "UPDATE pix.holder_question
         SET state = 'another', answered_at = now(), death = false, given = $2,
             before_sealed = NULL, key_id = NULL, answered_version = NULL, denied = '{}',
             kept_death = CASE WHEN $3::bytea[] IS NOT NULL THEN $3 || denied END
         WHERE id = $1",
    )
    .bind(question)
    .bind(given)
    .bind(stays)
    .execute(connection)
    .await?;
    Ok(())
}

/// Applies what waits on `record` about the patient `back`, who has it again: a message of
/// theirs was asked about while the record held the other person. A question is one of these
/// when its messages state the first given name of `back`, and it stays when one of them would
/// wait again, as a death with another birth date does. It returns the pseudonyms made then.
///
/// No specification governs this: our own design.
async fn returned(
    feeder: &Feeder,
    transaction: &mut Transaction<'static, Postgres>,
    (record, back): (RecordId, &Patient),
) -> Result<Vec<Minted>, DecideError> {
    let back = subject(back);
    let mut minted = Vec::new();
    let mut waiting = open(&mut *transaction, feeder.store.sealer(), record).await?;
    waiting.sort_by_key(|one| one.waiting.first().map(|first| first.id));
    for Open {
        id: question,
        waiting: messages,
        ..
    } in waiting
    {
        let person = subject(&person::of(&messages));
        if firsts(&person).is_disjoint(&firsts(&back)) {
            continue;
        }
        let mut step = transaction.begin().await?;
        sqlx::query("DELETE FROM pix.holder_question WHERE id = $1")
            .bind(question)
            .execute(&mut *step)
            .await?;
        stand(&mut step, record).await?;
        match feeder.take(&mut step, &messages, Said::Nothing).await {
            Ok(made) => {
                step.commit().await?;
                minted.extend(made);
            }
            Err(error) if error.refuses_change() => step.rollback().await?,
            Err(error) => return Err(error.into()),
        }
    }
    Ok(minted)
}

/// A question that is undone: its record, the version of that, its state, the patient before, the
/// version the answer wrote and whether it asks whose the number is.
type Kept = (Uuid, i32, String, Option<Vec<u8>>, Option<i32>, bool);

/// Undoes the answer to a question.
///
/// After [`one`] the record holds the patient again whom it held before, with what they were sent
/// since, and the other person is another patient from now on. It is refused while a merge of the
/// answer stands, and as stale once its Source changed the record since, whose change it would
/// take away. After [`another`] the question is as if it was never asked, and the next message of
/// that person asks it. After "neither" it is stale: nothing was kept. The caller commits.
///
/// # Errors
/// As [`one`].
pub async fn undo(
    feeder: &Feeder,
    undo: &Undo,
    context: &Context,
) -> Result<(Transaction<'static, Postgres>, Answered), DecideError> {
    let keys = feeder.store.sealer();
    let question = undo.question;
    let mut transaction = feeder.store.pool().begin().await?;
    let kept: Option<Kept> = sqlx::query_as(
        "SELECT q.record_id, r.head_version, q.state, q.before_sealed, q.answered_version,
                q.whose
         FROM pix.holder_question q
         JOIN pix.source_record r ON r.id = q.record_id AND r.active AND r.removed_at IS NULL
         WHERE q.id = $1",
    )
    .bind(question)
    .fetch_optional(&mut *transaction)
    .await?;
    let (record, version, state, before, written, whose) = kept.ok_or(DecideError::NotFound)?;
    if version != undo.version {
        return Err(DecideError::Stale);
    }
    let record = RecordId::from_uuid(record);
    if state == "another" {
        let passed: bool = sqlx::query_scalar(
            "SELECT q.whose AND r.former > 0 FROM pix.holder_question q
             JOIN pix.source_record r ON r.id = q.record_id WHERE q.id = $1",
        )
        .bind(question)
        .fetch_one(&mut *transaction)
        .await?;
        // The number is given back beside the question, which the record it has now needs still.
        if passed {
            return Err(DecideError::Stale);
        }
        let asked = asked(&mut transaction, question, "another").await?;
        sqlx::query("DELETE FROM pix.holder_question WHERE id = $1")
            .bind(question)
            .execute(&mut *transaction)
            .await?;
        stand(&mut transaction, record).await?;
        let kind = (ANOTHER_UNDONE, &asked);
        let answered = recorded(&mut transaction, kind, &undo.reason, context).await?;
        return Ok((transaction, answered));
    }
    let written = written.ok_or(DecideError::Stale)?;
    if differ(&mut transaction, record, (written, version)).await? {
        return Err(DecideError::Stale);
    }
    if merged(&mut transaction, question).await? {
        return Err(DecideError::StillJoined);
    }
    let before = before.ok_or(DecideError::Stale)?;
    let domains = feeder.store.domains().read(&mut transaction).await?;
    let person = whole(&mut transaction, keys, record).await?;
    let (system, value, patient) = opened(keys, question, &before)?;
    let told = Told::of(&mut transaction, record).await?;
    let given = digests((keys, &domains, told), record, (&person, &patient));
    let back = Waiting {
        id: question,
        received_at: jiff::Timestamp::now(),
        patient,
        stated: None,
        system,
        value,
        context: context.clone(),
    };
    let mut minted = feeder
        .take(
            &mut transaction,
            std::slice::from_ref(&back),
            of(record, whose),
        )
        .await?;
    let asked = asked(&mut transaction, question, "one").await?;
    // The patient before is one version more than what was shown.
    if asked.before.as_deref() != Some(before.as_slice())
        || undo.version.checked_add(1) != Some(asked.version)
    {
        return Err(DecideError::Stale);
    }
    if joined(&mut transaction, record, (undo.version, asked.version)).await? {
        return Err(DecideError::StillJoined);
    }
    // The undo of the answer that the patient lives: the death that is back stays.
    let back_dead = given.is_empty() && reports::reported(&back.patient).is_some();
    let stays = back_dead.then(Vec::new);
    apart(&mut transaction, question, (given, stays)).await?;
    stand(&mut transaction, record).await?;
    minted.extend(returned(feeder, &mut transaction, (record, &back.patient)).await?);
    let answered = recorded(
        &mut transaction,
        (ONE_UNDONE, &asked),
        &undo.reason,
        context,
    )
    .await?;
    Ok((transaction, Answered { minted, ..answered }))
}
