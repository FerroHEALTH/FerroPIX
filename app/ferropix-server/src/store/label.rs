// SPDX-FileCopyrightText: Cadasto B.V.
// SPDX-License-Identifier: BUSL-1.1

//! The security labels of a patient (`Patient.meta.security`).
//!
//! FHIR R4 has a server preserve the labels of a write (Resource §2.26.3.7) and
//! merge the existing ones with the new, unless it is known that one no longer
//! holds (§2.26.3.9). So a version stores the labels its Source stated, inside its
//! demographics. A message that states none says nothing of them and the record
//! keeps what it had; one that states any says which hold, so a Source lifts a
//! label by stating another, such as `N`. A person is served with the labels of all
//! its records, each once, which `pix.serve` keeps beside the served record.
//!
//! A label decides nothing here: who may read a patient is the scope's and the
//! Source rule's alone (`docs/architecture.md` §9). No IHE profile says what a
//! Manager does with one, and no specification how Sources that differ are
//! joined: our own design.

use fhir_types::codec::{Json as _, Object, Path, Value};
use fhir_types::r4::coding::Coding;

use crate::store::demographics::DemographicsError;

/// Leaves of the `meta` of the Patient `object` its security labels alone, and
/// no `meta` at all without one.
pub(super) fn keep(object: &mut Object) {
    let labels = object
        .remove("meta")
        .and_then(|meta| meta.get("security").cloned());
    if let Some(labels) = labels {
        let meta = Object::from([(String::from("security"), labels)]);
        object.insert(String::from("meta"), Value::Object(meta));
    }
}

/// Reads the labels `pix.person_served` holds for a person, a JSON array of
/// `Coding`.
///
/// # Errors
/// Returns [`DemographicsError`] for a text that is none, so a patient is never
/// served without a label that does not read.
pub fn read(labels: &str) -> Result<Vec<Coding>, DemographicsError> {
    let value: Value = serde_json::from_str(labels).map_err(|_json| DemographicsError)?;
    value
        .as_array()
        .ok_or(DemographicsError)?
        .iter()
        .map(|label| {
            let object = label.as_object().ok_or(DemographicsError)?;
            Coding::from_json(object, &mut Path::root("Coding"))
                .map_err(|_decode| DemographicsError)
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use fhir_types::r4::patient::Patient;

    use super::read;
    use crate::feed::change::{Part, Parts, Stated, complete};
    use crate::store::demographics::{patient, stored};

    /// The label for a restricted record, of v3 Confidentiality.
    const RESTRICTED: &str = r#"{"system":"http://terminology.hl7.org/CodeSystem/v3-Confidentiality","code":"R","display":"restricted"}"#;

    /// A Patient whose `meta` holds `members`.
    fn labelled(members: &str) -> Patient {
        patient(&format!(
            r#"{{"resourceType":"Patient","meta":{{{members}}},"birthDate":"1961-04-12"}}"#
        ))
        .unwrap()
    }

    #[test]
    fn a_version_stores_the_labels_and_nothing_else_of_the_meta() {
        let fed = labelled(&format!(
            r#""versionId":"7","source":"urn:oid:2.999.4","tag":[{{"code":"t-1"}}],"security":[{RESTRICTED}]"#
        ));
        let demographics = stored(&fed).unwrap();
        let text = demographics.expose();
        for dropped in ["versionId", "2.999.4", "t-1"] {
            assert!(!text.contains(dropped), "{dropped}");
        }
        let back = patient(text).unwrap().meta.unwrap();
        assert_eq!(fed.meta.unwrap().security, back.security);
    }

    #[test]
    fn a_version_without_a_label_stores_no_meta() {
        let demographics = stored(&labelled(r#""versionId":"7""#)).unwrap();
        assert!(!demographics.expose().contains("meta"));
    }

    #[test]
    fn a_message_that_has_no_place_for_a_label_leaves_it() {
        let head = labelled(&format!(r#""security":[{RESTRICTED}]"#));
        let labels = head.meta.clone();
        let message = Patient {
            gender: Some("female".into()),
            ..Patient::default()
        };
        let stated = Stated {
            parts: [Part::Gender].into_iter().collect::<Parts>(),
            at: None,
            late: false,
            names: None,
            home_numbers: None,
            dead: false,
            multiple: false,
        };
        let next = complete(head, None, &message, stated);
        assert_eq!(labels, next.patient.meta);
    }

    #[test]
    fn labels_that_do_not_read_are_refused_without_quoting_them() {
        assert_eq!(1, read(&format!("[{RESTRICTED}]")).unwrap().len());
        for wrong in ["{}", "[17]", r#"[{"code":17}]"#, "["] {
            let error = read(wrong).unwrap_err();
            assert!(!error.to_string().contains("17"), "{wrong}");
        }
    }
}
