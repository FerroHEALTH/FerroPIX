// SPDX-FileCopyrightText: Cadasto B.V.
// SPDX-License-Identifier: BUSL-1.1

//! A birth order or a sex a Source stated that is not read: what the stored
//! `Patient` holds of it, and how the matching knows it.
//!
//! It is not the same as none. A record that states nothing may still join on a
//! number, a name and a birth date, and one whose Source said something that is not
//! read may be of another child of the same birth. So the element stays, without a
//! value and with the reason FHIR R4 gives for that (`extension-data-absent-reason`,
//! `error`: "Some system or workflow process error means that the information is not
//! available."), and a reader of the `Patient` sees it too. A Source of FHIR may send
//! such an element itself, or a birth order below one. No specification governs what
//! the matching does with it: our own design (`docs/architecture.md` §5.1).

use fhir_types::codec::Value;
use fhir_types::r4::extension::{Extension, ExtensionValue};
use fhir_types::r4::patient::{Patient, PatientMultipleBirth};
use fhir_types::r4::primitives::{Boolean, Code};

/// The extension that says why an element has no value.
const ABSENT: &str = "http://hl7.org/fhir/StructureDefinition/data-absent-reason";

/// The reason of a value that was stated and is not read.
const ERROR: &str = "error";

/// The extension of an element whose value is not read.
fn reason() -> Vec<Extension> {
    vec![Extension {
        url: ABSENT.to_owned(),
        value: Some(ExtensionValue::Code(ERROR.into())),
        ..Extension::default()
    }]
}

/// Returns the multiple birth of a patient whose Source states one that is not read.
#[must_use]
pub fn birth() -> PatientMultipleBirth {
    PatientMultipleBirth::Boolean(Boolean {
        extension: reason(),
        ..Boolean::default()
    })
}

/// Returns the administrative gender of a patient whose Source states one that is
/// not read.
#[must_use]
pub fn sex() -> Code {
    Code {
        extension: reason(),
        ..Code::default()
    }
}

/// Returns the JSON of an element whose value is not read, the `_` property of a
/// primitive (FHIR R4 `json.html`, §2.6.2.3).
#[must_use]
pub fn element() -> Value {
    let object = |members: [(&str, Value); 2]| {
        Value::Object(
            members
                .into_iter()
                .map(|(key, value)| (key.to_owned(), value))
                .collect(),
        )
    };
    let extension = object([
        ("url", Value::String(ABSENT.to_owned())),
        ("valueCode", Value::String(ERROR.to_owned())),
    ]);
    Value::Object(
        [("extension".to_owned(), Value::Array(vec![extension]))]
            .into_iter()
            .collect(),
    )
}

/// The reasons that say that the Source knows no value (FHIR R4 `data-absent-reason`).
///
/// Each other one says that there is a value which is not shown: `masked` ("not available
/// due to security, privacy or related reasons"), `as-text`, a number that is none, and
/// `error`. A code this list lacks is taken as one of those.
const NONE_KNOWN: [&str; 9] = [
    "unknown",
    "asked-unknown",
    "temp-unknown",
    "not-asked",
    "asked-declined",
    "not-applicable",
    "unsupported",
    "not-performed",
    "not-permitted",
];

/// Whether an element without a value, with `extensions`, states something that is
/// not read: it does not say that its Source knows none ([`NONE_KNOWN`]).
fn lost(extensions: &[Extension]) -> bool {
    let reason = extensions
        .iter()
        .filter(|extension| extension.url == ABSENT)
        .find_map(|extension| match &extension.value {
            Some(ExtensionValue::Code(code)) => code.value.as_deref(),
            _ => None,
        });
    reason.is_none_or(|reason| !NONE_KNOWN.contains(&reason))
}

/// Whether `patient` states a multiple birth that is not read: an order below one, or
/// past what the matching holds, or no value.
// NOTE: FHIR R4 Patient §8.1.4 has `multipleBirthInteger` "the actual birth order", which counts
// from one; its type `integer` admits 0, so the resource is conformant and is not refused.
#[must_use]
pub fn birth_in(patient: &Patient) -> bool {
    match &patient.multiple_birth {
        Some(PatientMultipleBirth::Integer(order)) => order.value.map_or_else(
            || lost(&order.extension),
            |order| !u16::try_from(order).is_ok_and(|order| order > 0),
        ),
        Some(PatientMultipleBirth::Boolean(flag)) => flag.value.is_none() && lost(&flag.extension),
        None => false,
    }
}

/// Whether `patient` states an administrative gender without a value that is read.
#[must_use]
pub fn sex_in(patient: &Patient) -> bool {
    patient
        .gender
        .as_ref()
        .is_some_and(|code| code.value.is_none() && lost(&code.extension))
}

#[cfg(test)]
mod tests {
    use fhir_types::codec::{Json as _, Path, Value};
    use fhir_types::r4::patient::Patient;

    use super::{birth, birth_in, element, sex, sex_in};

    fn patient(member: &str) -> Patient {
        let text = format!(r#"{{"resourceType":"Patient",{member}}}"#);
        let value: Value = serde_json::from_str(&text).expect("JSON");
        let object = value.as_object().expect("an object");
        Patient::from_json(object, &mut Path::root("Patient")).expect("a Patient")
    }

    /// The element `name` without a value, for `reason`.
    fn absent(name: &str, reason: &str) -> String {
        format!(
            r#""_{name}":{{"extension":[{{"url":"http://hl7.org/fhir/StructureDefinition/data-absent-reason","valueCode":"{reason}"}}]}}"#
        )
    }

    #[test]
    fn what_is_stated_and_not_read_is_told_from_what_is_not_stated() {
        for (member, lost) in [
            (r#""multipleBirthInteger":0"#.to_owned(), true),
            (r#""multipleBirthInteger":-1"#.to_owned(), true),
            (r#""multipleBirthInteger":70000"#.to_owned(), true),
            (r#""multipleBirthInteger":1"#.to_owned(), false),
            (r#""multipleBirthBoolean":false"#.to_owned(), false),
            (r#""active":true"#.to_owned(), false),
            (absent("multipleBirthBoolean", "error"), true),
            (absent("multipleBirthInteger", "error"), true),
            (absent("multipleBirthInteger", "unknown"), false),
            (absent("multipleBirthBoolean", "asked-declined"), false),
            (absent("multipleBirthBoolean", "masked"), true),
            (absent("multipleBirthBoolean", "as-text"), true),
            (absent("multipleBirthInteger", "not-a-number"), true),
            (absent("multipleBirthInteger", "positive-infinity"), true),
        ] {
            assert_eq!(lost, birth_in(&patient(&member)), "{member}");
        }
        for (member, lost) in [
            (r#""gender":"female""#.to_owned(), false),
            (r#""active":true"#.to_owned(), false),
            (absent("gender", "error"), true),
            (absent("gender", "asked-unknown"), false),
        ] {
            assert_eq!(lost, sex_in(&patient(&member)), "{member}");
        }
    }

    #[test]
    fn the_element_of_a_pid_is_the_one_a_version_keeps() {
        let element = serde_json::to_string(&element()).expect("JSON");
        let read = patient(&format!(
            r#""_multipleBirthBoolean":{element},"_gender":{element}"#
        ));
        assert_eq!(Some(birth()), read.multiple_birth);
        assert_eq!(Some(sex()), read.gender);
        assert!(birth_in(&read) && sex_in(&read));
    }
}
