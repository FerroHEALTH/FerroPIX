// SPDX-FileCopyrightText: Cadasto B.V.
// SPDX-License-Identifier: BUSL-1.1

//! Whether a message that says too little to agree with anybody repeats what is held of the
//! present holder of its identifier: a patient of whom no given name or no full birth date is
//! known (#1417, #1433).
//!
//! Such a message is taken as known and stores nothing ([`crate::feed::known`]), so one that is
//! about somebody else does no harm and proves nothing for the next one. Two children of one
//! birth who have no name yet say the same. No specification governs this: our own design.

use std::collections::BTreeSet;

use fhir_types::r4::patient::{Patient, PatientDeceased};
use jiff::Timestamp;
use sqlx::PgConnection;

use super::Target;
use super::former::{Former, undated, versions};
use crate::feed::change::{self, Stated};
use crate::feed::unclear::Unclear;
use crate::feed::waiting::reports::reported;
use crate::feed::write::{Head, Locked};
use crate::feed::{FeedError, Feeder, ended, store, waiting};
use crate::matching::conflict;
use crate::matching::subject::Subject;
use crate::store::demographics;
use crate::store::record::RecordId;

/// What a repeat says of the death of the patient.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(in crate::feed) enum Death {
    /// What is held, or nothing.
    AsHeld,
    /// Something else than what is held, which is not stored.
    Other,
}

impl Feeder {
    /// Returns the record `present` of a message that repeats what is held of them, who is `sure`
    /// to have the number still, so it is taken as known.
    ///
    /// Any other message that `asks` whose it is waits for a steward when it fits the patient held
    /// (#1515), and so does a repeat with a death that is not held, or one that says that the
    /// patient lives whose death waits.
    ///
    /// # Errors
    /// [`FeedError::HolderUnclear`] with `why` for every other one.
    pub(super) async fn known_or(
        &self,
        transaction: &mut PgConnection,
        (present, sure): (Locked, bool),
        (demographics, head): (&str, Option<Head>),
        message: (&Patient, &Subject, Option<Stated>),
        (former, why, asks): (&[Former], Unclear, bool),
    ) -> Result<Target, FeedError> {
        let before = demographics::patient(demographics)?;
        let dies = asks && reported(message.0).is_some() && reported(&before).is_none();
        let sure = sure
            && !dies
            && (!present.question.stands()
                || waiting::untouched(transaction, present.id, (message.0, message.2)).await?);
        let known = if sure {
            let answered = asks && answered(&mut *transaction, present.id, former).await?;
            let holder = (demographics, head.as_ref());
            // Boxed, so the other messages do not carry its size.
            Box::pin(self.repeats(transaction, holder, message, (former, answered))).await?
        } else {
            None
        };
        if known.is_none() {
            let present = Subject::from_patient(&before, BTreeSet::new());
            let fits = asks && conflict::may_be_one(&present, message.1);
            return Err(FeedError::HolderUnclear(if fits {
                Unclear::Past
            } else {
                why
            }));
        }
        Ok(Target {
            locked: Some(present),
            head,
            known,
            ..Target::default()
        })
    }

    /// Returns the record a message is a version of under the number of the removed record
    /// `present`, which has the `demographics`: that one when the message `agrees` with it or
    /// repeats it, and else a new one that gets the number.
    pub(super) async fn after_removal(
        &self,
        transaction: &mut PgConnection,
        (present, head, demographics): (Locked, Option<Head>, &str),
        (message, agrees): ((&Patient, &Subject, Option<Stated>), bool),
        former: &[Former],
    ) -> Result<Target, FeedError> {
        let known = if agrees || may_have_a_twin(message.1) {
            None
        } else {
            // The version then written holds what the message states alone, so what it leaves out is
            // a difference: a death left out would bring the patient back alive.
            let whole = (message.0, message.1, None);
            let holder = (demographics, head.as_ref());
            // Boxed, so the other messages do not carry its size.
            Box::pin(self.repeats(transaction, holder, whole, (former, false))).await?
        };
        if agrees || known.is_some() {
            return Ok(Target {
                locked: Some(present),
                head,
                known,
                ..Target::default()
            });
        }
        ended::pass_on(transaction, &self.store, present.id, None).await?;
        Ok(Target::next(present.id))
    }

    /// Returns what the message `patient` says of the death when it says too little to agree with
    /// anybody and is a repeat in all else, and `None` when it is none. It is read as `fed` and
    /// states the parts `stated` or the whole record, the present holder has the `demographics`
    /// of `head`, and no version stored of a `former` holder can be of the same patient, or a
    /// steward `answered` whose the number is. After that it need not say too little.
    pub(super) async fn repeats(
        &self,
        connection: &mut PgConnection,
        (demographics, head): (&str, Option<&Head>),
        (patient, fed, stated): (&Patient, &Subject, Option<Stated>),
        (former, answered): (&[Former], bool),
    ) -> Result<Option<Death>, FeedError> {
        let named = fed.names.iter().any(|name| !name.given.is_empty());
        let family = fed.names.iter().any(|name| name.family.is_some());
        // Without a family name, or with that alone, it says nothing of who it is about.
        let little = family && (named || fed.birth.is_some()) && (undated(fed) || !named);
        if !little && !answered {
            return Ok(None);
        }
        let before = demographics::patient(demographics)?;
        let mut next = if let Some(stated) = stated {
            let earlier = head.and_then(|head| head.stated.as_ref());
            *change::complete(before.clone(), earlier, patient, stated).patient
        } else {
            let whole = demographics::stored(patient, self.own.as_ref())?;
            demographics::patient(whole.expose())?
        };
        let death = if died(&next) == died(&before) {
            Death::AsHeld
        } else {
            Death::Other
        };
        next.deceased.clone_from(&before.deceased);
        if next != before {
            return Ok(None);
        }
        if !former.is_empty() && !answered {
            let records = former.iter().map(|one| one.id).collect();
            let theirs = versions(connection, records).await?;
            if theirs.iter().any(|(_, one)| conflict::may_be_one(one, fed)) {
                return Ok(None);
            }
        }
        Ok(Some(death))
    }
}

/// Whether a steward answered whose the number of `record` is, which the `former` holders had: an
/// unchanged message of its patient is not asked about again.
async fn answered(
    connection: &mut PgConnection,
    record: RecordId,
    former: &[Former],
) -> Result<bool, FeedError> {
    let former: Vec<_> = former.iter().map(|one| one.id).collect();
    sqlx::query_scalar(
        "SELECT EXISTS (SELECT 1 FROM pix.holder_question
                        WHERE whose AND (record_id = $1 AND state = 'one'
                                         OR record_id = ANY($2) AND state = 'another'))",
    )
    .bind(record.uuid())
    .bind(former)
    .fetch_one(connection)
    .await
    .map_err(store)
}

/// Whether the patient `fed` can be one of two children of one birth who have no name yet: under
/// five, or without a birth date.
fn may_have_a_twin(fed: &Subject) -> bool {
    fed.birth
        .is_none_or(|birth| birth.young_at(Timestamp::now()))
}

/// Returns the death `patient` states, `None` also when it says that there is none.
fn died(patient: &Patient) -> Option<&PatientDeceased> {
    let lives = |death: &&PatientDeceased| matches!(death, PatientDeceased::Boolean(flag) if flag.value != Some(true));
    patient.deceased.as_ref().filter(|death| !lives(death))
}
