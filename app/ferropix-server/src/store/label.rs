// SPDX-FileCopyrightText: Cadasto B.V.
// SPDX-License-Identifier: BUSL-1.1

//! The confidentiality of a patient, the one security label the store keeps of
//! `Patient.meta.security`.
//!
//! HL7 v3 Confidentiality says how strictly a record is to be held, and one code
//! of it holds at a time (FHIR R4 security-labels.html). Each other label, such as
//! a sensitivity, can name the illness it is to protect, and who reads a patient
//! here reads its label, so none is kept and the Source is told
//! ([`left_out`]). A record keeps the code its Source stated last and a person
//! is served with the strictest of its records, which `pix.serve` writes.
//!
//! The code decides nothing here: who may read a patient is the scope's and the
//! Source rule's alone (`docs/architecture.md` §9). No IHE profile says what a
//! Manager does with a label: our own design.

use fhir_types::r4::coding::Coding;
use fhir_types::r4::patient::Patient;

use crate::store::demographics::DemographicsError;

/// The code system of HL7 v3 Confidentiality.
pub const CONFIDENTIALITY: &str = "http://terminology.hl7.org/CodeSystem/v3-Confidentiality";

/// A code of HL7 v3 `ConfidentialityClassification`, ordered from the least strict
/// to the strictest.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Confidentiality {
    /// `U`, unrestricted.
    Unrestricted,
    /// `L`, low.
    Low,
    /// `M`, moderate.
    Moderate,
    /// `N`, normal.
    Normal,
    /// `R`, restricted.
    Restricted,
    /// `V`, very restricted.
    VeryRestricted,
}

impl Confidentiality {
    /// Returns its code.
    #[must_use]
    pub const fn code(self) -> &'static str {
        match self {
            Self::Unrestricted => "U",
            Self::Low => "L",
            Self::Moderate => "M",
            Self::Normal => "N",
            Self::Restricted => "R",
            Self::VeryRestricted => "V",
        }
    }

    /// Returns the one `code` names, `None` for any other code of the system, such
    /// as the sensitivities it once held.
    #[must_use]
    pub fn of(code: &str) -> Option<Self> {
        [
            Self::Unrestricted,
            Self::Low,
            Self::Moderate,
            Self::Normal,
            Self::Restricted,
            Self::VeryRestricted,
        ]
        .into_iter()
        .find(|known| known.code() == code)
    }

    /// Returns the one `label` states, `None` for a label of another kind.
    fn read(label: &Coding) -> Option<Self> {
        let system = label.system.as_ref()?.value.as_deref()?;
        let code = label.code.as_ref()?.value.as_deref()?;
        (system == CONFIDENTIALITY)
            .then(|| Self::of(code))
            .flatten()
    }

    /// Returns the label a `Patient` is served with.
    #[must_use]
    pub fn coding(self) -> Coding {
        Coding {
            system: Some(CONFIDENTIALITY.into()),
            code: Some(self.code().into()),
            ..Coding::default()
        }
    }
}

/// Returns the security labels of `patient`.
fn labels(patient: &Patient) -> &[Coding] {
    patient.meta.as_ref().map_or(&[], |meta| &meta.security)
}

/// Returns the confidentiality `patient` states, the strictest when it states
/// several, and `None` when it states none, whatever other labels it has.
#[must_use]
pub fn stated(patient: &Patient) -> Option<Confidentiality> {
    labels(patient)
        .iter()
        .filter_map(Confidentiality::read)
        .max()
}

/// Returns the place, from `0`, of each security label of `patient` the store does
/// not keep.
pub fn left_out(patient: &Patient) -> impl Iterator<Item = usize> {
    let kept = stated(patient);
    labels(patient)
        .iter()
        .enumerate()
        .filter(move |(_, label)| {
            let read = Confidentiality::read(label);
            read.is_none() || read != kept
        })
        .map(|(place, _)| place)
}

/// Reads the code `pix.person_served` holds for a person.
///
/// # Errors
/// Returns [`DemographicsError`] for a code that is none, so a patient is never
/// served without the label it has.
pub fn served(code: &str) -> Result<Coding, DemographicsError> {
    Confidentiality::of(code)
        .map(Confidentiality::coding)
        .ok_or(DemographicsError)
}

#[cfg(test)]
mod tests {
    use fhir_types::r4::patient::Patient;

    use super::{CONFIDENTIALITY, Confidentiality, left_out, served, stated};
    use crate::store::demographics::{patient, stored};

    /// The code system of the v3 act codes, which hold the sensitivities.
    const ACT_CODE: &str = "http://terminology.hl7.org/CodeSystem/v3-ActCode";

    /// A Patient with `labels`, each a system and a code.
    fn labelled(labels: &[(&str, &str)]) -> Patient {
        let labels: Vec<String> = labels
            .iter()
            .map(|(system, code)| format!(r#"{{"system":"{system}","code":"{code}"}}"#))
            .collect();
        patient(&format!(
            r#"{{"resourceType":"Patient","meta":{{"security":[{}]}},"birthDate":"1961-04-12"}}"#,
            labels.join(",")
        ))
        .unwrap()
    }

    #[test]
    fn the_strictest_code_a_message_states_is_kept_and_the_milder_one_told() {
        let fed = labelled(&[(CONFIDENTIALITY, "N"), (CONFIDENTIALITY, "R")]);
        assert_eq!(Some(Confidentiality::Restricted), stated(&fed));
        assert_eq!(vec![0], left_out(&fed).collect::<Vec<_>>());
    }

    #[test]
    fn the_codes_are_ordered_from_unrestricted_to_very_restricted() {
        let codes: Vec<_> = ["U", "L", "M", "N", "R", "V"]
            .into_iter()
            .map(|code| Confidentiality::of(code).unwrap())
            .collect();
        assert!(codes.is_sorted());
        for code in codes {
            assert_eq!(Some(code), Confidentiality::of(code.code()));
        }
    }

    #[test]
    fn a_label_of_another_kind_states_no_confidentiality_and_is_told() {
        // `HIV` of v3 Confidentiality itself is one of the codes it once held.
        let others = [
            (ACT_CODE, "PSY"),
            (ACT_CODE, "R"),
            (CONFIDENTIALITY, "HIV"),
            (CONFIDENTIALITY, "r"),
        ];
        let fed = labelled(&others);
        assert_eq!(None, stated(&fed));
        assert_eq!(vec![0, 1, 2, 3], left_out(&fed).collect::<Vec<_>>());
    }

    #[test]
    fn a_label_without_a_code_or_a_system_is_told() {
        let fed = patient(
            r#"{"resourceType":"Patient","meta":{"security":[{"display":"restricted"},{"code":"R"}]}}"#,
        )
        .unwrap();
        assert_eq!(None, stated(&fed));
        assert_eq!(2, left_out(&fed).count());
    }

    #[test]
    fn a_patient_without_a_label_has_nothing_to_tell() {
        let fed = patient(r#"{"resourceType":"Patient","meta":{"versionId":"7"}}"#).unwrap();
        assert_eq!((None, 0), (stated(&fed), left_out(&fed).count()));
    }

    #[test]
    fn a_version_stores_no_label() {
        let demographics = stored(&labelled(&[(CONFIDENTIALITY, "R"), (ACT_CODE, "PSY")])).unwrap();
        assert!(!demographics.expose().contains("meta"));
    }

    #[test]
    fn a_served_code_is_a_coding_and_another_one_is_refused() {
        let coding = served("V").unwrap();
        assert_eq!(
            Some(Confidentiality::VeryRestricted),
            Confidentiality::read(&coding)
        );
        assert!(served("PSY").is_err());
    }
}
