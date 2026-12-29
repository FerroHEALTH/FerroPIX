// SPDX-FileCopyrightText: Cadasto B.V.
// SPDX-License-Identifier: BUSL-1.1

//! What the FHIR face tells a Source of an identifier that does not find its
//! patient, in the answer to ITI-104 and to ITI-93.
//!
//! PIXm 3.1.0 §2:3.104.4.1.4 leaves the answer to FHIR R4, and PMIR 1.6.0
//! §2:3.93.4.2.2 the outcome to `MessageHeader.response`: an issue of severity
//! `warning` beside the success is our own design ([`crate::feed::untaken`]).

use ihe_iti::outcome::IssueType;

use crate::feed::untaken::Why;

/// Returns the issue type and the diagnostics of `why`, which quote nothing.
pub(super) const fn words(why: Why) -> (IssueType, &'static str) {
    match why {
        Why::Unnamed => (
            IssueType::Required,
            "the identifier is not stored: it has no system or no value",
        ),
        Why::UnknownDomain => (
            IssueType::CodeInvalid,
            "the identifier is not stored: its system names no domain in use here",
        ),
        Why::NotFed => (
            IssueType::BusinessRule,
            "the patient is not found by this identifier unless it was fed or merged on its own: a message feeds one identifier of the Source's domain",
        ),
        Why::Over => (
            IssueType::BusinessRule,
            "the identifier is not stored: its use is old or its period is over",
        ),
        Why::Declined => (
            IssueType::BusinessRule,
            "the surviving patient is not found by an identifier the subsumed patient had: a person has one of its domain, and the surviving patient has another or the message names two",
        ),
        Why::Dropped => (
            IssueType::BusinessRule,
            "the patient is no longer found by an identifier of a patient merged into it: the message does not list it; if it is the patient's, send the patient again with it",
        ),
    }
}
