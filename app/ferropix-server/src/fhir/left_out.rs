// SPDX-FileCopyrightText: Cadasto B.V.
// SPDX-License-Identifier: BUSL-1.1

//! What the FHIR face tells a Source of an identifier that does not find its
//! patient, and of a link it does not use, in the answer to ITI-104 and to ITI-93.
//!
//! PIXm 3.1.0 §2:3.104.4.1.4 leaves the answer to FHIR R4, and PMIR 1.6.0
//! §2:3.93.4.2.2 the outcome to `MessageHeader.response`: an issue of severity
//! `warning` beside the success is our own design ([`crate::feed::untaken`]).

use fhir_types::r4::patient::Patient;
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
            "an identifier of the subsumed patient is not given to the surviving record: a person has one of its domain, and the surviving patient has another or the message names two",
        ),
        Why::Dropped => (
            IssueType::BusinessRule,
            "this record no longer holds an identifier of a patient merged into it: the message does not list it; if it is the patient's, send the patient again with it",
        ),
    }
}

/// The issue type and the diagnostics of a link that [`unused_links`] names.
pub(super) const UNUSED_LINK: (IssueType, &str) = (
    IssueType::NotSupported,
    "the link is not stored and merges nothing: two patients are merged by a link of type replaced-by on the one that is replaced",
);

/// Returns the place, from `0`, of each link of `patient` that is not of type
/// `replaced-by`.
pub(super) fn unused_links(patient: &Patient) -> impl Iterator<Item = usize> {
    // NOTE: PIXm 3.1.0 §2:3.104.4.2.2 and PMIR 1.6.0 §2:3.93.4.1.3 merge by `replaced-by` alone
    // and are silent on the other codes of FHIR R4 `link-type`: telling the Source is our own design.
    patient
        .link
        .iter()
        .enumerate()
        .filter(|(_, link)| link.r#type.value.as_deref() != Some("replaced-by"))
        .map(|(place, _)| place)
}
