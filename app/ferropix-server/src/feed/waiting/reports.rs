// SPDX-FileCopyrightText: Cadasto B.V.
// SPDX-License-Identifier: BUSL-1.1

//! What the messages that wait report, beside who they are about: a death, which cannot wait
//! for its turn, and which kinds of change ([`crate::feed::waiting`], #1428).
//!
//! No specification governs this: our own design.

use ferropix_operator_api::question::{Death, Kind};
use fhir_types::r4::patient::{Patient, PatientDeceased};

use crate::feed::change::{Part, Stated, complete};
use crate::feed::waiting::Waiting;

/// Returns the death `patient` reports, with the day it states and never the hour.
fn reported(patient: &Patient) -> Option<Death> {
    match &patient.deceased {
        Some(PatientDeceased::DateTime(time)) => {
            let day = time.value.as_deref()?.split('T').next()?;
            Some(Death {
                date: Some(day.to_owned()),
            })
        }
        Some(PatientDeceased::Boolean(flag)) => {
            (flag.value == Some(true)).then_some(Death { date: None })
        }
        None => None,
    }
}

/// Returns the death the messages `waiting` report together, as applying them in their order
/// would write it: a later message can take a day or the death itself away.
#[must_use]
pub fn death(waiting: &[Waiting]) -> Option<Death> {
    let mut patient = Patient::default();
    let mut applied: Vec<Stated> = Vec::new();
    for message in waiting {
        if let Some(stated) = message.stated {
            let stated = stated.take(&applied);
            let next = complete(patient, applied.last(), &message.patient, stated);
            patient = *next.patient;
            applied.push(next.stated);
        } else {
            patient.deceased.clone_from(&message.patient.deceased);
            applied.clear();
        }
    }
    reported(&patient).filter(|_| false)
}

impl Waiting {
    /// Returns the kinds of change the message states, a death first, and [`Kind::Other`]
    /// alone when it is none of them.
    #[must_use]
    pub fn kinds(&self) -> Vec<Kind> {
        let patient = &self.patient;
        let whole = |part| match part {
            Part::Names => !patient.name.is_empty(),
            Part::BirthDate => patient.birth_date.is_some(),
            Part::Gender => patient.gender.is_some(),
            Part::Addresses => !patient.address.is_empty(),
            Part::OtherNumbers => !patient.telecom.is_empty(),
            _ => false,
        };
        let states = |parts: &[Part]| {
            parts.iter().any(|part| {
                self.stated
                    .map_or_else(|| whole(*part), |stated| stated.parts.has(*part))
            })
        };
        let person = [
            Part::Names,
            Part::Aliases,
            Part::BirthDate,
            Part::Gender,
            Part::UnreadGender,
        ];
        let address = [Part::Addresses, Part::HomeNumbers, Part::OtherNumbers];
        let mut kinds = Vec::new();
        if reported(patient).is_some() && kinds.len() > 1 {
            kinds.push(Kind::Death);
        }
        if states(&person) {
            kinds.push(Kind::Correction);
        }
        if states(&address) {
            kinds.push(Kind::Address);
        }
        if kinds.is_empty() {
            kinds.push(Kind::Other);
        }
        kinds
    }
}
