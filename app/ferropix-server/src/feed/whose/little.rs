// SPDX-FileCopyrightText: Cadasto B.V.
// SPDX-License-Identifier: BUSL-1.1

//! Whether a message that says too little to agree with anybody repeats what is held of the
//! present holder of its identifier: a patient of whom no given name or no full birth date is
//! known (#1417, #1433).
//!
//! Such a message is taken as known and stores nothing ([`crate::feed::known`]), so one that is
//! about somebody else does no harm and proves nothing for the next one. Two children of one
//! birth who have no name yet say the same. No specification governs this: our own design.

use fhir_types::r4::patient::{Patient, PatientDeceased};
use sqlx::PgConnection;

use super::former::{Former, undated, versions};
use crate::feed::change::{self, Stated};
use crate::feed::write::Head;
use crate::feed::{FeedError, Feeder};
use crate::matching::conflict;
use crate::matching::subject::Subject;
use crate::store::demographics;

/// What a repeat says of the death of the patient.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(in crate::feed) enum Death {
    /// What is held, or nothing.
    AsHeld,
    /// Something else than what is held, which is not stored.
    Other,
}

impl Feeder {
    /// Returns what the message `patient` says of the death when it says too little to agree with
    /// anybody and is a repeat in all else, and `None` when it is none. It is read as `fed` and
    /// states the parts `stated` or the whole record, the present holder has the `demographics`
    /// of `head`, and no version stored of a `former` holder can be of the same patient.
    pub(super) async fn repeats(
        &self,
        connection: &mut PgConnection,
        (demographics, head): (&str, Option<&Head>),
        (patient, fed, stated): (&Patient, &Subject, Option<Stated>),
        former: &[Former],
    ) -> Result<Option<Death>, FeedError> {
        let named = fed.names.iter().any(|name| !name.given.is_empty());
        let family = fed.names.iter().any(|name| name.family.is_some());
        // Without a family name, or with that alone, it says nothing of who it is about.
        let little = family && (named || fed.birth.is_some()) && (undated(fed) || !named);
        if !little {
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
        if !former.is_empty() {
            let records = former.iter().map(|one| one.id).collect();
            let theirs = versions(connection, records).await?;
            if theirs.iter().any(|(_, one)| conflict::may_be_one(one, fed)) {
                return Ok(None);
            }
        }
        Ok(Some(death))
    }
}

/// Returns the death `patient` states, `None` also when it says that there is none.
fn died(patient: &Patient) -> Option<&PatientDeceased> {
    let lives = |death: &&PatientDeceased| matches!(death, PatientDeceased::Boolean(flag) if flag.value != Some(true));
    patient.deceased.as_ref().filter(|death| !lives(death))
}
