// SPDX-FileCopyrightText: Cadasto B.V.
// SPDX-License-Identifier: MIT OR Apache-2.0

//! The ITI-104 responses, which the transaction takes from FHIR R4's
//! conditional update and delete (§2:3.104.4.1.4, §2:3.104.4.2.4,
//! §2:3.104.4.3.4).

use fhir_types::r4::patient::Patient;
use http::StatusCode;
use http::header::LOCATION;
use secrecy::SecretString;

use super::error::SourceError;
use super::{Fed, Place, Receipt, Removed, Warning};
use crate::exchange;
use crate::outcome::{self, IssueType};
use crate::pixm::identifier::PatientReference;

/// The longest answer the client reads for its issues. An
/// `OperationOutcome` is a few kilobytes at most.
const LIMIT: usize = 1 << 16;

/// What the answer `response` to a conditional update of `patient` means.
pub(super) async fn update(
    response: reqwest::Response,
    patient: &Patient,
) -> Result<Fed, SourceError> {
    let status = response.status();
    // NOTE: FHIR R4 http.html §3.1.0.4, a successful update answers 200 OK, or 201
    // Created when the interaction created the resource.
    if status == StatusCode::CREATED {
        return Ok(Fed::Created(receipt(response, patient).await));
    }
    if status == StatusCode::OK {
        return Ok(Fed::Updated(receipt(response, patient).await));
    }
    Err(refusal(response).await)
}

/// What the answer `response` to a conditional delete means.
pub(super) async fn delete(response: reqwest::Response) -> Result<Removed, SourceError> {
    let status = response.status();
    // NOTE: FHIR R4 http.html §3.1.0.7, a delete, also of nothing, answers 200 OK or
    // 204 No Content, or 202 Accepted when the server does not commit to the outcome.
    if status == StatusCode::OK || status == StatusCode::NO_CONTENT {
        return Ok(Removed::Deleted);
    }
    if status == StatusCode::ACCEPTED {
        return Ok(Removed::Accepted);
    }
    Err(refusal(response).await)
}

/// The `Location` of a successful update, when the Manager names one, and the
/// warnings of its `OperationOutcome`.
async fn receipt(response: reqwest::Response, patient: &Patient) -> Receipt {
    let location = response
        .headers()
        .get(LOCATION)
        .and_then(|value| value.to_str().ok())
        .filter(|location| !location.is_empty())
        .map(|location| PatientReference::read(SecretString::from(location)));
    // NOTE: FHIR R4 http.html §3.1.0.4, the status says that the update is applied,
    // so an answer too long or cut off leaves only its warnings unread.
    let warnings = exchange::read(response, LIMIT, |_status| SourceError::Timeout)
        .await
        .ok()
        .map(|answer| warnings(answer.media.as_deref(), &answer.body, patient));
    Receipt { location, warnings }
}

/// The issues of severity `warning` of an answer's `OperationOutcome`, none when
/// the body is not one.
fn warnings(media: Option<&str>, body: &[u8], patient: &Patient) -> Vec<Warning> {
    let Some(outcome) = outcome::read(media, body) else {
        return Vec::new();
    };
    outcome
        .issue
        .iter()
        .filter(|issue| issue.severity.value.as_deref() == Some("warning"))
        .map(|issue| Warning {
            issue: issue
                .code
                .value
                .as_deref()
                .map_or(IssueType::Unrecognized, IssueType::from_code),
            place: issue
                .expression
                .iter()
                .filter_map(|expression| expression.value.as_deref())
                .find_map(|expression| place(expression, patient)),
        })
        .collect()
}

/// The identifier or the link of `patient` that `expression` names, `None` for
/// any other expression, whose text may quote a value.
fn place(expression: &str, patient: &Patient) -> Option<Place> {
    let (element, index) = expression
        .strip_prefix("Patient.")?
        .strip_suffix(']')?
        .split_once('[')?;
    let index: usize = index.parse().ok()?;
    match element {
        "identifier" if index < patient.identifier.len() => Some(Place::Identifier(index)),
        "link" if index < patient.link.len() => Some(Place::Link(index)),
        _ => None,
    }
}

/// The error of a failure answer, read for its `OperationOutcome`'s issue
/// types and codings; the status decides.
async fn refusal(response: reqwest::Response) -> SourceError {
    let status = response.status();
    let read = match exchange::read(response, LIMIT, |_status| SourceError::Timeout).await {
        Ok(answer) => outcome::read(answer.media.as_deref(), &answer.body),
        // NOTE: no specification governs this: our own design, the status decides a
        // failure, so a body too long or cut off leaves only its issues unread.
        Err(_unread) => None,
    };
    let issues = read.as_ref().map_or_else(Vec::new, outcome::of);
    if status == StatusCode::PRECONDITION_FAILED {
        return SourceError::NotSelective { issues };
    }
    SourceError::Rejected {
        status,
        issues,
        codings: read.as_ref().map_or_else(Vec::new, outcome::codings),
    }
}
