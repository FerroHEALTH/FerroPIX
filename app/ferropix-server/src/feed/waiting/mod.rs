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

use std::collections::{BTreeMap, BTreeSet};

use fhir_types::codec::Json as _;
use fhir_types::r4::patient::Patient;
use jiff::tz::Offset;
use serde::{Deserialize, Serialize};
use serde_json::value::{RawValue, to_raw_value};
use sqlx::PgConnection;
use uuid::Uuid;

use crate::feed::attempt::{Revising, condition};
use crate::feed::change::Stated;
use crate::feed::unclear::Unclear;
use crate::feed::whose;
use crate::feed::write::{self, Locked};
use crate::feed::{Context, FeedError, Feeder, store};
use crate::matching::features::{self, Another};
use crate::matching::subject::Subject;
use crate::store::StoreError;
use crate::store::demographics::{self, DemographicsError};
use crate::store::record::{self, Channel, RecordId};
use crate::store::seal::{IdentifierValue, SealError, Sealer};

pub mod answer;
pub mod reports;
pub mod watch;

/// A message that waits, opened.
pub struct Waiting {
    /// Its row.
    pub id: Uuid,
    /// When it was received.
    pub received_at: jiff::Timestamp,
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
    Uuid,
    i64,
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
    let kept: Kept = serde_json::from_str(text.expose()).map_err(|_json| malformed())?;
    let value = IdentifierValue::new(kept.value).ok_or_else(malformed)?;
    Ok((
        kept.system,
        value,
        demographics::patient(kept.patient.get())?,
    ))
}

/// Returns the messages that wait for the answer to each of `questions`, in the order they
/// came in, by their question.
///
/// # Errors
/// Returns [`StoreError`] when a statement fails or a message does not open.
pub async fn messages(
    connection: &mut PgConnection,
    keys: &Sealer,
    questions: &[Uuid],
) -> Result<BTreeMap<Uuid, Vec<Waiting>>, StoreError> {
    let rows: Vec<Row> = sqlx::query_as(
        "SELECT question_id, id, (extract(epoch FROM received_at) * 1000000)::bigint, actor, channel, request_id, zone_seconds, stated, message_sealed
         FROM pix.waiting_message WHERE question_id = ANY($1) ORDER BY id",
    )
    .bind(questions)
    .fetch_all(connection)
    .await?;
    let mut waiting: BTreeMap<Uuid, Vec<Waiting>> = BTreeMap::new();
    for (question, id, received, actor, channel, request_id, zone, stated, message) in rows {
        let (system, value, patient) = opened(keys, id, &message)?;
        let zone = zone.map(Offset::from_seconds).transpose();
        let received = jiff::Timestamp::from_microsecond(received);
        waiting.entry(question).or_default().push(Waiting {
            id,
            received_at: received.map_err(|_range| malformed())?,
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
        });
    }
    Ok(waiting)
}

impl Waiting {
    /// Returns the channel it came in on.
    #[must_use]
    pub const fn channel(&self) -> Channel {
        self.context.channel
    }
}

/// Returns who the messages `waiting` say the patient is: of the name, the birth date, the
/// sex, the addresses and the contact points what the last message that states each says.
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
        if !patient.address.is_empty() {
            said.address.clone_from(&patient.address);
        }
        if !patient.telecom.is_empty() {
            said.telecom.clone_from(&patient.telecom);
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
    let mut waiting = messages(connection, keys, &ids).await?;
    let with = |id| (id, waiting.remove(&id).unwrap_or_default());
    Ok(ids.into_iter().map(with).collect())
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
        let waiting = messages(&mut transaction, keys, &[question]).await?;
        let waiting = waiting.into_values().next().unwrap_or_default();
        sqlx::query("UPDATE pix.holder_question SET death = $2 WHERE id = $1")
            .bind(question)
            .bind(reports::death(&waiting).is_some())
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
