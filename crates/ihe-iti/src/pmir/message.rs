// SPDX-FileCopyrightText: Cadasto B.V.
// SPDX-License-Identifier: MIT OR Apache-2.0

//! The ITI-93 message read against the PMIR profiles, and the response and
//! refusal written back (§2:3.93.4.1.2, §2:3.93.4.2.2).

use std::collections::BTreeSet;

use fhir_types::codec::{Json, Object, Path, Value};
use fhir_types::r4::bundle::{Bundle, BundleEntry, BundleEntryRequest};
use fhir_types::r4::message_header::{
    MessageHeader, MessageHeaderEvent, MessageHeaderResponse, MessageHeaderSource,
};
use fhir_types::r4::patient::Patient;
use fhir_types::r4::resource::Resource;
use http::StatusCode;
use secrecy::SecretString;

use crate::bundle;
use crate::rest;

use super::error::FeedError;
use super::feed::{Event, Identifier, PatientIdentity, TypeCoding, Unwritable};

/// The event of a feed message (the PMIR `MessageHeader` profile,
/// `MessageHeader.event[x]`).
pub(super) const FEED_EVENT: &str = "urn:ihe:iti:pmir:2019:patient-feed";

/// The event of a feed response (the PMIR `MessageHeader` response profile).
pub(super) const RESPONSE_EVENT: &str = "urn:ihe:iti:pmir:2019:patient-feed-response";

/// The `MessageDefinition` a feed message may name.
pub(super) const FEED_DEFINITION: &str =
    "https://profiles.ihe.net/ITI/PMIR/MessageDefinition/IHE.PMIR.MessageDefinition";

/// The `MessageDefinition` a feed response names.
const RESPONSE_DEFINITION: &str =
    "https://profiles.ihe.net/ITI/PMIR/MessageDefinition/IHE.PMIR.MessageDefinition.Response";

/// The link type of a merged Patient (the PMIR merged Patient profile).
const REPLACED_BY: &str = "replaced-by";

/// One change of a message's history, with the Patient it carries.
pub(super) enum Change {
    /// A `POST`: the created Patient.
    Created(Box<Patient>),
    /// A `PUT` with no `replaced-by` link: the updated Patient.
    Updated(Box<Patient>),
    /// A `DELETE`: the id its `request.url` names, and the Patient when the
    /// entry carries it.
    Deleted {
        /// The deleted Patient's id.
        id: String,
        /// The Patient, when the entry carries it.
        patient: Option<Box<Patient>>,
    },
    /// A `PUT` of a merged Patient: the deprecated Patient and the reference
    /// to the surviving one its `replaced-by` link names.
    Merged {
        /// The deprecated Patient, `active` false.
        deprecated: Box<Patient>,
        /// The reference to the surviving Patient.
        surviving: String,
    },
}

/// One message, read: its `MessageHeader.id`, its source endpoint and its
/// changes, in history order.
pub(super) struct Message {
    /// The `MessageHeader.id`.
    pub(super) id: String,
    /// The `MessageHeader.source.endpoint`.
    #[cfg_attr(
        not(feature = "pmir-server"),
        expect(dead_code, reason = "the Registry side reads it, behind pmir-server")
    )]
    pub(super) source: String,
    /// The changes, in history order.
    pub(super) changes: Vec<Change>,
}

/// Reads the message: its `MessageHeader.id` and its changes, in history
/// order.
pub(super) fn read(media: Option<&str>, body: &[u8]) -> Result<(String, Vec<Event>), FeedError> {
    if !rest::fhir_json(media) {
        return Err(FeedError::NotFhirJson);
    }
    let value: Value = serde_json::from_slice(body).map_err(|error| FeedError::NotJson {
        line: error.line(),
        column: error.column(),
    })?;
    let object: &Object = value.as_object().ok_or(FeedError::NotAResource)?;
    let message = read_bundle(object)?;
    let events = message
        .changes
        .iter()
        .enumerate()
        .map(|(index, change)| change.event(index))
        .collect::<Result<_, _>>()?;
    Ok((message.id, events))
}

impl Change {
    /// The Patient the change writes.
    fn patient_mut(&mut self) -> Option<&mut Patient> {
        match self {
            Self::Created(patient) | Self::Updated(patient) => Some(patient),
            Self::Merged { deprecated, .. } => Some(deprecated),
            Self::Deleted { .. } => None,
        }
    }

    /// The change at history entry `index` as the Consumer keeps it: ids,
    /// identifiers, `active`, links and the three demographics.
    fn event(&self, index: usize) -> Result<Event, FeedError> {
        Ok(match self {
            Self::Created(patient) => Event::Created(PatientIdentity::read(index, patient)?),
            Self::Updated(patient) => Event::Updated(PatientIdentity::read(index, patient)?),
            Self::Deleted { id, patient } => {
                let identifiers = patient
                    .as_deref()
                    .map_or_default(|patient| identity(patient).identifiers().to_vec());
                Event::Deleted(PatientIdentity::new(
                    Some(SecretString::from(id.clone())),
                    identifiers,
                ))
            }
            Self::Merged {
                deprecated,
                surviving,
            } => Event::Merged {
                subsumed: PatientIdentity::read(index, deprecated)?,
                surviving: SecretString::from(surviving.clone()),
            },
        })
    }
}

/// Reads the message from its decoded `object`, held to the PMIR profiles
/// (§2:3.93.4.1.2).
pub(super) fn read_bundle(object: &Object) -> Result<Message, FeedError> {
    match object.get("resourceType").and_then(Value::as_str) {
        Some("Bundle") => {}
        Some(_) => return Err(FeedError::UnexpectedResource),
        None => return Err(FeedError::NotAResource),
    }
    let bundle = Bundle::from_json(object, &mut Path::root("Bundle"))
        .map_err(|error| FeedError::Decode { kind: error.kind })?;
    if bundle.r#type.value.as_deref() != Some("message") {
        return Err(FeedError::BundleType {
            expected: "message",
        });
    }
    let found = bundle.entry.len();
    let [header_entry, history_entry] = <[BundleEntry; 2]>::try_from(bundle.entry)
        .map_err(|_entries| FeedError::EntryCount { found })?;
    let header_url = bundle::full_url(&header_entry).ok_or(FeedError::NoFullUrl { entry: 0 })?;
    let history_url = bundle::full_url(&history_entry).ok_or(FeedError::NoFullUrl { entry: 1 })?;
    let Some(Resource::MessageHeader(header)) = header_entry.resource else {
        return Err(FeedError::NoHeader);
    };
    let message_id = held_header(&header, &header_url, &history_url)?;
    let source = header.source.endpoint.value.clone().unwrap_or_default();
    let Some(Resource::Bundle(history)) = history_entry.resource else {
        return Err(FeedError::NoHistory);
    };
    if history.r#type.value.as_deref() != Some("history") {
        return Err(FeedError::BundleType {
            expected: "history",
        });
    }
    if history.entry.is_empty() {
        return Err(FeedError::EmptyHistory);
    }
    let mut seen: BTreeSet<String> = BTreeSet::new();
    let mut changes = Vec::with_capacity(history.entry.len());
    for (index, entry) in history.entry.into_iter().enumerate() {
        let server = bundle::full_url(&entry);
        let server = server.as_deref().and_then(restful_base);
        let (mut change, patient) = change(index, entry)?;
        if let (Some(server), Some(patient)) = (server, change.patient_mut()) {
            complete_related(patient, server);
        }
        if let Some(patient) = patient
            && !seen.insert(patient)
        {
            return Err(FeedError::Duplicate { index });
        }
        changes.push(change);
    }
    Ok(Message {
        id: message_id,
        source,
        changes,
    })
}

/// The `MessageHeader.id`, once the header holds to the PMIR `MessageHeader`
/// profile and focuses on the entry at `history_url` (§2:3.93.4.1.2.2).
fn held_header(
    header: &MessageHeader,
    header_url: &str,
    history_url: &str,
) -> Result<String, FeedError> {
    let id = header
        .id
        .clone()
        .filter(|id| !id.is_empty())
        .ok_or(FeedError::NoMessageId)?;
    match &header.event {
        MessageHeaderEvent::Uri(uri) if uri.value.as_deref() == Some(FEED_EVENT) => {}
        _ => return Err(FeedError::Event),
    }
    if let Some(definition) = &header.definition
        && definition.value.as_deref() != Some(FEED_DEFINITION)
    {
        return Err(FeedError::Definition);
    }
    if header.destination.is_empty() {
        return Err(FeedError::NoDestination);
    }
    let [focus] = header.focus.as_slice() else {
        return Err(FeedError::Focus);
    };
    let reference = focus
        .reference
        .as_ref()
        .and_then(|reference| reference.value.as_deref())
        .ok_or(FeedError::Focus)?;
    if !resolves(reference, header_url, history_url) {
        return Err(FeedError::Focus);
    }
    Ok(id)
}

/// Whether `reference`, written in the entry at `from`, names the entry at
/// `to` (FHIR R4 bundle.html, Resolving references in Bundles): an absolute
/// reference names the entry whose `fullUrl` it is, and a relative
/// `[type]/[id]` one is appended to the base of a REST `from`.
fn resolves(reference: &str, from: &str, to: &str) -> bool {
    if reference == to {
        return true;
    }
    let Some((kind, id)) = reference.split_once('/') else {
        return false;
    };
    if kind.is_empty() || id.is_empty() || id.contains('/') {
        return false;
    }
    restful_base(from).is_some_and(|base| format!("{base}/{reference}") == to)
}

/// The `[base]` of a REST `fullUrl`, `[base]/[type]/[id]` under `http` or
/// `https` (FHIR R4 references.html, the REST URL form).
fn restful_base(full_url: &str) -> Option<&str> {
    let (rest, id) = full_url.rsplit_once('/')?;
    let (base, kind) = rest.rsplit_once('/')?;
    let restful = (base.starts_with("https://") || base.starts_with("http://"))
        && !id.is_empty()
        && kind
            .chars()
            .next()
            .is_some_and(|first| first.is_ascii_uppercase())
        && kind
            .chars()
            .all(|character| character.is_ascii_alphabetic());
    restful.then_some(base)
}

/// Completes each relative reference of a link of `patient` to a `RelatedPerson` with the
/// `server` the entry's `fullUrl` names, so that it names the same resource outside the message.
// NOTE: FHIR R4 bundle.html, Resolving references in Bundles: a relative reference is appended to
// the base of the entry's RESTful `fullUrl`, and a `urn:uuid` one gives it none.
fn complete_related(patient: &mut Patient, server: &str) {
    for link in &mut patient.link {
        if let Some(reference) = &mut link.other.reference
            && let Some(relative) = &reference.value
            && relative.starts_with("RelatedPerson/")
        {
            reference.value = Some(format!("{server}/{relative}"));
        }
    }
}

/// The change history entry `index` reports, and the Patient it changes when
/// the entry names one, which no other entry may change.
fn change(index: usize, entry: BundleEntry) -> Result<(Change, Option<String>), FeedError> {
    let request = entry.request.ok_or(FeedError::NoRequest { index })?;
    let response = entry.response.ok_or(FeedError::NoResponse { index })?;
    // NOTE: PMIR §2:3.93.4.1.2.3: the history holds only the changes that
    // succeeded, so an entry whose response is not a 2xx is refused.
    let succeeded = response
        .status
        .value
        .as_deref()
        .and_then(|status| status.split(' ').next())
        .and_then(|code| code.parse::<u16>().ok())
        .and_then(|code| StatusCode::from_u16(code).ok())
        .is_some_and(|status| status.is_success());
    if !succeeded {
        return Err(FeedError::Unsuccessful { index });
    }
    let named = named_patient(&request);
    match request.method.value.as_deref() {
        Some("POST") => {
            let patient = patient(index, entry.resource)?;
            if merges(&patient) {
                return Err(FeedError::Merge { index });
            }
            let key = patient.id.clone();
            Ok((Change::Created(patient), key))
        }
        Some("PUT") => {
            let patient = patient(index, entry.resource)?;
            let key = same_patient(index, named, patient.id.clone())?;
            if merges(&patient) {
                let surviving = merged(&patient).ok_or(FeedError::Merge { index })?;
                return Ok((
                    Change::Merged {
                        deprecated: patient,
                        surviving,
                    },
                    key,
                ));
            }
            Ok((Change::Updated(patient), key))
        }
        Some("DELETE") => {
            let named = named.ok_or(FeedError::RequestUrl { index })?;
            let patient = match entry.resource {
                None => None,
                Some(Resource::Patient(patient)) => {
                    same_patient(index, Some(named.clone()), patient.id.clone())?;
                    Some(patient)
                }
                Some(_) => return Err(FeedError::NotAPatient { index }),
            };
            Ok((
                Change::Deleted {
                    id: named.clone(),
                    patient,
                },
                Some(named),
            ))
        }
        _ => Err(FeedError::Method { index }),
    }
}

/// The `Patient` a create or an update carries.
fn patient(index: usize, resource: Option<Resource>) -> Result<Box<Patient>, FeedError> {
    match resource {
        Some(Resource::Patient(patient)) => Ok(patient),
        Some(_) => Err(FeedError::NotAPatient { index }),
        None => Err(FeedError::NoResource { index }),
    }
}

/// The Patient id an update or a delete's `request.url` names,
/// `Patient/[id]` relative or under any base, with an optional
/// `/_history/[vid]`, or `None` when it names none.
fn named_patient(request: &BundleEntryRequest) -> Option<String> {
    bundle::logical_id(request.url.value.as_deref()?, "Patient")
}

/// The Patient an entry changes: the one its resource carries, which must be
/// the one its `request.url` names when both do.
fn same_patient(
    index: usize,
    named: Option<String>,
    carried: Option<String>,
) -> Result<Option<String>, FeedError> {
    match (named, carried) {
        (Some(named), Some(carried)) if named != carried => Err(FeedError::RequestUrl { index }),
        (named, carried) => Ok(carried.or(named)),
    }
}

/// Whether `patient` carries a `replaced-by` link, which makes its entry a
/// merge (§2:3.93.4.1.2.4).
fn merges(patient: &Patient) -> bool {
    patient
        .link
        .iter()
        .any(|link| link.r#type.value.as_deref() == Some(REPLACED_BY))
}

/// The surviving Patient a merged `patient` names, when it holds to the
/// merged Patient profile: `active` false and exactly that one link, whose
/// `other` carries a reference.
fn merged(patient: &Patient) -> Option<String> {
    let deprecated = patient
        .active
        .as_ref()
        .and_then(|active| active.value)
        .is_some_and(|active| !active);
    let [link] = patient.link.as_slice() else {
        return None;
    };
    if !deprecated || link.r#type.value.as_deref() != Some(REPLACED_BY) {
        return None;
    }
    link.other
        .reference
        .as_ref()
        .and_then(|reference| reference.value.clone())
        .filter(|reference| !reference.is_empty())
}

/// The resource id and business identifiers of `patient`, each with its type's
/// codings, and nothing else it carries.
pub(super) fn identity(patient: &Patient) -> PatientIdentity {
    // NOTE: FHIR R4 Identifier.value is 0..1; an identifier with no value
    // identifies nothing, so it is legitimately absent here.
    let identifiers = patient
        .identifier
        .iter()
        .filter_map(|identifier| {
            let value = identifier.value.as_ref()?.value.clone()?;
            let system = identifier
                .system
                .as_ref()
                .and_then(|system| system.value.clone());
            let types = identifier
                .r#type
                .iter()
                .flat_map(|kind| &kind.coding)
                .filter_map(|coding| {
                    Some(TypeCoding {
                        system: coding
                            .system
                            .as_ref()
                            .and_then(|system| system.value.clone()),
                        code: coding.code.as_ref()?.value.clone()?,
                    })
                })
                .collect();
            Some(Identifier::new(system, SecretString::from(value)).with_types(types))
        })
        .collect();
    PatientIdentity::new(patient.id.clone().map(SecretString::from), identifiers)
}

/// The `MessageHeader` `id` of `event` from `source`, every other element
/// empty (the PMIR `MessageHeader` profiles).
pub(super) fn header(id: &str, event: &str, source: &str) -> MessageHeader {
    MessageHeader {
        id: Some(id.to_owned()),
        meta: None,
        implicit_rules: None,
        language: None,
        text: None,
        contained: Vec::new(),
        extension: Vec::new(),
        modifier_extension: Vec::new(),
        event: MessageHeaderEvent::Uri(event.into()),
        destination: Vec::new(),
        sender: None,
        enterer: None,
        author: None,
        source: MessageHeaderSource {
            endpoint: source.into(),
            ..MessageHeaderSource::default()
        },
        responsible: None,
        reason: None,
        response: None,
        focus: Vec::new(),
        definition: None,
    }
}

/// The feed response `response_id` from `source`, answering with
/// `response` and containing `contained`: a `Bundle` of type `message` whose
/// one entry is its `MessageHeader` (§2:3.93.4.2.2).
pub(super) fn response(
    response_id: &str,
    source: &str,
    response: MessageHeaderResponse,
    contained: Vec<Resource>,
) -> Bundle {
    let header = MessageHeader {
        contained,
        response: Some(response),
        definition: Some(RESPONSE_DEFINITION.into()),
        ..header(response_id, RESPONSE_EVENT, source)
    };
    Bundle {
        r#type: "message".into(),
        entry: vec![BundleEntry {
            full_url: Some(format!("urn:uuid:{response_id}").into()),
            resource: Some(Resource::MessageHeader(Box::new(header))),
            ..BundleEntry::default()
        }],
        ..Bundle::default()
    }
}

/// The response to the message `request_id` that reports `ok`, as FHIR JSON
/// (§2:3.93.4.2.2).
pub(super) fn acknowledgement(
    request_id: &str,
    response_id: &str,
    source: &str,
) -> Result<Vec<u8>, Unwritable> {
    let ok = MessageHeaderResponse {
        identifier: request_id.into(),
        code: "ok".into(),
        ..MessageHeaderResponse::default()
    };
    serde_json::to_vec(&response(response_id, source, ok, Vec::new())).map_err(Unwritable)
}

#[cfg(test)]
mod tests {
    use fhir_types::r4::patient::{Patient, PatientLink};
    use fhir_types::r4::reference::Reference;

    use super::{complete_related, resolves, restful_base};

    #[test]
    fn only_a_relative_reference_to_a_related_person_is_completed() {
        let server = "https://ehr.example.org/fhir";
        let absolute = "https://other.example.org/fhir/RelatedPerson/1";
        for (sent, read) in [
            (
                "RelatedPerson/1",
                "https://ehr.example.org/fhir/RelatedPerson/1",
            ),
            (absolute, absolute),
            ("Patient/1", "Patient/1"),
        ] {
            let mut patient = Patient {
                link: vec![PatientLink {
                    other: Reference {
                        reference: Some(sent.into()),
                        ..Reference::default()
                    },
                    ..PatientLink::default()
                }],
                ..Patient::default()
            };
            complete_related(&mut patient, server);
            let link = patient
                .link
                .first()
                .and_then(|link| link.other.reference.as_ref());
            assert_eq!(Some(read), link.and_then(|link| link.value.as_deref()));
        }
    }

    #[test]
    fn a_relative_reference_resolves_against_a_restful_full_url() {
        let header = "https://pmir.example.org/fhir/MessageHeader/m1";
        let history = "https://pmir.example.org/fhir/Bundle/h1";
        assert!(resolves("Bundle/h1", header, history));
        assert!(resolves(history, header, history), "absolute");
        assert!(!resolves("Bundle/h2", header, history), "another id");
        assert!(!resolves("Bundle/h1", "urn:uuid:1", history), "no base");
        assert!(!resolves("h1", header, history), "no type");
    }

    #[test]
    fn a_restful_full_url_has_a_type_and_an_id_under_http() {
        assert_eq!(
            Some("https://pmir.example.org/fhir"),
            restful_base("https://pmir.example.org/fhir/Patient/p1")
        );
        assert_eq!(
            None,
            restful_base("urn:uuid:7f4b3c2a-0000-4000-8000-000000000001")
        );
        assert_eq!(
            None,
            restful_base("https://pmir.example.org/fhir/patient/p1")
        );
    }
}
