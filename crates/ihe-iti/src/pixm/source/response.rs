// SPDX-FileCopyrightText: Cadasto B.V.
// SPDX-License-Identifier: MIT OR Apache-2.0

//! The ITI-104 responses, which the transaction takes from FHIR R4's
//! conditional update and delete (§2:3.104.4.1.4, §2:3.104.4.2.4,
//! §2:3.104.4.3.4).

use http::StatusCode;
use http::header::LOCATION;
use secrecy::SecretString;

use super::error::SourceError;
use super::{Fed, Receipt, Removed, Warning};
use crate::exchange;
use crate::outcome::{self, IssueType};
use crate::pixm::identifier::PatientReference;

/// The longest answer the client reads for its issues. An
/// `OperationOutcome` is a few kilobytes at most.
const LIMIT: usize = 1 << 16;

/// What the answer `response` to a conditional update means, whose Patient
/// carried `listed` identifiers.
pub(super) async fn update(response: reqwest::Response, listed: usize) -> Result<Fed, SourceError> {
    let status = response.status();
    // NOTE: FHIR R4 http.html §3.1.0.4, a successful update answers 200 OK, or 201
    // Created when the interaction created the resource.
    if status == StatusCode::CREATED {
        return Ok(Fed::Created(receipt(response, listed).await));
    }
    if status == StatusCode::OK {
        return Ok(Fed::Updated(receipt(response, listed).await));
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
async fn receipt(response: reqwest::Response, listed: usize) -> Receipt {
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
        .map(|answer| warnings(answer.media.as_deref(), &answer.body, listed));
    Receipt { location, warnings }
}

/// The issues of severity `warning` of an answer's `OperationOutcome`, none when
/// the body is not one.
fn warnings(media: Option<&str>, body: &[u8], listed: usize) -> Vec<Warning> {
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
            identifier: issue
                .expression
                .iter()
                .filter_map(|expression| expression.value.as_deref())
                .find_map(|expression| place(expression, listed)),
        })
        .collect()
}

/// The place `expression` names among the `listed` identifiers of the Patient
/// sent, `None` for any other expression, whose text may quote a value.
fn place(expression: &str, listed: usize) -> Option<usize> {
    expression
        .strip_prefix("Patient.identifier[")?
        .strip_suffix(']')?
        .parse()
        .ok()
        .filter(|place| *place < listed)
}

/// The error of a failure answer, read for its `OperationOutcome`'s issue
/// types; the status decides.
async fn refusal(response: reqwest::Response) -> SourceError {
    let status = response.status();
    let issues = match exchange::read(response, LIMIT, |_status| SourceError::Timeout).await {
        Ok(answer) => outcome::issues(answer.media.as_deref(), &answer.body),
        // NOTE: no specification governs this: our own design, the status decides a
        // failure, so a body too long or cut off leaves only its issues unread.
        Err(_unread) => Vec::new(),
    };
    if status == StatusCode::PRECONDITION_FAILED {
        return SourceError::NotSelective { issues };
    }
    SourceError::Rejected { status, issues }
}
