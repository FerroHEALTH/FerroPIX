// SPDX-FileCopyrightText: Cadasto B.V.
// SPDX-License-Identifier: BUSL-1.1

//! The records of the operator API: a steward's view and decision, a
//! steward's search, an export of the trail, a reveal, and an
//! administrator's write of a domain.

use ihe_atna::balp::{
    CREATE, Coded, DELETE, DESTINATION_ROLE, Described, Detail, EXPORT, Entity, EventKind,
    Exchange, Outcome, READ, REST, SEARCH, SOURCE_ROLE, SYSTEM_OBJECT, UPDATE,
};
use secrecy::SecretString;

use super::{Call, person_data};
use crate::store::ending::Ended;
use crate::store::subscription::address;

/// A steward action on a person.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StewardAction {
    /// The person's record was viewed.
    View,
    /// A link, not-a-match or defer decision, a merge or an unmerge changed
    /// the person.
    Decide,
}

/// Returns the record of a steward action on `person` (`Patient/{id}`),
/// ended in `outcome`: a `RESTful` read or update (BALP 1.1.4 §3:5.7.3).
#[must_use]
pub fn steward(call: &Call, action: StewardAction, person: &str, outcome: Outcome) -> Exchange {
    let (profile, subtype, code, client, server) = match action {
        StewardAction::View => (
            "https://profiles.ihe.net/ITI/BALP/StructureDefinition/IHE.BasicAudit.PatientRead",
            READ,
            "R",
            DESTINATION_ROLE,
            SOURCE_ROLE,
        ),
        StewardAction::Decide => (
            "https://profiles.ihe.net/ITI/BALP/StructureDefinition/IHE.BasicAudit.PatientUpdate",
            UPDATE,
            "U",
            SOURCE_ROLE,
            DESTINATION_ROLE,
        ),
    };
    call.exchange(
        EventKind {
            profile,
            event_type: REST,
            subtypes: vec![subtype],
            action: code,
            client,
            server,
        },
        outcome,
        vec![
            person_data(Some(person)),
            Entity::PatientReference(SecretString::from(person.to_owned())),
        ],
    )
}

/// Returns the records of a steward's search `query`, its raw request,
/// that found `persons` (`Patient/{id}` each), ended in `outcome`.
///
/// One BALP Patient Query record per person found, or one BALP Query record
/// with no patient when none was (BALP 1.1.4 §1:52.4.1.6, §3:5.7.3).
#[must_use]
pub fn steward_search(
    call: &Call,
    query: &SecretString,
    persons: &[String],
    outcome: Outcome,
) -> Vec<Exchange> {
    let kind = |profile| EventKind {
        profile,
        event_type: REST,
        subtypes: vec![SEARCH],
        action: "E",
        client: SOURCE_ROLE,
        server: DESTINATION_ROLE,
    };
    if persons.is_empty() {
        return vec![call.exchange(
            kind("https://profiles.ihe.net/ITI/BALP/StructureDefinition/IHE.BasicAudit.Query"),
            outcome,
            vec![Entity::Query(query.clone())],
        )];
    }
    persons
        .iter()
        .map(|person| {
            call.exchange(
                kind(
                    "https://profiles.ihe.net/ITI/BALP/StructureDefinition/IHE.BasicAudit.PatientQuery",
                ),
                outcome,
                vec![
                    Entity::Query(query.clone()),
                    Entity::PatientReference(SecretString::from(person.clone())),
                ],
            )
        })
        .collect()
}

/// Returns the record of an export of the steward trail of `rows` actions,
/// filtered to the person `person` (`Patient/{id}`) when the filter names
/// one, ended in `outcome`.
///
/// An Export event (DICOM `110106`) the system sends to the steward; no BALP
/// pattern describes a trail export, so the record claims no profile (no
/// specification governs this: our own design).
#[must_use]
pub fn export(call: &Call, rows: usize, person: Option<&str>, outcome: Outcome) -> Exchange {
    let mut entities = vec![Entity::Described(Described {
        what: None,
        kind: SYSTEM_OBJECT,
        role: None,
        name: Some(String::from("steward_action")),
        description: Some(String::from("the steward audit trail")),
        details: vec![Detail::new("rows", rows.to_string())],
        security_labels: Vec::new(),
    })];
    if let Some(person) = person {
        entities.push(Entity::PatientReference(SecretString::from(
            person.to_owned(),
        )));
    }
    call.exchange(
        EventKind {
            profile: "",
            event_type: EXPORT,
            subtypes: vec![READ],
            action: "R",
            client: DESTINATION_ROLE,
            server: SOURCE_ROLE,
        },
        outcome,
        entities,
    )
}

/// The `disclose` subtype of a privacy disclosure (BALP 1.1.4
/// `IHE.BasicAudit.PrivacyDisclosure.Source`, `subtype:disclosure`).
pub const DISCLOSE: Coded = Coded::fixed(
    "http://terminology.hl7.org/CodeSystem/iso-21089-lifecycle",
    "disclose",
    "Disclose Record Lifecycle Event",
);

/// What a reveal disclosed.
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct Disclosed<'a> {
    /// `identifier` or `pseudonym`.
    pub kind: &'static str,
    /// The identifier's domain system, or the pseudonymisation domain's
    /// namespace.
    pub system: &'a str,
    /// The steward's reason.
    pub reason: &'a str,
}

impl std::fmt::Debug for Disclosed<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Disclosed")
            .field("kind", &self.kind)
            .field("system", &self.system)
            .finish_non_exhaustive()
    }
}

/// Returns the record of a steward's reveal, a privacy disclosure at the
/// source.
///
/// The reveal is of `disclosed` of the person `person` (`Patient/{id}`),
/// ended in `outcome` (BALP 1.1.4 §3:5.7.7,
/// `IHE.BasicAudit.PrivacyDisclosure.Source`).
///
/// FerroPIX is the source agent and the steward's client the recipient; the
/// patient is the subject (§1:52.4.1.6) and the disclosed data an entity
/// naming its kind and domain, never its value. `purposeOfEvent` carries the
/// coded purposes of the steward's token, and the steward's reason, which is
/// free text, is a `reason` detail of the data entity (no specification
/// governs the reason's place: our own design).
#[must_use]
pub fn disclosure(
    call: &Call,
    person: &str,
    disclosed: Disclosed<'_>,
    outcome: Outcome,
) -> Exchange {
    call.exchange(
        EventKind {
            profile: "https://profiles.ihe.net/ITI/BALP/StructureDefinition/IHE.BasicAudit.PrivacyDisclosure.Source",
            event_type: EXPORT,
            subtypes: vec![DISCLOSE, READ],
            action: "R",
            client: DESTINATION_ROLE,
            server: SOURCE_ROLE,
        },
        outcome,
        vec![
            Entity::PatientReference(SecretString::from(person.to_owned())),
            Entity::Described(Described {
                what: None,
                kind: SYSTEM_OBJECT,
                role: None,
                name: Some(disclosed.kind.to_owned()),
                description: None,
                details: vec![
                    Detail::new("system", disclosed.system),
                    Detail::new("reason", disclosed.reason),
                ],
                security_labels: Vec::new(),
            }),
        ],
    )
}

/// Returns the record of an administrator's write of the pseudonymisation
/// domain `namespace`, a creation when `created`, ended in `outcome`; a
/// system object, as an identifier domain's write is.
#[must_use]
pub fn pseudonym_domain_write(
    call: &Call,
    created: bool,
    namespace: &str,
    outcome: Outcome,
) -> Exchange {
    let details = vec![Detail::new("namespace", namespace)];
    system_object(
        call,
        Written::of(created),
        ("pseudonym_domain", details),
        outcome,
    )
}

/// Returns the record of an administrator's write of the identifier domain
/// `system`, a creation when `created`, ended in `outcome`.
///
/// A `RESTful` create or update of a system object that names no patient; no
/// BALP pattern describes a domain, so the record claims no profile (no
/// specification governs this: our own design).
#[must_use]
pub fn domain_write(call: &Call, created: bool, system: &str, outcome: Outcome) -> Exchange {
    let details = vec![Detail::new("system", system)];
    system_object(
        call,
        Written::of(created),
        ("identifier_domain", details),
        outcome,
    )
}

/// Returns the record of an administrator's decision on the message `id` that
/// holds a recipient back, ended in `outcome`.
///
/// The `decision` is the kind of its steward action, and `reason` the one given.
/// A `RESTful` update of a system object that names no patient, since the
/// message is sealed and the administrator does not see whom it is about. No
/// BALP pattern describes it, so the record claims no profile (no specification
/// governs this: our own design).
#[must_use]
pub fn delivery_decision(
    call: &Call,
    id: uuid::Uuid,
    decision: &str,
    reason: Option<&str>,
    outcome: Outcome,
) -> Exchange {
    let mut details = vec![
        Detail::new("message", id.to_string()),
        Detail::new("decision", decision),
    ];
    details.extend(reason.map(|reason| Detail::new("reason", reason)));
    system_object(
        call,
        Written::Updated,
        ("waiting_message", details),
        outcome,
    )
}

/// What a request did to a system object.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Written {
    /// It was created.
    Created,
    /// It was changed.
    Updated,
    /// It was ended.
    Deleted,
    /// It was read.
    Read,
}

impl Written {
    /// The write of an administrator that creates the object when `created` and
    /// changes it else.
    const fn of(created: bool) -> Self {
        if created {
            Self::Created
        } else {
            Self::Updated
        }
    }
}

/// Returns the record of a `RESTful` write of the system object `name` that
/// `details` describe.
fn system_object(
    call: &Call,
    written: Written,
    (name, details): (&str, Vec<Detail>),
    outcome: Outcome,
) -> Exchange {
    let (subtype, code) = match written {
        Written::Created => (CREATE, "C"),
        Written::Updated => (UPDATE, "U"),
        Written::Deleted => (DELETE, "D"),
        Written::Read => (READ, "R"),
    };
    let (client, server) = match written {
        Written::Read => (DESTINATION_ROLE, SOURCE_ROLE),
        _ => (SOURCE_ROLE, DESTINATION_ROLE),
    };
    call.exchange(
        EventKind {
            profile: "",
            event_type: REST,
            subtypes: vec![subtype],
            action: code,
            client,
            server,
        },
        outcome,
        vec![Entity::Described(Described {
            what: None,
            kind: SYSTEM_OBJECT,
            role: None,
            name: Some(name.to_owned()),
            description: None,
            details,
            security_labels: Vec::new(),
        })],
    )
}

/// Returns the record of the reading of what goes with the record `record` when it is
/// erased. No specification governs it: our own design (#1352).
#[must_use]
pub fn erasure_preview(call: &Call, record: &str) -> Exchange {
    let details = vec![Detail::new("record", record)];
    system_object(call, Written::Read, ("erasure", details), Outcome::Success)
}

/// Returns the record of the erasure of records of a Source, which `details` name with
/// the act and the number of its line in the journal, so that it can be done again when
/// the journal is lost.
///
/// No field names the patient. No specification governs it: our own design (#1352).
#[must_use]
pub fn erasure(call: &Call, details: &[(&str, String)]) -> Exchange {
    let details = details
        .iter()
        .map(|(name, value)| Detail::new(*name, value.as_str()))
        .collect();
    system_object(
        call,
        Written::Deleted,
        ("erasure", details),
        Outcome::Success,
    )
}

/// What was decided on whose a PMIR subscription is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Owning<'a> {
    /// The client named claimed one with no client on record.
    Claimed(&'a str),
    /// An administrator gave it to a client.
    Assigned {
        /// The client.
        client: &'a str,
        /// The reason given.
        reason: &'a str,
    },
}

/// Returns the record of a decision on whose the PMIR subscription `id` is,
/// ended in `outcome`.
///
/// A `RESTful` update or delete of a system object that names no patient. PMIR
/// 1.6.0 §2:3.94.5.1 audits what a subscriber does and has no such decision, so
/// the record claims no profile (no specification governs this: our own design).
#[must_use]
pub fn subscription_decision(
    call: &Call,
    id: uuid::Uuid,
    decided: Owning<'_>,
    outcome: Outcome,
) -> Exchange {
    let (decision, client, reason) = match decided {
        Owning::Claimed(client) => ("claim", client, None),
        Owning::Assigned { client, reason } => ("assign", client, Some(reason)),
    };
    let mut details = vec![
        Detail::new("subscription", id.to_string()),
        Detail::new("decision", decision),
        Detail::new("client", client),
    ];
    details.extend(reason.map(|reason| Detail::new("reason", reason)));
    let object = ("subscription_client", details);
    system_object(call, Written::Updated, object, outcome)
}

/// Returns the record that an erased number is taken again, as `details` say, which name
/// the number and its line in the journal.
///
/// It claims no profile, as [`subscription_decision`]: no patient of the store has the
/// number.
#[must_use]
pub fn erased_number(call: &Call, details: &[(&'static str, String)]) -> Exchange {
    let details = details.iter();
    let details = details.map(|(name, value)| Detail::new(*name, value.as_str()));
    let object = ("erased-number", details.collect());
    system_object(call, Written::Updated, object, Outcome::Success)
}

/// Returns the record that the PMIR subscription `ended` ended, for `reason`, in the
/// commit that ends it or that ends the sending to it.
///
/// Each erasure a message of which waited is named by its act: `tells` when the message
/// goes out still, `not-told` when it does not and somebody has to tell the subscriber
/// (GDPR Art. 19). It claims no profile, as [`subscription_decision`].
#[must_use]
pub fn subscription_end(call: &Call, ended: &Ended, reason: &str) -> Exchange {
    let mut details = vec![
        Detail::new("subscription", ended.id.to_string()),
        Detail::new("decision", "end"),
        Detail::new("endpoint", address(&ended.endpoint)),
        Detail::new("reason", reason),
    ];
    let client = ended.client.as_deref();
    details.extend(client.map(|client| Detail::new("client", client)));
    let until = ended.until.as_deref();
    details.extend(until.map(|until| Detail::new("until", until)));
    let told = if until.is_some() { "tells" } else { "not-told" };
    let acts = ended.acts.iter();
    details.extend(acts.map(|act| Detail::new(told, act.to_string())));
    let object = ("subscription_client", details);
    system_object(call, Written::Deleted, object, Outcome::Success)
}
