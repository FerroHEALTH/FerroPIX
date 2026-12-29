// SPDX-FileCopyrightText: Cadasto B.V.
// SPDX-License-Identifier: BUSL-1.1

//! Which values of a patient the server reads, for the parts whose value is a code
//! or a number: the one owner of the rule for ITI-8, ITI-104 and ITI-93.
//!
//! A value that is not read changes nothing, whoever sends it, and its sender is
//! told: ITI-8 applies the rest of the message and names the field
//! ([`crate::v2::stated`]), ITI-104 and ITI-93 refuse the patient
//! ([`FeedError::Gender`]) or name the element. A sex or a multiple birth that is not
//! read is stored as one that is not ([`crate::matching::unread`]). An element left out means what the transaction says, and
//! `""` deletes. FHIR R4 calls a code outside a required value set not conformant;
//! what follows from it is our own design.
//!
//! [`FeedError::Gender`]: crate::feed::FeedError::Gender

use fhir_types::r4::patient::{Patient, PatientDeceased, PatientMultipleBirth};
use ihe_iti::pmir::demographics::AdministrativeGender;

use crate::feed::change::Part;

/// Whether `code` is one of the `administrative-gender` codes.
#[must_use]
pub fn is_gender(code: &str) -> bool {
    AdministrativeGender::ALL
        .iter()
        .any(|gender| gender.code() == code)
}

impl Part {
    /// Whether `patient` holds a value of the part that the server reads, for the
    /// parts whose value is a code or a number; every other part is kept as sent.
    // NOTE: FHIR R4 binds `Patient.gender` to `administrative-gender` as required, and gives
    // `multipleBirthInteger` as "the actual birth order", which counts from one.
    #[must_use]
    pub fn read_in(self, patient: &Patient) -> bool {
        match self {
            Self::Gender => patient
                .gender
                .as_ref()
                .and_then(|code| code.value.as_deref())
                .is_some_and(is_gender),
            Self::DeathTime => {
                matches!(&patient.deceased, Some(PatientDeceased::DateTime(time)) if time.value.is_some())
            }
            Self::Death => {
                matches!(&patient.deceased, Some(PatientDeceased::Boolean(flag)) if flag.value.is_some())
            }
            Self::BirthOrder => {
                matches!(&patient.multiple_birth, Some(PatientMultipleBirth::Integer(order)) if order.value.is_some_and(|order| order > 0))
            }
            Self::MultipleBirth => {
                matches!(&patient.multiple_birth, Some(PatientMultipleBirth::Boolean(flag)) if flag.value.is_some())
            }
            _ => true,
        }
    }
}

#[cfg(test)]
mod tests {
    use fhir_types::r4::patient::{Patient, PatientMultipleBirth};

    use crate::feed::change::Part;

    #[test]
    fn a_code_or_an_order_that_fhir_does_not_give_is_not_read() {
        let gender = |code: &str| Patient {
            gender: Some(code.into()),
            ..Patient::default()
        };
        for code in ["male", "female", "other", "unknown"] {
            assert!(Part::Gender.read_in(&gender(code)), "{code}");
        }
        for code in ["V", "F", "Female"] {
            assert!(!Part::Gender.read_in(&gender(code)), "{code}");
        }
        let nobody = Patient::default();
        for part in [
            Part::Gender,
            Part::DeathTime,
            Part::Death,
            Part::BirthOrder,
            Part::MultipleBirth,
        ] {
            assert!(!part.read_in(&nobody), "{part:?}");
        }
        for (order, read) in [(1, true), (0, false), (-1, false)] {
            let born = Patient {
                multiple_birth: Some(PatientMultipleBirth::Integer(order.into())),
                ..Patient::default()
            };
            assert_eq!(read, Part::BirthOrder.read_in(&born), "{order}");
            assert!(!Part::MultipleBirth.read_in(&born), "{order}");
        }
    }
}
