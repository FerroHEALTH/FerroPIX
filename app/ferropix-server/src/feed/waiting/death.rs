// SPDX-FileCopyrightText: Cadasto B.V.
// SPDX-License-Identifier: BUSL-1.1

//! The death a steward's answer kept, against the messages its Source sends again (#1495).
//!
//! "One patient" keeps the death the patient held had, also when what waited leaves it out or
//! says that they live. The Source knows nothing of it and sends the same once more. So the
//! question keeps digests of the messages that said "lives", and while it does, a message that
//! says nothing of the death leaves it, and one of those says nothing new. A word that is new
//! comes through; against the death a national number has, it waits for a steward once.
//!
//! No specification governs this: our own design.

use fhir_types::codec::Json as _;
use fhir_types::r4::patient::{Patient, PatientDeceased};
use sqlx::PgConnection;

use crate::config::section::domain::DomainKind;
use crate::feed::attempt::Revising;
use crate::feed::change::{Part, Stated};
use crate::feed::unclear::Unclear;
use crate::feed::waiting::{Waiting, answer, malformed, reports};
use crate::feed::write::Locked;
use crate::feed::{FeedError, Feeder, store};
use crate::store::StoreError;
use crate::store::demographics::DemographicsError;
use crate::store::record::{PersonId, RecordId};
use crate::store::seal::{IdentifierValue, Sealer};

/// What a message says itself of a death that an answer kept.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Word {
    /// Nothing, or nothing new, or no answer keeps one.
    Nothing,
    /// The patient died.
    Died,
    /// The patient lives.
    Lives,
}

/// A message as it is applied on a record, with the death an answer kept there.
pub(in crate::feed) struct Heard<'m> {
    /// What it revises, without the death when it says nothing new of it.
    pub(in crate::feed) revising: Revising<'m>,
    /// The patient it states.
    message: &'m Patient,
    /// The same with the death held, when it says nothing new of it. Boxed, so the other messages
    /// do not carry its size.
    with_death: Option<Box<Patient>>,
    /// The kind of the domain of its number.
    kind: DomainKind,
    /// What it says itself.
    word: Word,
    /// Whether the death is from before a removal, and it says nothing of it (#1518).
    pub(in crate::feed) returned: bool,
}

/// Whether `patient` says itself, in the parts `stated`, that they live.
pub(in crate::feed) fn lives(patient: &Patient, stated: Option<Stated>) -> bool {
    match stated {
        Some(stated) => {
            let says = |part| stated.parts.has(part);
            (says(Part::Death) || says(Part::DeathTime)) && reports::reported(patient).is_none()
        }
        None => matches!(
            &patient.deceased,
            Some(PatientDeceased::Boolean(flag)) if flag.value == Some(false)
        ),
    }
}

/// Gives `patient`, which states the parts `stated`, the death of the patient `held`.
pub(super) fn hold(patient: &mut Patient, stated: &mut Option<Stated>, held: &Patient) {
    if let Some(stated) = stated {
        let parts = stated.parts;
        stated.parts = parts.without(Part::DeathTime).without(Part::Death);
    } else {
        patient.deceased.clone_from(&held.deceased);
    }
}

/// The digest, keyed for `record`, of what `patient` says and of the time of its event, without
/// what a message that is sent again has of its own.
fn word(
    keys: &Sealer,
    record: RecordId,
    patient: &Patient,
    stated: Option<Stated>,
) -> Result<Vec<u8>, StoreError> {
    let mut said = patient.clone();
    said.id = None;
    said.meta = None;
    said.text = None;
    let said = said.to_json().map_err(|_encode| DemographicsError)?;
    let said = serde_json::to_string(&said).map_err(|_json| malformed())?;
    let at = stated.and_then(|stated| stated.at);
    let at = at.map_or_default(|at| at.as_microsecond().to_string());
    let word = IdentifierValue::new(format!("{at} {said}")).ok_or_else(malformed)?;
    Ok(keys.hmac(record.uuid(), &word).to_vec())
}

/// The digests of the messages of `waiting` that say that the patient of `record` lives.
pub(super) fn words<'w>(
    keys: &Sealer,
    record: RecordId,
    waiting: impl IntoIterator<Item = &'w Waiting>,
) -> Result<Vec<Vec<u8>>, StoreError> {
    let denials = waiting
        .into_iter()
        .filter(|one| lives(&one.patient, one.stated))
        .map(|one| word(keys, record, &one.patient, one.stated));
    denials.collect()
}

impl<'m> Heard<'m> {
    /// Returns the message `patient` of `revising` under a number of a domain of `kind`, on a
    /// record where no answer keeps a death.
    pub(in crate::feed) const fn new(
        revising: Revising<'m>,
        patient: &'m Patient,
        kind: DomainKind,
    ) -> Self {
        Self {
            revising,
            message: patient,
            with_death: None,
            kind,
            word: Word::Nothing,
            returned: false,
        }
    }

    /// Applies it with the death of `dead`, which is from before a removal.
    pub(in crate::feed) fn return_dead(&mut self, dead: Box<Patient>) {
        self.with_death = Some(dead);
        self.returned = true;
    }

    /// Returns the patient it states as they are applied.
    pub(in crate::feed) fn patient(&self) -> &Patient {
        self.with_death.as_deref().unwrap_or(self.message)
    }

    /// Returns the message as it is applied on `locked`, where an answer keeps a death.
    ///
    /// # Errors
    /// Returns [`FeedError::Store`] when a statement fails.
    pub(in crate::feed) async fn on(
        mut self,
        connection: &mut PgConnection,
        feeder: &Feeder,
        locked: &Locked,
    ) -> Result<Self, FeedError> {
        if reports::reported(self.message).is_some() {
            self.word = Word::Died;
            return Ok(self);
        }
        let keys = feeder.store.sealer();
        if lives(self.message, self.revising.stated) {
            let known: bool = sqlx::query_scalar(
                "SELECT EXISTS (SELECT 1 FROM pix.holder_question
                                WHERE record_id = $1 AND $2 = ANY(kept_death))",
            )
            .bind(locked.id.uuid())
            .bind(word(keys, locked.id, self.message, self.revising.stated)?)
            .fetch_one(&mut *connection)
            .await
            .map_err(store)?;
            if !known {
                self.word = Word::Lives;
                return Ok(self);
            }
        } else if self.revising.stated.is_some() {
            return Ok(self);
        }
        let held = answer::whole(connection, keys, locked.id).await?;
        let mut patient = Box::new(self.message.clone());
        hold(&mut patient, &mut self.revising.stated, &held);
        self.with_death = Some(patient);
        Ok(self)
    }

    /// Ends what the answers kept on `locked` once its Source said the same death or a new word
    /// itself, and the version just written is of a patient who `died` or not. That they live
    /// waits when it is under a national number, or such a number of theirs has the death too.
    ///
    /// # Errors
    /// Returns [`FeedError::HolderUnclear`] for one that waits, and [`FeedError::Store`] when a
    /// statement fails.
    pub(in crate::feed) async fn settle(
        &self,
        connection: &mut PgConnection,
        locked: &Locked,
        died: bool,
    ) -> Result<(), FeedError> {
        match self.word {
            Word::Died if died => {}
            Word::Lives if !died => {
                let national = self.kind == DomainKind::Authoritative;
                // Boxed, so the other messages do not carry its size.
                if national || Box::pin(registered(&mut *connection, locked.person)).await? {
                    return Err(FeedError::HolderUnclear(Unclear::Lives));
                }
            }
            _ => return Ok(()),
        }
        Ok(Box::pin(forget(connection, locked.id)).await?)
    }
}

/// Whether a record of `person` under a national number says that they died.
async fn registered(
    connection: &mut PgConnection,
    person: Option<PersonId>,
) -> Result<bool, FeedError> {
    sqlx::query_scalar(
        "SELECT EXISTS (
             SELECT 1 FROM pix.link l
             JOIN pix.source_record r ON r.id = l.record_id AND r.active AND r.removed_at IS NULL
             JOIN pix.identifier_domain d ON d.id = r.domain_id AND d.kind = 'authoritative'
             JOIN pix.source_record_version v
               ON v.record_id = r.id AND v.version = r.head_version
             WHERE l.person_id = $1 AND upper_inf(l.valid)
               AND (v.demographics ->> 'deceasedBoolean' = 'true'
                    OR v.demographics ? 'deceasedDateTime'))",
    )
    .bind(person.map(PersonId::uuid))
    .fetch_one(connection)
    .await
    .map_err(store)
}

/// Forgets what the answers on `record` kept of a death. An answer that it stays says nothing
/// any more.
pub(super) async fn forget(
    connection: &mut PgConnection,
    record: RecordId,
) -> Result<(), StoreError> {
    sqlx::query(
        "WITH stays AS (DELETE FROM pix.holder_question
                        WHERE record_id = $1 AND state = 'another' AND kept_death IS NOT NULL),
              kept AS (UPDATE pix.holder_question SET kept_death = NULL
                       WHERE record_id = $1 AND state <> 'another' AND kept_death IS NOT NULL)
         UPDATE pix.source_record SET death_kept = false WHERE id = $1",
    )
    .bind(record.uuid())
    .execute(connection)
    .await?;
    Ok(())
}
