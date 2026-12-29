// SPDX-FileCopyrightText: Cadasto B.V.
// SPDX-License-Identifier: MIT OR Apache-2.0

//! ITI-93 as the Patient Identity Registry receives it: the feed message
//! read with its Patients, and the response written (§2:3.93.4.1.2,
//! §2:3.93.4.2.2).

use std::fmt;

use fhir_types::r4::bundle::Bundle;
use fhir_types::r4::message_header::MessageHeaderResponse;
use fhir_types::r4::operation_outcome::{OperationOutcome, OperationOutcomeIssue};
use fhir_types::r4::patient::Patient;
use fhir_types::r4::reference::Reference;
use fhir_types::r4::resource::Resource;
use http::StatusCode;

use super::super::error::FeedError;
use super::super::message;
use crate::outcome::IssueType;
use crate::server::answer::Answer;
use crate::server::format::{BodyError, Format};

/// The local id of the `OperationOutcome` a refusing response contains.
const OUTCOME_ID: &str = "outcome";

/// One change of a feed message, with the Patient it carries.
///
/// `Debug` shows the kind of change, never a Patient.
#[derive(Clone)]
#[non_exhaustive]
pub enum Change {
    /// A create (`POST`): the Patient to create in the master domain.
    Create(Box<Patient>),
    /// An update (`PUT`) with no `replaced-by` link: the Patient as it now
    /// stands.
    Update(Box<Patient>),
    /// A delete (`DELETE`): the id the `request.url` names, and the Patient
    /// when the entry carries it.
    Delete {
        /// The id of the deleted Patient.
        id: String,
        /// The Patient, when the entry carries it.
        patient: Option<Box<Patient>>,
    },
    /// A merge: the deprecated Patient, `active` false with one
    /// `replaced-by` link (§2:3.93.4.1.2.4), and the reference to the
    /// surviving Patient that link names.
    Merge {
        /// The deprecated Patient.
        deprecated: Box<Patient>,
        /// The reference to the surviving Patient, as written.
        surviving: String,
    },
}

impl fmt::Debug for Change {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Create(_) => "Create",
            Self::Update(_) => "Update",
            Self::Delete { .. } => "Delete",
            Self::Merge { .. } => "Merge",
        })
    }
}

impl From<message::Change> for Change {
    fn from(change: message::Change) -> Self {
        match change {
            message::Change::Created(patient) => Self::Create(patient),
            message::Change::Updated(patient) => Self::Update(patient),
            message::Change::Deleted { id, patient } => Self::Delete { id, patient },
            message::Change::Merged {
                deprecated,
                surviving,
            } => Self::Merge {
                deprecated,
                surviving,
            },
        }
    }
}

/// One ITI-93 feed message, read and held to the PMIR profiles.
#[derive(Debug, Clone)]
pub struct FeedMessage {
    id: String,
    source: String,
    changes: Vec<Change>,
}

impl FeedMessage {
    /// Reads the feed message `body`, in `format`.
    ///
    /// The message is a `Bundle` of type `message` with exactly two entries:
    /// a `MessageHeader` whose event is `urn:ihe:iti:pmir:2019:patient-feed`,
    /// with a destination and one focus on the second entry, and a `history`
    /// Bundle of unique, successful Patient creates, updates, merges and
    /// deletes (§2:3.93.4.1.2.1 to §2:3.93.4.1.2.3). A Patient with a
    /// `replaced-by` link is a merge, sent as an update, and holds to the
    /// merged Patient profile (§2:3.93.4.1.2.4).
    ///
    /// # Errors
    /// A [`ReadError`] for a body that is no FHIR resource in `format`, or a
    /// message that departs from any of those rules; its
    /// [`refusal`](ReadError::refusal) is the answer to send.
    pub fn read(format: Format, body: &[u8]) -> Result<Self, ReadError> {
        let object = format.decode(body).map_err(ReadError::Body)?;
        let read = message::read_bundle(&object).map_err(ReadError::Message)?;
        Ok(Self {
            id: read.id,
            source: read.source,
            changes: read.changes.into_iter().map(Change::from).collect(),
        })
    }

    /// The `MessageHeader.id`, which the response names.
    #[must_use]
    pub fn id(&self) -> &str {
        &self.id
    }

    /// The `MessageHeader.source.endpoint` of the Source that sent it.
    #[must_use]
    pub fn source(&self) -> &str {
        &self.source
    }

    /// The changes, in the order of the history Bundle.
    #[must_use]
    pub fn changes(&self) -> &[Change] {
        &self.changes
    }
}

/// Why a feed message is refused.
///
/// No variant carries text from the body.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[non_exhaustive]
pub enum ReadError {
    /// The body is no FHIR R4 resource in the format it was sent in.
    #[error(transparent)]
    Body(BodyError),
    /// The message departs from the PMIR profiles.
    #[error(transparent)]
    Message(FeedError),
}

impl ReadError {
    /// The answer that refuses the message: `400` with an `OperationOutcome`
    /// naming the rule it broke (FHIR R4 messaging.html, the response to a
    /// message that cannot be processed).
    #[must_use]
    pub fn refusal(&self) -> Answer<OperationOutcome> {
        let code = match self {
            Self::Body(_) => IssueType::Structure,
            Self::Message(error) => error.issue(),
        };
        Answer::refusal(code, self)
    }
}

/// What the Registry did with one change of a message.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum Applied {
    /// The change was applied.
    Applied,
    /// The change was refused: an unmerge is `405` (§2:3.93.4.1.3), and
    /// another refusal names its own status and issue type.
    Refused {
        /// The status the refusal correlates with the entry.
        status: StatusCode,
        /// The issue type of the refusal.
        issue: IssueType,
        /// The Registry's own words; they never quote the message.
        diagnostics: &'static str,
    },
}

/// What the Registry did not keep of a change it applied, which the response
/// tells its Source.
///
/// PMIR has no rule for it. FHIR R4 `MessageHeader.response.details` holds "full
/// details of any issues found in the message", and asks for an error code only
/// when an issue is an error.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Warning {
    /// The change, by its place in [`FeedMessage::changes`].
    pub change: usize,
    /// The identifier it is about, by its place in the `identifier` of the
    /// change's Patient, `None` when it is about no one of them.
    pub identifier: Option<usize>,
    /// The issue type of the warning.
    pub issue: IssueType,
    /// The Registry's own words; they never quote the message.
    pub diagnostics: &'static str,
}

/// A `Patient.link` the Registry did not keep of a change it applied, which the
/// response tells its Source as a [`Warning`] tells an identifier.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub struct LinkWarning {
    /// The change, by its place in [`FeedMessage::changes`].
    pub change: usize,
    /// The link, by its place in the `link` of the change's Patient.
    pub link: usize,
    /// The issue type of the warning.
    pub issue: IssueType,
    /// The Registry's own words; they never quote the message.
    pub diagnostics: &'static str,
}

impl LinkWarning {
    /// Returns the warning of `issue` about the link at `link` of the change at
    /// `change`, both counted from `0`.
    #[must_use]
    pub const fn new(
        change: usize,
        link: usize,
        issue: IssueType,
        diagnostics: &'static str,
    ) -> Self {
        Self {
            change,
            link,
            issue,
            diagnostics,
        }
    }
}

/// The response to `message` from the Registry at `registry`, with
/// `response_id` its own `MessageHeader.id` and `applied` what became of each
/// change, in the order of [`FeedMessage::changes`] (§2:3.93.4.2.2).
///
/// The response is a `Bundle` of type `message` with one `MessageHeader`
/// that holds to the PMIR response profile: the feed response event, no
/// destination, the response naming the message (§2:3.93.4.2.2). When every
/// change was applied its code is `ok`. When one was refused it is
/// `fatal-error`, and its `details` name a contained `OperationOutcome` with
/// one issue per refused change whose `expression` is the change's history
/// entry and whose `diagnostics` carry the correlated status.
#[must_use]
pub fn response(
    message: &FeedMessage,
    response_id: &str,
    registry: &str,
    applied: &[Applied],
) -> Answer<Bundle> {
    answered(
        message,
        response_id,
        registry,
        refusals(applied),
        Vec::new(),
    )
}

/// The response [`response`] writes, with `warnings` of the changes that were
/// applied.
///
/// Each is an issue of severity `warning` in the contained `OperationOutcome`,
/// whose `expression` is the identifier, or the Patient of the change's history
/// entry. A warning leaves the code as it is: `ok` when every change was
/// applied.
#[must_use]
pub fn response_with_warnings(
    message: &FeedMessage,
    response_id: &str,
    registry: &str,
    applied: &[Applied],
    warnings: &[Warning],
) -> Answer<Bundle> {
    let warnings = warnings.iter().map(identifier_issue).collect();
    answered(message, response_id, registry, refusals(applied), warnings)
}

/// The response [`response_with_warnings`] writes, with `links`, those the
/// Registry did not keep of the changes that were applied.
///
/// Each is an issue of severity `warning` whose `expression` is the link, after
/// those of `warnings`.
#[must_use]
pub fn response_with_link_warnings(
    message: &FeedMessage,
    response_id: &str,
    registry: &str,
    applied: &[Applied],
    warnings: &[Warning],
    links: &[LinkWarning],
) -> Answer<Bundle> {
    let links = links.iter().map(|link| {
        let place = format!("{}.resource.link[{}]", entry(link.change), link.link);
        warning_issue(link.issue, link.diagnostics, place)
    });
    let warnings = warnings.iter().map(identifier_issue).chain(links).collect();
    answered(message, response_id, registry, refusals(applied), warnings)
}

/// The issue of `warning`, on its identifier or on the Patient of its change.
fn identifier_issue(warning: &Warning) -> OperationOutcomeIssue {
    let patient = format!("{}.resource", entry(warning.change));
    let place = match warning.identifier {
        Some(place) => format!("{patient}.identifier[{place}]"),
        None => patient,
    };
    warning_issue(warning.issue, warning.diagnostics, place)
}

/// An issue of severity `warning` on what `expression` names.
fn warning_issue(issue: IssueType, diagnostics: &str, expression: String) -> OperationOutcomeIssue {
    OperationOutcomeIssue {
        severity: "warning".into(),
        code: issue.to_string().into(),
        diagnostics: Some(diagnostics.into()),
        expression: vec![expression.into()],
        ..OperationOutcomeIssue::default()
    }
}

/// The history entry of the change at `index`, as a `FHIRPath` expression.
fn entry(index: usize) -> String {
    format!("Bundle.entry[1].resource.entry[{index}]")
}

/// One issue per refused change of `applied`.
fn refusals(applied: &[Applied]) -> Vec<OperationOutcomeIssue> {
    applied
        .iter()
        .enumerate()
        .filter_map(|(index, outcome)| match outcome {
            Applied::Applied => None,
            Applied::Refused {
                status,
                issue,
                diagnostics,
            } => Some(OperationOutcomeIssue {
                severity: "error".into(),
                code: issue.to_string().into(),
                diagnostics: Some(format!("{}: {diagnostics}", status.as_u16()).into()),
                expression: vec![entry(index).into()],
                ..OperationOutcomeIssue::default()
            }),
        })
        .collect()
}

/// Writes the response, `fatal-error` when it holds `refusals`.
fn answered(
    message: &FeedMessage,
    response_id: &str,
    registry: &str,
    refusals: Vec<OperationOutcomeIssue>,
    warnings: Vec<OperationOutcomeIssue>,
) -> Answer<Bundle> {
    let code = if refusals.is_empty() {
        "ok"
    } else {
        "fatal-error"
    };
    let mut issues = refusals;
    issues.extend(warnings);
    // NOTE: PMIR §2:3.93.4.1.3 asks for a "correlated entry.response.code" of 405 but §2:3.93.4.2.2 allows one MessageHeader entry; FHIR R4 MessageHeader.response.details carries it.
    let (details, contained) = if issues.is_empty() {
        (None, Vec::new())
    } else {
        let outcome = OperationOutcome {
            id: Some(OUTCOME_ID.to_owned()),
            issue: issues,
            ..OperationOutcome::default()
        };
        (
            Some(Reference {
                reference: Some(format!("#{OUTCOME_ID}").as_str().into()),
                ..Reference::default()
            }),
            vec![Resource::OperationOutcome(Box::new(outcome))],
        )
    };
    let answered = MessageHeaderResponse {
        identifier: message.id.as_str().into(),
        code: code.into(),
        details,
        ..MessageHeaderResponse::default()
    };
    Answer::new(
        StatusCode::OK,
        message::response(response_id, registry, answered, contained),
    )
}
