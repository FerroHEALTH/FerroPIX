// SPDX-FileCopyrightText: Cadasto B.V.
// SPDX-License-Identifier: BUSL-1.1

//! A message about another person under a number of a `local` domain, which waits for a
//! steward to say whether both are one patient (`docs/architecture.md` §4.3, #1428).
//!
//! The message is kept whole, sealed, beside a question about its record, and nothing of it
//! is in the index. One patient: what waits is applied in its order, in the transaction of the
//! answer. Another patient: it is deleted, and digests of the given names stay, by which the
//! same person is known when they are sent again. While a question stands, a message that says
//! neither the given name nor the birth date of the patient held waits with it, since it may
//! be about either. No specification governs this: our own design.

use std::collections::BTreeSet;

use fhir_types::codec::Json as _;
use fhir_types::r4::identifier::Identifier;
use fhir_types::r4::patient::Patient;
use fhir_types::r4::period::Period;
use fhir_types::r4::primitives::{DateTime, String as Text, Uri};
use jiff::tz::Offset;
use serde::{Deserialize, Serialize};
use serde_json::value::{RawValue, to_raw_value};
use sqlx::{PgConnection, Postgres, Transaction};
use uuid::Uuid;

use crate::feed::attempt::{Revising, condition, current};
use crate::feed::change::Stated;
use crate::feed::steward::DecideError;
use crate::feed::unclear::Unclear;
use crate::feed::whose;
use crate::feed::write::{self, Locked, Subjects};
use crate::feed::{Context, FeedError, Feeder, store};
use crate::matching::features::{self, Another};
use crate::matching::subject::Subject;
use crate::store::demographics::{self, DemographicsError};
use crate::store::record::{self, Channel, PersonId, RecordId};
use crate::store::seal::{IdentifierValue, SealError, Sealer};
use crate::store::{Store, StoreError};

/// The kinds of the steward actions on a question.
pub const ONE: &str = "one-patient";
/// The kind of the answer that both are different patients.
pub const ANOTHER: &str = "another-patient";
/// The kind of the undo of [`ONE`].
pub const UNDO: &str = "one-patient-undo";

/// A message that waits, opened.
pub struct Waiting {
    /// Its row.
    pub id: Uuid,
    /// The patient it states, with their identifiers.
    pub patient: Patient,
    /// The parts it states, `None` when it states the whole patient.
    stated: Option<Stated>,
    /// The system of the number it was sent under.
    system: String,
    /// The number, as it was sent.
    value: IdentifierValue,
    /// Who sent it, as it was received.
    context: Context,
}

impl std::fmt::Debug for Waiting {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Waiting")
            .field("id", &self.id)
            .finish_non_exhaustive()
    }
}

/// One row of [`messages`].
type Row = (
    Uuid,
    String,
    String,
    Option<String>,
    Option<i32>,
    Option<Vec<u8>>,
    Vec<u8>,
);

/// A sealed value that does not read whole.
const fn malformed() -> StoreError {
    StoreError::Seal(SealError::Malformed)
}

/// A kept message as it is sealed.
#[derive(Serialize, Deserialize)]
struct Kept {
    /// The system of the number it was sent under.
    system: String,
    /// The number.
    value: String,
    /// The FHIR R4 `Patient`.
    patient: Box<RawValue>,
}

/// Seals `patient`, sent under `value` of `system`, for the row `id`.
fn sealed(
    keys: &Sealer,
    id: Uuid,
    (system, value): (&str, &str),
    patient: &Patient,
) -> Result<Vec<u8>, StoreError> {
    let patient = patient.to_json().map_err(|_encode| DemographicsError)?;
    let kept = Kept {
        system: system.to_owned(),
        value: value.to_owned(),
        patient: to_raw_value(&patient).map_err(|_json| malformed())?,
    };
    let text = serde_json::to_string(&kept).map_err(|_json| malformed())?;
    let text = IdentifierValue::new(text).ok_or_else(malformed)?;
    Ok(keys.seal(id, &text)?)
}

/// Opens what [`sealed`] wrote for the row `id`: the system, the value and the patient.
fn opened(
    keys: &Sealer,
    id: Uuid,
    sealed: &[u8],
) -> Result<(String, IdentifierValue, Patient), StoreError> {
    let text = keys.open(id, sealed)?;
    let whole: Value = serde_json::from_str(text.expose()).map_err(|_json| malformed())?;
    let member = |name: &str| whole.get(name).and_then(Value::as_str);
    let system = member("system").ok_or_else(malformed)?.to_owned();
    let value = member("value")
        .and_then(IdentifierValue::new)
        .ok_or_else(malformed)?;
    let patient = whole.get("patient").ok_or_else(malformed)?;
    Ok((system, value, demographics::patient(&patient.to_string())?))
}

/// Returns the messages that wait for the answer to `question`, in the order they came in.
///
/// # Errors
/// Returns [`StoreError`] when a statement fails or a message does not open.
pub async fn messages(
    connection: &mut PgConnection,
    keys: &Sealer,
    question: Uuid,
) -> Result<Vec<Waiting>, StoreError> {
    let rows: Vec<Row> = sqlx::query_as(
        "SELECT id, actor, channel, request_id, zone_seconds, stated, message_sealed
         FROM pix.waiting_message WHERE question_id = $1 ORDER BY id",
    )
    .bind(question)
    .fetch_all(connection)
    .await?;
    rows.into_iter()
        .map(|(id, actor, channel, request_id, zone, stated, message)| {
            let (system, value, patient) = opened(keys, id, &message)?;
            let zone = zone.map(Offset::from_seconds).transpose();
            Ok(Waiting {
                id,
                patient,
                stated: stated
                    .map(|packed| Stated::unpack(&packed).ok_or_else(malformed))
                    .transpose()?,
                system,
                value,
                context: Context {
                    actor,
                    channel: if channel == Channel::V2.as_str() {
                        Channel::V2
                    } else {
                        Channel::Fhir
                    },
                    request_id,
                    zone: zone.map_err(|_range| malformed())?,
                },
            })
        })
        .collect()
}

/// Returns who the messages `waiting` say the patient is: of the name, the birth date and the
/// sex what the last message that states each says.
#[must_use]
pub fn said(waiting: &[Waiting]) -> Patient {
    let mut said = Patient::default();
    for Waiting { patient, .. } in waiting {
        if !patient.name.is_empty() {
            said.name.clone_from(&patient.name);
        }
        if patient.birth_date.is_some() {
            said.birth_date.clone_from(&patient.birth_date);
        }
        if patient.gender.is_some() {
            said.gender.clone_from(&patient.gender);
        }
    }
    said
}

/// Returns `patient` as the matching reads it, without an identifier.
fn subject(patient: &Patient) -> Subject {
    Subject::from_patient(patient, BTreeSet::new())
}

/// The given names of `subject`.
fn given(subject: &Subject) -> impl Iterator<Item = &String> {
    subject.names.iter().flat_map(|name| &name.given)
}

/// Whether a given name of `one` is one of `other` or its beginning, as an initial is.
fn share_a_name(one: &Subject, other: &Subject) -> bool {
    given(one).any(|a| given(other).any(|b| a.starts_with(b.as_str()) || b.starts_with(a.as_str())))
}

/// Whether `message` says that it is about `held`: a given name of theirs, or their birth date.
fn says(held: &Subject, message: &Subject) -> bool {
    let dated = held.birth.is_some() && message.birth.is_some();
    share_a_name(held, message) || (dated && !features::born_apart(held, message))
}

/// Whether `message` can be about `person`, whom a question asks about.
fn fits(person: &Subject, message: &Subject) -> Result<bool, StoreError> {
    let features = features::encode(person)?;
    let changed = features::changed(&features, message, person.birth_month)?;
    Ok(changed.another == Another::No)
}

/// The digests of the given names of `subject`, keyed for `record`.
fn digests(keys: &Sealer, record: RecordId, subject: &Subject) -> Vec<Vec<u8>> {
    given(subject)
        .filter_map(|name| IdentifierValue::new(name.as_str()))
        .map(|name| keys.hmac(record.uuid(), &name).to_vec())
        .collect()
}

/// Refuses a message with the patient `message` when it has to wait with a question that
/// stands on `locked`, or when a steward said that its person is another patient.
///
/// # Errors
/// Returns [`FeedError::HolderUnclear`] for such a message, and [`FeedError::Store`] when a
/// statement fails.
pub(super) async fn ask(
    connection: &mut PgConnection,
    keys: &Sealer,
    locked: &Locked,
    message: &Patient,
) -> Result<(), FeedError> {
    let message = subject(message);
    if says(&whose::held(&mut *connection, locked).await?, &message) {
        return Ok(());
    }
    let (open, another): (bool, bool) = sqlx::query_as(
        "SELECT coalesce(bool_or(state = 'open'), false), coalesce(bool_or(given && $2), false)
         FROM pix.holder_question WHERE record_id = $1",
    )
    .bind(locked.id.uuid())
    .bind(digests(keys, locked.id, &message))
    .fetch_one(connection)
    .await
    .map_err(store)?;
    match (another, open) {
        (true, _) => Err(FeedError::HolderUnclear(Unclear::Said)),
        (false, true) => Err(FeedError::HolderUnclear(Unclear::Person)),
        (false, false) => Ok(()),
    }
}

/// Ends every question on `record`, which its Source removed: a number that is sent again
/// begins anew.
pub(super) async fn end(connection: &mut PgConnection, record: RecordId) -> Result<(), StoreError> {
    sqlx::query("DELETE FROM pix.holder_question WHERE record_id = $1 AND state <> 'one'")
        .bind(record.uuid())
        .execute(&mut *connection)
        .await?;
    stand(connection, record).await
}

/// Writes on `record` whether a question stands on it.
async fn stand(connection: &mut PgConnection, record: RecordId) -> Result<(), StoreError> {
    sqlx::query(
        "UPDATE pix.source_record r SET standing = EXISTS (
             SELECT 1 FROM pix.holder_question q WHERE q.record_id = r.id AND q.state <> 'one')
         WHERE r.id = $1",
    )
    .bind(record.uuid())
    .execute(connection)
    .await?;
    Ok(())
}

/// Returns the open questions on `record` with the messages that wait for each, the one asked
/// last first.
async fn open(
    connection: &mut PgConnection,
    keys: &Sealer,
    record: RecordId,
) -> Result<Vec<(Uuid, Vec<Waiting>)>, StoreError> {
    let ids: Vec<Uuid> = sqlx::query_scalar(
        "SELECT id FROM pix.holder_question WHERE record_id = $1 AND state = 'open'
         ORDER BY last_at DESC, id DESC FOR UPDATE",
    )
    .bind(record.uuid())
    .fetch_all(&mut *connection)
    .await?;
    let mut questions = Vec::with_capacity(ids.len());
    for id in ids {
        questions.push((id, messages(&mut *connection, keys, id).await?));
    }
    Ok(questions)
}

impl Feeder {
    /// Keeps the message of `revising` with `patient`, which was refused, with the question it
    /// asks, in a transaction of its own.
    ///
    /// It takes the place of each message before it that states nothing more and is no newer.
    ///
    /// # Errors
    /// Returns [`FeedError::Contention`] when the record is no longer one to ask about, and
    /// [`FeedError::Store`] when a statement fails; nothing is kept then.
    pub(super) async fn keep(
        &self,
        revising: &Revising<'_>,
        patient: &Patient,
        context: &Context,
    ) -> Result<(), FeedError> {
        let keys = self.store.sealer();
        let mut transaction = self.store.pool().begin().await.map_err(store)?;
        let domains = record::domains(&mut *transaction).await?;
        let (domain, value) = condition(&domains, revising.system, revising.value)?;
        let hmac = keys.hmac(domain.id.uuid(), &value);
        let locked = write::lock(&mut transaction, domain.id, &hmac).await?;
        let Some(locked) = locked.filter(|locked| locked.active && !locked.removed) else {
            return Err(FeedError::Contention);
        };
        let message = subject(patient);
        let mut joined = None;
        for (id, waiting) in open(&mut transaction, keys, locked.id).await? {
            if fits(&subject(&said(&waiting)), &message)? {
                joined = Some((id, waiting));
                break;
            }
        }
        let question = if let Some((id, waiting)) = joined {
            let replaced: Vec<Uuid> = waiting
                .iter()
                .filter(|before| match (revising.stated, before.stated) {
                    (None, _) => true,
                    (Some(now), Some(before)) => now.replaces(&before),
                    (Some(_), None) => false,
                })
                .map(|before| before.id)
                .collect();
            sqlx::query("DELETE FROM pix.waiting_message WHERE id = ANY($1)")
                .bind(replaced)
                .execute(&mut *transaction)
                .await
                .map_err(store)?;
            sqlx::query(
                "UPDATE pix.holder_question SET last_at = now(), times = times + 1 WHERE id = $1",
            )
            .bind(id)
            .execute(&mut *transaction)
            .await
            .map_err(store)?;
            id
        } else {
            sqlx::query_scalar(
                "INSERT INTO pix.holder_question (record_id) VALUES ($1) RETURNING id",
            )
            .bind(locked.id.uuid())
            .fetch_one(&mut *transaction)
            .await
            .map_err(store)?
        };
        let id: Uuid = sqlx::query_scalar("SELECT uuidv7()")
            .fetch_one(&mut *transaction)
            .await
            .map_err(store)?;
        sqlx::query(
            "INSERT INTO pix.waiting_message
                 (id, question_id, actor, channel, request_id, zone_seconds, stated,
                  message_sealed, key_id)
             VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9)",
        )
        .bind(id)
        .bind(question)
        .bind(&context.actor)
        .bind(context.channel.as_str())
        .bind(context.request_id.as_deref())
        .bind(context.zone.map(Offset::seconds))
        .bind(revising.stated.map(|stated| stated.pack()))
        .bind(sealed(
            keys,
            id,
            (revising.system, revising.value),
            patient,
        )?)
        .bind(keys.key_id().as_bytes().as_slice())
        .execute(&mut *transaction)
        .await
        .map_err(store)?;
        stand(&mut transaction, locked.id).await?;
        transaction.commit().await.map_err(store)?;
        tracing::warn!(record = %locked.id.uuid(), "a message about another person waits for a steward");
        Ok(())
    }

    /// Ends each question on `record` that its Source answered itself: the record now holds the
    /// person it asks about, as after a correction sent in two messages.
    ///
    /// What waits is applied when each message says what it states and the record knows the
    /// same of its own; one that states the whole patient is older than the one just taken.
    pub(super) async fn settle(
        &self,
        transaction: &mut PgConnection,
        record: RecordId,
    ) -> Result<(), FeedError> {
        let keys = self.store.sealer();
        for (id, waiting) in open(&mut *transaction, keys, record).await? {
            let (head, parted): (String, bool) = sqlx::query_as(
                "SELECT v.demographics::text, v.stated IS NOT NULL FROM pix.source_record r
                 JOIN pix.source_record_version v
                   ON v.record_id = r.id AND v.version = r.head_version
                 WHERE r.id = $1",
            )
            .bind(record.uuid())
            .fetch_one(&mut *transaction)
            .await
            .map_err(store)?;
            let head = subject(&demographics::patient(&head)?);
            if !share_a_name(&head, &subject(&said(&waiting))) {
                continue;
            }
            if parted && waiting.iter().all(|one| one.stated.is_some()) {
                self.take(&mut *transaction, &waiting).await?;
            }
            sqlx::query("DELETE FROM pix.holder_question WHERE id = $1")
                .bind(id)
                .execute(&mut *transaction)
                .await
                .map_err(store)?;
        }
        stand(transaction, record).await?;
        Ok(())
    }

    /// Applies `waiting` in its order, each as its Source sent it, asking nothing.
    async fn take(
        &self,
        transaction: &mut PgConnection,
        waiting: &[Waiting],
    ) -> Result<(), FeedError> {
        for one in waiting {
            let revising = Revising {
                system: &one.system,
                value: one.value.expose(),
                master: None,
                stated: one.stated,
                said: true,
            };
            Box::pin(self.revise_in(
                &mut *transaction,
                &revising,
                &one.patient,
                &one.context,
                None,
            ))
            .await?;
        }
        Ok(())
    }
}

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

/// What an answer changed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Answered {
    /// The steward action that records it.
    pub action: Uuid,
    /// The person the record is in.
    pub person: Option<PersonId>,
}

/// The record a question is about, locked with its question in the order a feed takes them.
struct Asked {
    record: RecordId,
    version: i32,
    person: Option<PersonId>,
    before: Option<Vec<u8>>,
}

/// Locks the record of `question` and the question, which has to be in `state`.
async fn asked(
    connection: &mut PgConnection,
    question: Uuid,
    state: &str,
) -> Result<Asked, DecideError> {
    type Held = (Uuid, i32, bool, Option<Uuid>);
    let held: Option<Held> = sqlx::query_as(
        "SELECT r.id, r.head_version, r.active AND r.removed_at IS NULL,
                (SELECT l.person_id FROM pix.link l
                 WHERE l.record_id = r.id AND upper_inf(l.valid))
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
async fn recorded(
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
    })
}

/// Returns the patient the head of `record` holds as a message that states all of them, with
/// each identifier their Source stated and its period.
async fn whole(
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

/// Says that both are one patient: applies what waits, all of it or nothing, and keeps the
/// patient the record held, so that it can be undone. The caller commits.
///
/// # Errors
/// Returns [`DecideError::NotFound`] for a question the store does not hold,
/// [`DecideError::Stale`] when it was answered or either patient changed since they were
/// shown, and [`DecideError::Feed`] when a message is refused or a statement fails.
pub async fn one(
    feeder: &Feeder,
    answer: &Answer,
    context: &Context,
) -> Result<(Transaction<'static, Postgres>, Answered), DecideError> {
    let store: &Store = &feeder.store;
    let keys = store.sealer();
    let mut transaction = store.pool().begin().await?;
    let waiting = messages(&mut transaction, keys, answer.question).await?;
    let (Some(first), Some(last)) = (waiting.first(), waiting.last()) else {
        return Err(DecideError::Stale);
    };
    if last.id != answer.message {
        return Err(DecideError::Stale);
    }
    let record: Uuid =
        sqlx::query_scalar("SELECT record_id FROM pix.holder_question WHERE id = $1")
            .bind(answer.question)
            .fetch_optional(&mut *transaction)
            .await?
            .ok_or(DecideError::NotFound)?;
    let current: Option<i32> = sqlx::query_scalar(
        "SELECT head_version FROM pix.source_record
         WHERE id = $1 AND active AND removed_at IS NULL",
    )
    .bind(record)
    .fetch_optional(&mut *transaction)
    .await?;
    if current != Some(answer.version) {
        return Err(DecideError::Stale);
    }
    let before = whole(&mut transaction, keys, RecordId::from_uuid(record)).await?;
    let before = sealed(
        keys,
        answer.question,
        (&first.system, first.value.expose()),
        &before,
    )?;
    // The feed takes its locks first, and what was shown is asked again under them.
    feeder.take(&mut transaction, &waiting).await?;
    let asked = asked(&mut transaction, answer.question, "open").await?;
    let last: Option<Uuid> = sqlx::query_scalar(
        "SELECT id FROM pix.waiting_message WHERE question_id = $1 ORDER BY id DESC LIMIT 1",
    )
    .bind(answer.question)
    .fetch_optional(&mut *transaction)
    .await?;
    let written = i32::try_from(waiting.len()).ok();
    let written = written.and_then(|written| answer.version.checked_add(written));
    if last != Some(answer.message) || written != Some(asked.version) {
        return Err(DecideError::Stale);
    }
    sqlx::query("DELETE FROM pix.waiting_message WHERE question_id = $1")
        .bind(answer.question)
        .execute(&mut *transaction)
        .await?;
    sqlx::query(
        "UPDATE pix.holder_question
         SET state = 'one', answered_at = now(), before_sealed = $2, key_id = $3 WHERE id = $1",
    )
    .bind(answer.question)
    .bind(before)
    .bind(keys.key_id().as_bytes().as_slice())
    .execute(&mut *transaction)
    .await?;
    stand(&mut transaction, asked.record).await?;
    let answered = recorded(&mut transaction, (ONE, &asked), &answer.reason, context).await?;
    Ok((transaction, answered))
}

/// Says that the two are different patients: deletes what waits. The caller commits.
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
    let asked = asked(&mut transaction, answer.question, "open").await?;
    let waiting = messages(&mut transaction, keys, answer.question).await?;
    if asked.version != answer.version || waiting.last().map(|last| last.id) != Some(answer.message)
    {
        return Err(DecideError::Stale);
    }
    let person = subject(&said(&waiting));
    let given = digests(keys, asked.record, &person);
    apart(&mut transaction, answer.question, given).await?;
    let answered = recorded(&mut transaction, (ANOTHER, &asked), &answer.reason, context).await?;
    Ok((transaction, answered))
}

/// Closes `question` with the answer that the person of the names `given` is another patient.
async fn apart(
    connection: &mut PgConnection,
    question: Uuid,
    given: Vec<Vec<u8>>,
) -> Result<(), StoreError> {
    sqlx::query("DELETE FROM pix.waiting_message WHERE question_id = $1")
        .bind(question)
        .execute(&mut *connection)
        .await?;
    sqlx::query(
        "UPDATE pix.holder_question
         SET state = 'another', answered_at = now(), given = $2, before_sealed = NULL,
             key_id = NULL
         WHERE id = $1",
    )
    .bind(question)
    .bind(given)
    .execute(connection)
    .await?;
    Ok(())
}

/// Undoes [`one`]: the record holds the patient again whom it held before, and the other
/// person is another patient from now on. The caller commits.
///
/// # Errors
/// As [`one`].
pub async fn undo(
    feeder: &Feeder,
    question: Uuid,
    reason: &str,
    context: &Context,
) -> Result<(Transaction<'static, Postgres>, Answered), DecideError> {
    let keys = feeder.store.sealer();
    let mut transaction = feeder.store.pool().begin().await?;
    let kept: Option<(Uuid, Option<Vec<u8>>)> = sqlx::query_as(
        "SELECT q.record_id, q.before_sealed FROM pix.holder_question q
         JOIN pix.source_record r ON r.id = q.record_id AND r.active AND r.removed_at IS NULL
         WHERE q.id = $1",
    )
    .bind(question)
    .fetch_optional(&mut *transaction)
    .await?;
    let (record, before) = kept.ok_or(DecideError::NotFound)?;
    let before = before.ok_or(DecideError::Stale)?;
    let record = RecordId::from_uuid(record);
    let person = subject(&whole(&mut transaction, keys, record).await?);
    let (system, value, patient) = opened(keys, question, &before)?;
    let back = Waiting {
        id: question,
        patient,
        stated: None,
        system,
        value,
        context: context.clone(),
    };
    feeder
        .take(&mut transaction, std::slice::from_ref(&back))
        .await?;
    let asked = asked(&mut transaction, question, "one").await?;
    if asked.before.as_deref() != Some(before.as_slice()) {
        return Err(DecideError::Stale);
    }
    apart(&mut transaction, question, digests(keys, record, &person)).await?;
    stand(&mut transaction, record).await?;
    let answered = recorded(&mut transaction, (UNDO, &asked), reason, context).await?;
    Ok((transaction, answered))
}
