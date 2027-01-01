// SPDX-FileCopyrightText: Cadasto B.V.
// SPDX-License-Identifier: BUSL-1.1

//! A message about another person under a number of a `local` domain, which waits for a
//! steward to say whether both are one patient (`docs/architecture.md` §4.3, #1428).
//!
//! The message is kept whole, sealed, beside a question about its record, and nothing of it
//! is in the index. One patient: what waits is applied in its order, in the transaction of the
//! answer. Another patient: it is deleted, and digests of what tells the person apart stay, by
//! which they are known when they are sent again. While a question stands, a message that says
//! neither the given name nor the birth date of the patient held waits with it, since it may
//! be about either. No specification governs this: our own design.

use std::collections::BTreeMap;

use fhir_types::codec::Json as _;
use fhir_types::r4::identifier::Identifier;
use fhir_types::r4::patient::Patient;
use jiff::tz::Offset;
use serde::{Deserialize, Serialize};
use serde_json::value::{RawValue, to_raw_value};
use sqlx::PgConnection;
use uuid::Uuid;

use self::person::{Told, digests, firsts, fits, leaves_out, share_a_name, subject};
use crate::feed::attempt::{Revising, Said, condition};
use crate::feed::belonging::Minted;
use crate::feed::change::Stated;
use crate::feed::unclear::Unclear;
use crate::feed::write::{self, Locked};
use crate::feed::{Context, FeedError, Feeder, store};
use crate::matching::features::{self, leading};
use crate::store::StoreError;
use crate::store::demographics::{self, DemographicsError};
use crate::store::record::{Channel, Domains, RecordId};
use crate::store::seal::{IdentifierValue, SealError, Sealer};

pub mod answer;
pub(super) mod death;
pub mod neither;
pub(super) mod person;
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

/// Returns who the messages `waiting` of a question that asks whose the number is say they are.
///
/// It is as [`said`] has it, but a later message without a given name or the day of birth takes neither away,
/// since it can be of the other patient (#1515).
#[must_use]
pub fn together(waiting: &[Waiting]) -> Patient {
    let mut patient = said(waiting);
    person::complete(&mut patient, waiting);
    patient
}

/// Refuses a message with the patient `message` when it has to wait with a question that
/// stands on `locked`, or when a steward said that its person is another patient.
///
/// What a steward said comes first: neither the birth date of the patient held nor a second
/// name or an initial shared with them brings the other person in, and a message with another
/// birth date and no given name is not taken for the patient held. One with the first given name
/// of a person who waits and the birth date of the patient held is a correction of the second or
/// a twin of theirs, so it waits when it leaves out the number the first one stated.
///
/// # Errors
/// Returns [`FeedError::HolderUnclear`] for such a message, and [`FeedError::Store`] when a
/// statement fails.
pub(super) async fn ask(
    connection: &mut PgConnection,
    feeder: &Feeder,
    locked: &Locked,
    message: &Patient,
) -> Result<(), FeedError> {
    let keys = feeder.store.sealer();
    let domains = feeder.store.domains().read(&mut *connection).await?;
    let held = answer::whole(&mut *connection, keys, locked.id).await?;
    let others = digests((keys, &domains, Told::Apart), locked.id, (message, &held));
    let (whole, stated) = (held, message);
    let (held, message) = (subject(&whole), subject(stated));
    let (asks, answered, said): (bool, bool, bool) = sqlx::query_as(
        "SELECT coalesce(bool_or(state = 'open'), false),
                coalesce(bool_or(state = 'another' AND kept_death IS NULL), false),
                coalesce(bool_or(given && $2), false)
         FROM pix.holder_question WHERE record_id = $1",
    )
    .bind(locked.id.uuid())
    .bind(others)
    .fetch_one(&mut *connection)
    .await
    .map_err(store)?;
    let nameless = firsts(&message).is_empty();
    let apart = features::born_apart(&held, &message);
    let dated = held.birth.is_some() && message.birth.is_some() && !apart;
    if said {
        return Err(FeedError::HolderUnclear(Unclear::Said));
    }
    if share_a_name(&held, &message) {
        return Ok(());
    }
    if dated {
        let waiting = if asks && !nameless {
            open(&mut *connection, keys, locked.id).await?
        } else {
            Vec::new()
        };
        let unsaid = waiting.iter().any(|one| {
            let person = person::of(&one.waiting);
            share_a_name(&subject(&person), &message)
                && leaves_out((keys, &domains), (&person, &whole), stated)
        });
        return if unsaid {
            Err(FeedError::HolderUnclear(Unclear::Person))
        } else {
            Ok(())
        };
    }
    if asks {
        return Err(FeedError::HolderUnclear(Unclear::Person));
    }
    if answered && nameless && apart {
        return Err(FeedError::HolderUnclear(Unclear::Said));
    }
    Ok(())
}

/// Returns why a message with the patient `message` is not applied that agrees with nobody under
/// the number of `locked`, whose last day was taken back (#1437): a steward is asked whether they
/// are one patient, unless one said that they are not. It says so again only of a message that
/// states all that told that person apart, since a family name alone can be a marriage.
///
/// # Errors
/// Returns [`FeedError::Store`] when the statement fails.
pub(super) async fn lifted(
    connection: &mut PgConnection,
    keys: &Sealer,
    locked: &Locked,
    message: &Patient,
) -> Result<Unclear, FeedError> {
    let stated = person::lifted(keys, locked.id, (message, &Patient::default()));
    let said: bool = sqlx::query_scalar(
        "SELECT EXISTS (SELECT 1 FROM pix.holder_question
                        WHERE record_id = $1 AND state = 'another'
                          AND cardinality(given) > 0 AND given <@ $2)",
    )
    .bind(locked.id.uuid())
    .bind(stated)
    .fetch_one(connection)
    .await
    .map_err(store)?;
    Ok(if said {
        Unclear::SaidLifted
    } else {
        Unclear::Lifted
    })
}

/// Whether an open question asks whose the number of `record` is: what waits with it can be the
/// next patient's, so a removal would take their messages away unread (#1515).
pub(super) async fn asks_whose(
    connection: &mut PgConnection,
    record: RecordId,
) -> Result<bool, FeedError> {
    sqlx::query_scalar(
        "SELECT EXISTS (SELECT 1 FROM pix.holder_question
                        WHERE record_id = $1 AND state = 'open' AND whose)",
    )
    .bind(record.uuid())
    .fetch_one(connection)
    .await
    .map_err(store)
}

/// Whether `later` states each part that `before` states too, with the first day of a number: under
/// a number that two patients can have, a message that leaves one out can be of the other one.
fn covers(later: &Patient, before: &Patient) -> bool {
    let parts = |patient: &Patient| {
        let read = subject(patient);
        let dated = |one: &Identifier| one.period.is_some();
        [
            !firsts(&read).is_empty(),
            read.birth.is_some_and(|birth| birth.day.is_some()),
            patient.birth_date.is_some(),
            patient.gender.is_some(),
            !patient.address.is_empty(),
            !patient.telecom.is_empty(),
            patient.identifier.iter().any(dated),
        ]
    };
    let both = parts(later).into_iter().zip(parts(before));
    both.into_iter().all(|(now, then)| now || !then)
}

/// Returns those of `waiting` whose place the message `patient` takes, `asks` when its question is
/// whose the number is.
fn replaced<'w>(
    read: (&Sealer, &Domains),
    (revising, patient, asks): (&Revising<'_>, &Patient, bool),
    waiting: &'w [Waiting],
) -> Vec<&'w Waiting> {
    let dies = reports::reported(patient).is_some();
    let beside = dies || reports::death(waiting).is_some();
    let alive = death::lives(patient, revising.stated);
    waiting
        .iter()
        .filter(|before| dies || reports::reported(&before.patient).is_none())
        // Beside a death, only another word that the patient lives takes the place of one.
        .filter(|before| alive || !(beside && death::lives(&before.patient, before.stated)))
        .filter(|before| !asks || covers(patient, &before.patient))
        .filter(|before| match (revising.stated, before.stated) {
            (None, _) => true,
            (Some(now), Some(before)) => now.replaces(&before),
            (Some(_), None) => false,
        })
        // The one message that states the number of the person is not lost to a later one.
        .filter(|before| !leaves_out(read, (&before.patient, &Patient::default()), patient))
        .collect()
}

/// Ends each question on the locked `record`, whose number passed on to the patient `next`, that
/// asks about them: they have a record of their own now. One that reports a death `next` does not
/// state stays for a steward, and so does one that asks whose the number is: nothing it says tells
/// the two apart, so nobody knows that `next` is the one it asks about.
pub(super) async fn passed(
    connection: &mut PgConnection,
    feeder: &Feeder,
    record: RecordId,
    next: &Patient,
) -> Result<(), FeedError> {
    let keys = feeder.store.sealer();
    let domains = feeder.store.domains().read(&mut *connection).await?;
    let told = Told::of(&mut *connection, record).await?;
    for Open { id, whose, waiting } in open(&mut *connection, keys, record).await? {
        if whose {
            continue;
        }
        let dies = reports::death(&waiting).is_some() && reports::reported(next).is_none();
        if dies || reports::contradict(&waiting) {
            continue;
        }
        if fits((keys, &domains, told), (&person::of(&waiting), next))? {
            sqlx::query("DELETE FROM pix.holder_question WHERE id = $1")
                .bind(id)
                .execute(&mut *connection)
                .await
                .map_err(store)?;
        }
    }
    Ok(stand(connection, record).await?)
}

/// Writes on `record` whether a question stands on it, and whether an answer keeps a death. An
/// answer that the patient did die is of the patient held, and keeps nobody apart.
async fn stand(connection: &mut PgConnection, record: RecordId) -> Result<(), StoreError> {
    sqlx::query(
        "UPDATE pix.source_record r SET (standing, death_kept) = (
             SELECT coalesce(bool_or(q.state = 'open'
                                     OR q.state = 'another' AND q.kept_death IS NULL), false),
                    coalesce(bool_or(q.kept_death IS NOT NULL), false)
             FROM pix.holder_question q WHERE q.record_id = r.id)
         WHERE r.id = $1",
    )
    .bind(record.uuid())
    .execute(connection)
    .await?;
    Ok(())
}

/// An open question with the messages that wait for it.
struct Open {
    /// Its row.
    id: Uuid,
    /// Whether it asks whose the number is ([`Unclear::Past`]).
    whose: bool,
    /// What waits.
    waiting: Vec<Waiting>,
}

/// Returns the open questions on `record` with the messages that wait for each, the one asked
/// last first.
async fn open(
    connection: &mut PgConnection,
    keys: &Sealer,
    record: RecordId,
) -> Result<Vec<Open>, StoreError> {
    let rows: Vec<(Uuid, bool)> = sqlx::query_as(
        "SELECT id, whose FROM pix.holder_question WHERE record_id = $1 AND state = 'open'
         ORDER BY last_at DESC, id DESC FOR UPDATE",
    )
    .bind(record.uuid())
    .fetch_all(&mut *connection)
    .await?;
    let ids: Vec<Uuid> = rows.iter().map(|(id, _whose)| *id).collect();
    let mut waiting = messages(connection, keys, &ids).await?;
    let with = |(id, whose)| Open {
        id,
        whose,
        waiting: waiting.remove(&id).unwrap_or_default(),
    };
    Ok(rows.into_iter().map(with).collect())
}

/// Returns the open question on the `record` that a message with `patient` waits for, which `asks`
/// whose the number is or does not, `None` when it asks one of its own.
async fn joins(
    (connection, keys, domains): (&mut PgConnection, &Sealer, &Domains),
    (record, asks): (RecordId, bool),
    patient: &Patient,
) -> Result<Option<(Uuid, Vec<Waiting>)>, StoreError> {
    let told = if asks {
        Told::Past
    } else {
        Told::of(&mut *connection, record).await?
    };
    for Open { id, whose, waiting } in open(connection, keys, record).await? {
        let mut person = person::of(&waiting);
        if whose {
            person::complete(&mut person, &waiting);
        }
        if whose == asks && fits((keys, domains, told), (&person, patient))? {
            return Ok(Some((id, waiting)));
        }
    }
    Ok(None)
}

impl Feeder {
    /// Keeps the message of `revising` with `patient`, which was refused for `why`, with the
    /// question it asks, in a transaction of its own.
    ///
    /// It takes the place of each message before it that states nothing more and is no newer, and
    /// of one that reports a death only when it reports one too.
    ///
    /// # Errors
    /// Returns [`FeedError::Contention`] when the record is no longer one to ask about, and
    /// [`FeedError::Store`] when a statement fails; nothing is kept then.
    pub(super) async fn keep(
        &self,
        revising: &Revising<'_>,
        (patient, why): (&Patient, Unclear),
        context: &Context,
    ) -> Result<(), FeedError> {
        let keys = self.store.sealer();
        let mut transaction = self.store.pool().begin().await.map_err(store)?;
        let domains = self.store.domains().read(&mut transaction).await?;
        let (domain, value) = condition(&domains.list, revising.system, revising.value)?;
        let hmac = keys.hmac(domain.id.uuid(), &value);
        let locked = write::lock(&mut transaction, domain.id, &hmac).await?;
        let Some(locked) = locked.filter(|locked| locked.active && !locked.removed) else {
            return Err(FeedError::Contention);
        };
        let asks = why == Unclear::Past;
        let on = (locked.id, asks);
        let joined = joins((&mut transaction, keys, &domains), on, patient).await?;
        let question = if let Some((id, waiting)) = joined {
            let replaced = replaced((keys, &domains), (revising, patient, asks), &waiting);
            // Its Source can send each of them again after the answer.
            let denied = death::words(keys, locked.id, replaced.iter().copied())?;
            let replaced: Vec<Uuid> = replaced.iter().map(|before| before.id).collect();
            sqlx::query("DELETE FROM pix.waiting_message WHERE id = ANY($1)")
                .bind(replaced)
                .execute(&mut *transaction)
                .await
                .map_err(store)?;
            sqlx::query(
                "UPDATE pix.holder_question
                 SET last_at = now(), times = times + 1,
                     denied = ARRAY(SELECT DISTINCT unnest(denied || $2::bytea[]))
                 WHERE id = $1",
            )
            .bind(id)
            .bind(denied)
            .execute(&mut *transaction)
            .await
            .map_err(store)?;
            id
        } else {
            sqlx::query_scalar(
                "INSERT INTO pix.holder_question (record_id, whose) VALUES ($1, $2) RETURNING id",
            )
            .bind(locked.id.uuid())
            .bind(asks)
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
    /// person it asks about, as after a correction sent in two messages. It does when this
    /// message gave it another first name and that is the first name of the person: a second
    /// name or an initial of theirs that the patient held has too says nothing.
    /// It holds them as well once nothing the messages state tells the two apart, as after a
    /// national number and a birth date put right one by one. A death that waits needs that: the
    /// first name alone does not bring it in.
    ///
    /// What waits is applied when each message says what it states and the record knows the
    /// same of its own; one that states the whole patient is older than the one just taken. A
    /// death among those is not lost with the question, which stays until it is sent again or a
    /// steward answers. It returns the pseudonyms made then.
    pub(super) async fn settle(
        &self,
        transaction: &mut PgConnection,
        record: RecordId,
    ) -> Result<Vec<Minted>, FeedError> {
        let mut minted = Vec::new();
        let keys = self.store.sealer();
        let domains = self.store.domains().read(&mut *transaction).await?;
        let now = answer::whole(&mut *transaction, keys, record).await?;
        let told = Told::of(&mut *transaction, record).await?;
        for Open { id, whose, waiting } in open(&mut *transaction, keys, record).await? {
            // Nothing tells the two patients of such a number apart, and a death beside a word that
            // the patient lives can be of two: neither is for their Source to settle.
            if whose || reports::contradict(&waiting) {
                continue;
            }
            let (head, former, parted, kept): (String, Option<String>, bool, bool) =
                sqlx::query_as(
                    "SELECT v.demographics::text,
                        (SELECT f.demographics::text FROM pix.source_record_version f
                         WHERE f.record_id = r.id AND f.version = r.head_version - 1),
                        v.stated IS NOT NULL, r.death_kept
                 FROM pix.source_record r
                 JOIN pix.source_record_version v
                   ON v.record_id = r.id AND v.version = r.head_version
                 WHERE r.id = $1",
                )
                .bind(record.uuid())
                .fetch_one(&mut *transaction)
                .await
                .map_err(store)?;
            let head = subject(&demographics::patient(&head)?);
            let former = former.as_deref().map(demographics::patient).transpose()?;
            let former = subject(&former.unwrap_or_default());
            let person = subject(&said(&waiting));
            let given = &firsts(&head) - &firsts(&former);
            let theirs = |name: &&str| {
                leading(name).chars().nth(1).is_some() && firsts(&person).contains(name)
            };
            let both = (&person::of(&waiting), &now);
            let one = (told == Told::Apart || !person.names.is_empty())
                && digests((keys, &domains, told), record, both).is_empty()
                && !features::born_apart(&person, &subject(&now));
            let dies = reports::death(&waiting).is_some() && reports::reported(&now).is_none();
            // Two patients of one number can share the first name, so there it says nothing.
            let named = told == Told::Apart && given.iter().any(theirs);
            if !one && (dies || !named) {
                continue;
            }
            // That a patient lives whose death an answer kept is not for their Source to settle.
            let denied = |one: &Waiting| death::lives(&one.patient, one.stated);
            if kept && waiting.iter().any(denied) && reports::reported(&now).is_some() {
                continue;
            }
            if parted && waiting.iter().all(|one| one.stated.is_some()) {
                minted.extend(
                    self.take(&mut *transaction, &waiting, Said::Of(record))
                        .await?,
                );
            } else if dies {
                continue;
            }
            sqlx::query("DELETE FROM pix.holder_question WHERE id = $1")
                .bind(id)
                .execute(&mut *transaction)
                .await
                .map_err(store)?;
        }
        stand(transaction, record).await?;
        Ok(minted)
    }

    /// Applies `waiting` in its order, each as its Source sent it. It asks nothing when it is
    /// `said` whose they are: after the first message of the next patient the others are of the
    /// record that one began. A death stays until one says that the patient lives, and so do a given
    /// name and a day of birth when it is said whose the number is ([`together`]). It returns the
    /// pseudonyms made then.
    async fn take(
        &self,
        transaction: &mut PgConnection,
        waiting: &[Waiting],
        mut said: Said,
    ) -> Result<Vec<Minted>, FeedError> {
        let mut minted = Vec::new();
        let mut told = reports::SoFar::default();
        let whose = matches!(said, Said::Has(_) | Said::After(..));
        for (place, one) in waiting.iter().enumerate() {
            let mut patient = one.patient.clone();
            if let Some(deceased) = told.hear(one) {
                patient.deceased = Some(deceased);
            }
            if whose {
                person::complete(&mut patient, waiting.split_at(place).0);
            }
            let revising = Revising {
                system: &one.system,
                value: one.value.expose(),
                master: None,
                stated: one.stated,
                said,
            };
            let applied = Box::pin(self.revise_in(
                &mut *transaction,
                &revising,
                &patient,
                &one.context,
                None,
            ))
            .await?;
            minted.extend(applied.minted);
            if matches!(said, Said::After(..)) {
                said = Said::Has(applied.record);
            }
        }
        Ok(minted)
    }
}
