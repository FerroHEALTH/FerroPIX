// SPDX-FileCopyrightText: Cadasto B.V.
// SPDX-License-Identifier: BUSL-1.1

//! The demographics a version stores: the fed `Patient` without a value
//! that names the patient in a domain.
//!
//! The identifiers go to their own rows, found by their HMAC and sealed in
//! a sensitive domain (`docs/architecture.md` §4.2), so the `jsonb` column
//! holds no identifier: `identifier`, `link` (whose `other.identifier`
//! names the survivor of a duplicate), `contained`, the narrative `text`
//! and the resource's `id` and `meta` are dropped, and the elements of the
//! PDQm Patient profile the scorer and the search read stay (PIXm 3.1.0
//! §2:3.104.4.1.2.1). Of `link` the reference to a related person stays, the
//! patient in another role, such as a mother at her newborn ([`related`]). No
//! specification governs what is stored: our own design.

use fhir_types::codec::{Json as _, Path, Value};
use fhir_types::r4::patient::{Patient, PatientLink};
use fhir_types::r4::reference::Reference;
use url::Url;

use crate::store::record::Demographics;

/// The members of a `Patient` the stored demographics leave out, `link` but for
/// its [`related`] ones.
const DROPPED: [&str; 6] = ["id", "meta", "text", "contained", "identifier", "link"];

/// Returns the demographics `patient` stores, `own` the FHIR base of this server when it is
/// known: no reference to a related person there is stored ([`is_own`]).
///
/// # Errors
/// Returns [`DemographicsError`] when the generated model cannot write the
/// Patient, which a Patient it read never causes.
pub fn stored(patient: &Patient, own: Option<&Url>) -> Result<Demographics, DemographicsError> {
    let mut object = patient.to_json().map_err(|_encode| DemographicsError)?;
    for member in DROPPED {
        object.remove(member);
    }
    let kept: Vec<Value> = patient
        .link
        .iter()
        .filter(|link| !own.is_some_and(|own| is_own(link, own)))
        .filter_map(related)
        .map(|link| link.to_json().map(Value::Object))
        .collect::<Result<_, _>>()
        .map_err(|_encode| DemographicsError)?;
    if !kept.is_empty() {
        object.insert(String::from("link"), Value::Array(kept));
    }
    let text = serde_json::to_string(&Value::Object(object)).map_err(|_json| DemographicsError)?;
    Demographics::from_json(text).map_err(|_json| DemographicsError)
}

/// Returns what the stored demographics keep of `link`: the reference of a
/// `seealso` link to a `RelatedPerson`, and nothing for any other link.
///
/// The related person is the patient in another role: the link stands on a mother's
/// `Patient`, and the `RelatedPerson` is she at her newborn. An identifier or a name
/// beside the reference is not kept, since the demographics hold no identifier and
/// her own `Patient` states both. A link never takes part in the matching.
// NOTE: PMIR 1.6.0 §2:3.93.4.1.2.5 and FHIR R4 Patient §8.1.8, the link of a mother to her
// newborn, which PMIR §2:3.93.4.1.3 has the Registry persist with the master identity.
#[must_use]
pub fn related(link: &PatientLink) -> Option<PatientLink> {
    let reference = link.other.reference.as_ref()?.value.as_deref()?;
    let kept = link.r#type.value.as_deref() == Some("seealso")
        && link.modifier_extension.is_empty()
        && is_related_person(reference);
    kept.then(|| PatientLink {
        other: Reference {
            reference: Some(reference.into()),
            ..Reference::default()
        },
        r#type: "seealso".into(),
        ..PatientLink::default()
    })
}

/// Whether `link` names a `RelatedPerson` at this server, whose FHIR base is `own`: under it, or
/// under the public base URL it is a path of.
///
/// FerroPIX serves none, so such a reference says as little as a relative one (#1348).
#[must_use]
pub fn is_own(link: &PatientLink, own: &Url) -> bool {
    let fhir = own.as_str().trim_end_matches('/');
    let public = fhir.strip_suffix("/fhir").unwrap_or(fhir);
    let reference = link.other.reference.as_ref();
    reference
        .and_then(|reference| Url::parse(reference.value.as_deref()?).ok())
        .is_some_and(|named| {
            [fhir, public].iter().any(|base| {
                let rest = named.as_str().strip_prefix(base);
                rest.is_some_and(|rest| rest.starts_with("/RelatedPerson/"))
            })
        })
}

/// Whether `reference` is an absolute literal reference to a `RelatedPerson`, of one version or
/// not (FHIR R4 references.html).
///
/// A relative one names a resource of the server that gives it, and FerroPIX serves none, so
/// two hospitals that each send `RelatedPerson/1` would name one person (#1348).
/// One with a query, which can hold an identifier, or with a credential is none.
fn is_related_person(reference: &str) -> bool {
    let id = |text: &str| {
        (1..=64).contains(&text.len())
            && text
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'.'))
    };
    let Some((base, rest)) = reference.rsplit_once("RelatedPerson/") else {
        return false;
    };
    let named = match rest.split_once("/_history/") {
        Some((name, version)) => id(name) && id(version),
        None => id(rest),
    };
    let server = || {
        base.ends_with('/')
            && Url::parse(base).is_ok_and(|url| {
                matches!(url.scheme(), "http" | "https")
                    && url.username().is_empty()
                    && url.password().is_none()
                    && url.query().is_none()
                    && url.fragment().is_none()
            })
    };
    named && server()
}

/// Reads the `Patient` a version's stored demographics hold, without a link that
/// is not [`related`]: an earlier release stored a relative reference.
///
/// # Errors
/// Returns [`DemographicsError`] when the stored text is no Patient the
/// generated model reads.
pub fn patient(demographics: &str) -> Result<Patient, DemographicsError> {
    let value: Value = serde_json::from_str(demographics).map_err(|_json| DemographicsError)?;
    let object = value.as_object().ok_or(DemographicsError)?;
    let mut patient = Patient::from_json(object, &mut Path::root("Patient"))
        .map_err(|_decode| DemographicsError)?;
    patient.link.retain(|link| related(link).is_some());
    Ok(patient)
}

/// Stored demographics that do not read, or a Patient that does not write.
///
/// It carries neither the text nor the parser's message, which may quote a
/// value.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
#[error("the stored demographics are no Patient the generated model reads or writes")]
pub struct DemographicsError;

#[cfg(test)]
mod tests {
    use ferropix_testkit::synthetic::{FAMILY_NAMES, HOSPITAL_DOMAIN};
    use fhir_types::codec::{Json as _, Path, Value};
    use fhir_types::r4::patient::Patient;

    use url::Url;

    use super::{is_own, patient, related, stored};

    #[test]
    fn the_stored_demographics_hold_no_identifier_and_read_back_as_the_patient() {
        let family = FAMILY_NAMES[0];
        let fed = patient(&format!(
            r#"{{"resourceType":"Patient","id":"x","identifier":[{{"system":"{HOSPITAL_DOMAIN}","value":"H-777001"}}],
            "name":[{{"family":"{family}"}}],"birthDate":"1961-04-12",
            "link":[{{"other":{{"identifier":{{"system":"{HOSPITAL_DOMAIN}","value":"H-777002"}}}},"type":"replaced-by"}}]}}"#
        ))
        .unwrap();
        let demographics = stored(&fed, None).unwrap();
        let text = demographics.expose();
        assert!(!text.contains("H-777001"), "the identifier is dropped");
        assert!(
            !text.contains("H-777002"),
            "the survivor's identifier is dropped"
        );
        assert!(!text.contains("\"id\""), "the logical id is dropped");
        let back = patient(text).unwrap();
        assert!(back.identifier.is_empty() && back.link.is_empty());
        assert_eq!(
            Some(family),
            back.name[0]
                .family
                .as_ref()
                .and_then(|f| f.value.as_deref())
        );
    }

    /// The `Patient` a message states in `text`.
    fn fed(text: &str) -> Patient {
        let value: Value = serde_json::from_str(text).unwrap();
        Patient::from_json(value.as_object().unwrap(), &mut Path::root("Patient")).unwrap()
    }

    #[test]
    fn a_related_person_at_this_server_is_told_from_one_at_another() {
        let own = Url::parse("https://pix.example.org/fhir").unwrap();
        for (reference, at_this) in [
            ("https://pix.example.org/fhir/RelatedPerson/1", true),
            ("https://PIX.example.org:443/fhir/RelatedPerson/1", true),
            ("https://pix.example.org/RelatedPerson/1", true),
            ("https://pix.example.org/ehr/fhir/RelatedPerson/1", false),
            (
                "https://pix.example.org.evil.example/fhir/RelatedPerson/1",
                false,
            ),
            ("RelatedPerson/1", false),
        ] {
            let link = format!(r#"{{"other":{{"reference":"{reference}"}},"type":"seealso"}}"#);
            let read = fed(&format!(r#"{{"resourceType":"Patient","link":[{link}]}}"#));
            assert_eq!(at_this, is_own(&read.link[0], &own), "{reference}");
        }
    }

    #[test]
    fn a_relative_reference_an_earlier_release_stored_is_not_read() {
        let link = r#"{"other":{"reference":"RelatedPerson/1"},"type":"seealso"}"#;
        let stored = format!(r#"{{"resourceType":"Patient","link":[{link}]}}"#);
        assert_eq!(None, patient(&stored).unwrap().link.first());
    }

    #[test]
    fn a_link_to_a_related_person_is_kept_by_its_reference_alone() {
        let kept = |code: &str, other: &str| {
            let read = fed(&format!(
                r#"{{"resourceType":"Patient","link":[{{"other":{other},"type":"{code}"}}]}}"#
            ));
            let back = patient(stored(&read, None).unwrap().expose()).unwrap();
            assert_eq!(back.link.first(), related(&read.link[0]).as_ref());
            let reference = back.link.first()?.other.reference.as_ref()?;
            reference.value.clone()
        };
        for reference in [
            "https://ehr.example.org/fhir/RelatedPerson/mom/_history/2",
            "https://ehr.example.org/fhir/RelatedPerson/mom",
        ] {
            let other = format!(r#"{{"reference":"{reference}"}}"#);
            assert_eq!(Some(reference), kept("seealso", &other).as_deref());
            assert_eq!(None, kept("refer", &other), "{reference}");
        }
        for reference in [
            "RelatedPerson/mom",
            "RelatedPerson/mom/_history/2",
            "RelatedPerson?identifier=urn:oid:2.999.1|H-777002",
            "https://ehr.example.org/fhir/RelatedPerson/?identifier=H-777002",
            "https://ehr.example.org/fhir?x=H-777002/RelatedPerson/mom",
            "https://user:H-777002.example.org/RelatedPerson/mom",
            "RelatedPerson/",
            "NoRelatedPerson/mom",
            "Patient/mom",
            "#mom",
        ] {
            let other = format!(r#"{{"reference":"{reference}"}}"#);
            assert_eq!(None, kept("seealso", &other), "{reference}");
        }
        let named = format!(
            r#"{{"reference":"https://ehr.example.org/fhir/RelatedPerson/mom","display":"{}",
            "identifier":{{"system":"{HOSPITAL_DOMAIN}","value":"H-777002"}}}}"#,
            FAMILY_NAMES[1]
        );
        let read = patient(&format!(
            r#"{{"resourceType":"Patient","link":[{{"other":{named},"type":"seealso"}}]}}"#
        ))
        .unwrap();
        let demographics = stored(&read, None).unwrap();
        let text = demographics.expose();
        assert!(text.contains("RelatedPerson/mom"));
        for value in ["H-777002", FAMILY_NAMES[1]] {
            assert!(!text.contains(value), "nothing else of her is stored");
        }
    }

    #[test]
    fn text_that_is_no_patient_is_refused_without_quoting_it() {
        let error = patient(r#"{"resourceType":"Patient","birthDate":17}"#).unwrap_err();
        assert!(!error.to_string().contains("17"));
        assert!(patient("[").is_err());
    }
}
