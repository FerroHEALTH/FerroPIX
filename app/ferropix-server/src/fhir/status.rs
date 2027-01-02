// SPDX-FileCopyrightText: Cadasto B.V.
// SPDX-License-Identifier: BUSL-1.1

//! The one status table of the FHIR face: every outcome a transaction
//! answers with an `OperationOutcome`, its HTTP status, the issue's
//! severity, its code and its diagnostics (`docs/architecture.md` §6).
//!
//! A case a profile names is answered as `ihe-iti` writes it, so every face
//! that meets the case answers the same code and issue; the cases no
//! profile names are FerroPIX's own and say so. The guard's `401` and `403`
//! live with the guard (`crate::auth::guard`). Every diagnostics text is
//! fixed: no identifier, value or name from the request reaches it. A feed
//! of a merged number names the merge beside it ([`crate::feed::undone`]).

use fhir_types::r4::operation_outcome::OperationOutcome;
use http::StatusCode;
use ihe_iti::outcome::IssueType;
use ihe_iti::pixm::refusal::{FEED_REFUSAL, FeedRefusal};
use ihe_iti::pixm::server::Refusal;
use ihe_iti::server::answer::{Answer, Severity};
use ihe_iti::server::format::FormatError;
use jiff::Timestamp;

use crate::audit::reserve::UNAUDITED;
use crate::feed::erase::trace::ERASED;
use crate::feed::unclear::Unclear;

/// What a Source is told of a gender that is none, by ITI-104 and ITI-93 alike.
pub(super) const NO_GENDER: &str =
    "nothing of the patient is stored: Patient.gender is none of male, female, other and unknown";

/// What a Consumer is told of a number that is being handed on.
const HANDED_ON: &str = "sourceIdentifier is passing from one patient to another and its last day is not over everywhere: ask again at the time of Retry-After";

/// One row of the table.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum Case {
    /// ITI-83: the domain is known and the identifier is not, or was
    /// removed (PIXm 3.1.0 §2:3.83.4.2.2.2, §2:3.104.4.3.3).
    SourceIdentifierNotFound,
    /// ITI-83: the source domain is unknown or retired (§2:3.83.4.2.2.3).
    SourceDomainNotRecognized,
    /// ITI-83: a target domain is unknown or retired (§2:3.83.4.2.2.4).
    TargetDomainNotRecognized,
    /// ITI-83: the identifier has no record of its own and the records that
    /// carry it are in more than one person (#167). No profile names it:
    /// our own design.
    SourceIdentifierAmbiguous,
    /// ITI-83: the identifier is being handed on to another person, who alone has it from this
    /// moment on (#1480). No profile names it: our own design.
    SourceIdentifierHandedOn(Timestamp),
    /// ITI-104: an Add or Revise Patient message created the record
    /// (FHIR R4 http.html §3.1.0.4, `201`).
    FeedCreated,
    /// ITI-104: an Add or Revise Patient message revised the record, or a
    /// Resolve Duplicate Patient message subsumed it (§3.1.0.4, `200`).
    FeedUpdated,
    /// ITI-104: a Remove Patient message removed the identifier
    /// (§3.1.0.7, `200`).
    FeedRemoved,
    /// ITI-104: a Remove Patient message named an identifier the
    /// cross-reference does not hold, which FHIR R4 answers as a delete of a
    /// resource that does not exist (§3.1.0.7, `200`).
    FeedNothingToRemove,
    /// ITI-104: the condition names a domain the Manager does not know or
    /// retired. No profile names it: our own design, after ITI-83's
    /// §2:3.83.4.2.2.3.
    FeedDomainNotRecognized,
    /// ITI-104: an identifier's value is refused by its domain's rule, a
    /// server business rule (FHIR R4 http.html §3.1.0.4.2, `422`).
    FeedIdentifierRefused,
    /// ITI-104: the Patient states a gender outside `administrative-gender`,
    /// which FHIR R4 binds `Patient.gender` to (`422`, §3.1.0.4.2).
    FeedGenderRefused,
    /// ITI-104: the condition names an identifier the Source subsumed,
    /// which takes no new version (§2:3.104.4.2.3; `422`, §3.1.0.4.2).
    FeedSubsumed,
    /// ITI-104: the condition names an identifier whose record was erased, which
    /// takes no version (GDPR Art. 17(1), our own design; `422`, §3.1.0.4.2).
    FeedErased,
    /// ITI-104: the surviving identifier of a Resolve Duplicate Patient
    /// message names no active record of the domain (§2:3.104.4.2.3;
    /// `422`, §3.1.0.4.2).
    FeedSurvivorNotFound,
    /// ITI-104: the identifier is or was another patient's, and the message does not say
    /// which of the two it means (`422`, FHIR R4 http.html §3.1.0.4.2). Our own design.
    FeedHolderUnclear(Unclear),
    /// Any route: no FHIR encoding the request accepts can be written
    /// (PDQm 3.2.0 §2:3.78.4.1.3, Case 5, the answer every face shares).
    NotAcceptable,
    /// Any route with a body: the body is neither FHIR JSON nor FHIR XML
    /// (FHIR R4 http.html §3.1.0.1.9, `415`).
    UnsupportedMediaType,
    /// Any route with a body: the body exceeds `[server] body_limit`.
    /// Our own design.
    PayloadTooLarge,
    /// Any route: the cross-reference store could not be read or written.
    /// Our own design.
    StoreUnavailable,
    /// ITI-104: concurrent feeds moved the persons this one joins on every
    /// attempt. Our own design.
    Contention,
    /// Any audited route: the record could not be stored, so nothing was
    /// answered or changed. Our own design (`crate::audit`).
    Unaudited,
    /// ITI-93: the message holds more changes than one transaction applies
    /// (`crate::fhir::registry::MAX_CHANGES`). Our own design.
    MessageTooLarge,
    /// Any route: a fault of the server itself. Our own design.
    Internal,
}

impl Case {
    /// Every row, in the order of the table.
    pub const ALL: [Self; 38] = [
        Self::SourceIdentifierNotFound,
        Self::SourceDomainNotRecognized,
        Self::TargetDomainNotRecognized,
        Self::SourceIdentifierAmbiguous,
        Self::SourceIdentifierHandedOn(Timestamp::UNIX_EPOCH),
        Self::FeedCreated,
        Self::FeedUpdated,
        Self::FeedRemoved,
        Self::FeedNothingToRemove,
        Self::FeedDomainNotRecognized,
        Self::FeedIdentifierRefused,
        Self::FeedGenderRefused,
        Self::FeedSubsumed,
        Self::FeedErased,
        Self::FeedSurvivorNotFound,
        Self::FeedHolderUnclear(Unclear::Another),
        Self::FeedHolderUnclear(Unclear::Person),
        Self::FeedHolderUnclear(Unclear::Death),
        Self::FeedHolderUnclear(Unclear::Lives),
        Self::FeedHolderUnclear(Unclear::DeathRefused),
        Self::FeedHolderUnclear(Unclear::Said),
        Self::FeedHolderUnclear(Unclear::Lifted),
        Self::FeedHolderUnclear(Unclear::SaidLifted),
        Self::FeedHolderUnclear(Unclear::Past),
        Self::FeedHolderUnclear(Unclear::Whose),
        Self::FeedHolderUnclear(Unclear::Returned),
        Self::FeedHolderUnclear(Unclear::Early),
        Self::FeedHolderUnclear(Unclear::Renewed),
        Self::FeedHolderUnclear(Unclear::Removal),
        Self::FeedHolderUnclear(Unclear::Merge),
        Self::NotAcceptable,
        Self::UnsupportedMediaType,
        Self::PayloadTooLarge,
        Self::StoreUnavailable,
        Self::Contention,
        Self::Unaudited,
        Self::MessageTooLarge,
        Self::Internal,
    ];

    /// Returns why a feed is refused with a `422`, `None` for every other case.
    #[must_use]
    pub const fn refusal(self) -> Option<FeedRefusal> {
        Some(match self {
            Self::FeedIdentifierRefused => FeedRefusal::IdentifierRefused,
            Self::FeedGenderRefused => FeedRefusal::GenderInvalid,
            Self::FeedSubsumed => FeedRefusal::IdentifierMerged,
            Self::FeedErased => FeedRefusal::IdentifierErased,
            Self::FeedSurvivorNotFound => FeedRefusal::SurvivorNotFound,
            Self::FeedHolderUnclear(why) => why.refusal(),
            _ => return None,
        })
    }

    /// Returns the moment from which the same request may be answered, for the `Retry-After` of
    /// the answer, `None` when the time alone changes nothing.
    #[must_use]
    pub const fn again_at(self) -> Option<Timestamp> {
        match self {
            Self::SourceIdentifierHandedOn(moment) => Some(moment),
            _ => None,
        }
    }

    /// Returns the answer of this case: its status and its
    /// `OperationOutcome`, with the code of a refused feed.
    // NOTE: FHIR R4 OperationOutcome.issue.details: "Additional details about the error", as
    // coded text; no specification governs the codes, our own design (#1453).
    #[must_use]
    pub fn answer(self) -> Answer<OperationOutcome> {
        match self.refusal() {
            Some(refusal) => self.said().coded(FEED_REFUSAL, refusal.code()),
            None => self.said(),
        }
    }

    /// Returns the answer of this case in its text alone.
    fn said(self) -> Answer<OperationOutcome> {
        let error =
            |status, code, diagnostics| Answer::outcome(status, Severity::Error, code, diagnostics);
        // A feed that breaks a rule of this server (FHIR R4 http.html §3.1.0.4.2).
        let refused = |text| {
            error(
                StatusCode::UNPROCESSABLE_ENTITY,
                IssueType::BusinessRule,
                text,
            )
        };
        let information = |status, diagnostics| {
            Answer::outcome(
                status,
                Severity::Information,
                IssueType::Informational,
                diagnostics,
            )
        };
        match self {
            Self::SourceIdentifierNotFound => Refusal::SourceIdentifierNotFound.answer(),
            Self::SourceDomainNotRecognized => Refusal::SourceDomainNotRecognized.answer(),
            Self::TargetDomainNotRecognized => Refusal::TargetDomainNotRecognized.answer(),
            Self::SourceIdentifierAmbiguous => error(
                StatusCode::CONFLICT,
                IssueType::MultipleMatches,
                "sourceIdentifier is cross-referenced to more than one patient pending review",
            ),
            // NOTE: FHIR R4 issue-type `transient`: "The system receiving the message may be able
            // to resubmit the same content once an underlying issue is resolved."
            Self::SourceIdentifierHandedOn(_) => {
                error(StatusCode::CONFLICT, IssueType::Transient, HANDED_ON)
            }
            Self::FeedCreated => information(
                StatusCode::CREATED,
                "the identifier is added to the cross-reference",
            ),
            Self::FeedUpdated => information(
                StatusCode::OK,
                "the identifier's record in the cross-reference is revised",
            ),
            Self::FeedRemoved => information(
                StatusCode::OK,
                "the identifier is removed from the cross-reference",
            ),
            Self::FeedNothingToRemove => information(
                StatusCode::OK,
                "the cross-reference holds no such identifier",
            ),
            Self::FeedDomainNotRecognized => error(
                StatusCode::BAD_REQUEST,
                IssueType::CodeInvalid,
                "identifier Assigning Authority not found",
            ),
            Self::FeedIdentifierRefused => {
                refused("an identifier's value is refused by the rule of its domain")
            }
            Self::FeedGenderRefused => error(
                StatusCode::UNPROCESSABLE_ENTITY,
                IssueType::CodeInvalid,
                NO_GENDER,
            ),
            Self::FeedSubsumed => {
                refused("the identifier was subsumed by a resolved duplicate and takes no revision")
            }
            Self::FeedErased => refused(ERASED),
            Self::FeedSurvivorNotFound => {
                refused("the surviving identifier names no active record of the domain")
            }
            Self::FeedHolderUnclear(why) => refused(why.in_fhir()),
            Self::NotAcceptable => FormatError::NotAcceptable.refusal(),
            Self::UnsupportedMediaType => FormatError::UnsupportedMediaType.refusal(),
            Self::PayloadTooLarge => error(
                StatusCode::PAYLOAD_TOO_LARGE,
                IssueType::TooCostly,
                "the request body is larger than this server accepts",
            ),
            Self::StoreUnavailable => error(
                StatusCode::SERVICE_UNAVAILABLE,
                IssueType::Transient,
                "the cross-reference store could not be reached; send the request again",
            ),
            Self::Contention => error(
                StatusCode::SERVICE_UNAVAILABLE,
                IssueType::Transient,
                "concurrent feeds changed the persons this feed joins; send it again",
            ),
            Self::Unaudited => error(
                StatusCode::SERVICE_UNAVAILABLE,
                IssueType::Transient,
                UNAUDITED,
            ),
            Self::MessageTooLarge => error(
                StatusCode::PAYLOAD_TOO_LARGE,
                IssueType::TooCostly,
                "the message holds more changes than this server applies in one transaction",
            ),
            Self::Internal => error(
                StatusCode::INTERNAL_SERVER_ERROR,
                IssueType::Exception,
                "the server could not complete the request",
            ),
        }
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;

    use fhir_types::r4::primitives::Uri;
    use http::StatusCode;
    use ihe_iti::outcome::IssueType;
    use ihe_iti::pixm::refusal::{FEED_REFUSAL, FeedRefusal};
    use jiff::Timestamp;

    use super::Case;
    use crate::feed::unclear::Unclear;

    /// Each row as the cited section has it: status, severity, issue code
    /// and diagnostics.
    const TABLE: [(Case, StatusCode, &str, IssueType, &str); 37] = [
        // PIXm 3.1.0 §2:3.83.4.2.2.2
        (
            Case::SourceIdentifierNotFound,
            StatusCode::NOT_FOUND,
            "error",
            IssueType::NotFound,
            "sourceIdentifier Patient Identifier not found",
        ),
        // §2:3.83.4.2.2.3
        (
            Case::SourceDomainNotRecognized,
            StatusCode::BAD_REQUEST,
            "error",
            IssueType::CodeInvalid,
            "sourceIdentifier Assigning Authority not found",
        ),
        // §2:3.83.4.2.2.4
        (
            Case::TargetDomainNotRecognized,
            StatusCode::FORBIDDEN,
            "error",
            IssueType::CodeInvalid,
            "targetSystem not found",
        ),
        (
            Case::SourceIdentifierAmbiguous,
            StatusCode::CONFLICT,
            "error",
            IssueType::MultipleMatches,
            "sourceIdentifier is cross-referenced to more than one patient pending review",
        ),
        (
            Case::SourceIdentifierHandedOn(Timestamp::UNIX_EPOCH),
            StatusCode::CONFLICT,
            "error",
            IssueType::Transient,
            "sourceIdentifier is passing from one patient to another and its last day is not over everywhere: ask again at the time of Retry-After",
        ),
        // FHIR R4 http.html §3.1.0.4
        (
            Case::FeedCreated,
            StatusCode::CREATED,
            "information",
            IssueType::Informational,
            "the identifier is added to the cross-reference",
        ),
        (
            Case::FeedUpdated,
            StatusCode::OK,
            "information",
            IssueType::Informational,
            "the identifier's record in the cross-reference is revised",
        ),
        // §3.1.0.7
        (
            Case::FeedRemoved,
            StatusCode::OK,
            "information",
            IssueType::Informational,
            "the identifier is removed from the cross-reference",
        ),
        (
            Case::FeedNothingToRemove,
            StatusCode::OK,
            "information",
            IssueType::Informational,
            "the cross-reference holds no such identifier",
        ),
        (
            Case::FeedDomainNotRecognized,
            StatusCode::BAD_REQUEST,
            "error",
            IssueType::CodeInvalid,
            "identifier Assigning Authority not found",
        ),
        // §3.1.0.4.2
        (
            Case::FeedIdentifierRefused,
            StatusCode::UNPROCESSABLE_ENTITY,
            "error",
            IssueType::BusinessRule,
            "an identifier's value is refused by the rule of its domain",
        ),
        (
            Case::FeedGenderRefused,
            StatusCode::UNPROCESSABLE_ENTITY,
            "error",
            IssueType::CodeInvalid,
            "nothing of the patient is stored: Patient.gender is none of male, female, other and unknown",
        ),
        (
            Case::FeedSubsumed,
            StatusCode::UNPROCESSABLE_ENTITY,
            "error",
            IssueType::BusinessRule,
            "the identifier was subsumed by a resolved duplicate and takes no revision",
        ),
        (
            Case::FeedErased,
            StatusCode::UNPROCESSABLE_ENTITY,
            "error",
            IssueType::BusinessRule,
            "the record of this identifier was erased, and the identifier is not taken again",
        ),
        (
            Case::FeedSurvivorNotFound,
            StatusCode::UNPROCESSABLE_ENTITY,
            "error",
            IssueType::BusinessRule,
            "the surviving identifier names no active record of the domain",
        ),
        (
            Case::FeedHolderUnclear(Unclear::Another),
            StatusCode::UNPROCESSABLE_ENTITY,
            "error",
            IssueType::BusinessRule,
            "nothing is stored: a patient with another given name and another birth date or sex has this identifier; the same patient: send the new name with the birth date and the sex as they were first, then the rest in a second message; mistyped: send the right identifier; another patient, to whom it passed on: send the one who has it first, unchanged with the end of Patient.identifier.period, then this one; registered under the name of another person: ask a data steward",
        ),
        (
            Case::FeedHolderUnclear(Unclear::Person),
            StatusCode::UNPROCESSABLE_ENTITY,
            "error",
            IssueType::BusinessRule,
            "not yet in the index, kept for a data steward: this identifier is of a patient who differs in two of given name, birth date and national number; do not send it again; another patient: send them under an identifier of their own; the same patient, and it cannot wait: send one change at a time, each in a message of its own",
        ),
        (
            Case::FeedHolderUnclear(Unclear::Death),
            StatusCode::UNPROCESSABLE_ENTITY,
            "error",
            IssueType::BusinessRule,
            "not yet in the index, kept for a data steward: the message says that the patient died, and the living one who has this identifier has another given name, birth date or national number; do not send it again; another patient: send them under an identifier of their own; the same patient, and it cannot wait: send the correction first, then the death, each in a message of its own",
        ),
        (
            Case::FeedHolderUnclear(Unclear::Lives),
            StatusCode::UNPROCESSABLE_ENTITY,
            "error",
            IssueType::BusinessRule,
            "not yet in the index, kept for a data steward: the message says that the patient lives, and a data steward kept the death that is stored for a national number; do not send it again; a change beside it that cannot wait: send it in a message that says nothing of the death",
        ),
        (
            Case::FeedHolderUnclear(Unclear::DeathRefused),
            StatusCode::UNPROCESSABLE_ENTITY,
            "error",
            IssueType::BusinessRule,
            "nothing is stored: the message says that the patient died, and the living one who has this identifier has another given name, birth date or national number; the same patient: send the correction first, then the death in a second message; mistyped: send the right identifier; another patient, to whom it passed on: send the one who has it first, unchanged with the end of Patient.identifier.period, then this one",
        ),
        (
            Case::FeedHolderUnclear(Unclear::Said),
            StatusCode::UNPROCESSABLE_ENTITY,
            "error",
            IssueType::BusinessRule,
            "nothing is stored: a data steward said that this is another patient than the one who has this identifier; send them under an identifier of their own; is it the same patient after all: ask the data steward",
        ),
        (
            Case::FeedHolderUnclear(Unclear::Lifted),
            StatusCode::UNPROCESSABLE_ENTITY,
            "error",
            IssueType::BusinessRule,
            "not yet in the index, kept for a data steward: the last day of this identifier was taken back, so it can be the next patient's, and the patient who has it differs in name, birth date or sex; do not send it again; another patient: send the one who has it first, unchanged with the end of Patient.identifier.period, then this one; the same patient, and it cannot wait: send them unchanged first, with a Patient.identifier.period that includes today and states the first day, then the change with that same period",
        ),
        (
            Case::FeedHolderUnclear(Unclear::SaidLifted),
            StatusCode::UNPROCESSABLE_ENTITY,
            "error",
            IssueType::BusinessRule,
            "nothing is stored: a data steward said that this is another patient than the one who has this identifier; the identifier passed on: send the one who has it first, unchanged with the end of Patient.identifier.period, then this one; mistyped: send the right identifier; is it the same patient after all: ask the data steward",
        ),
        (
            Case::FeedHolderUnclear(Unclear::Past),
            StatusCode::UNPROCESSABLE_ENTITY,
            "error",
            IssueType::BusinessRule,
            "not yet in the index, kept for a data steward: this identifier was another patient's before or was removed once, and the message does not say whether it is about the patient who has it now; do not send it again unless the data steward asks for it: the steward says whether it is of that patient, of the next one or of neither",
        ),
        (
            Case::FeedHolderUnclear(Unclear::Whose),
            StatusCode::UNPROCESSABLE_ENTITY,
            "error",
            IssueType::BusinessRule,
            "nothing is stored: this identifier was another patient's before or was removed once, and the message does not say whose it is; the patient it is stored for now: send them unchanged first, with a Patient.identifier.period that includes today and states the first day, then the change of that same person with that same period; a former patient: send the period that was sent before; the next patient: send the one it is stored for now first, unchanged with the end of the period, then this one",
        ),
        (
            Case::FeedHolderUnclear(Unclear::Returned),
            StatusCode::UNPROCESSABLE_ENTITY,
            "error",
            IssueType::BusinessRule,
            "nothing is stored: this patient had the identifier before, and another patient has it now; if it is this patient's again, or was never the other one's, send the other patient first with the end of Patient.identifier.period, then this one",
        ),
        (
            Case::FeedHolderUnclear(Unclear::Early),
            StatusCode::UNPROCESSABLE_ENTITY,
            "error",
            IssueType::BusinessRule,
            "nothing is stored: another patient has this identifier, and its period for this one has not begun; send that patient with the end of the period, and this one on the first day or later",
        ),
        (
            Case::FeedHolderUnclear(Unclear::Renewed),
            StatusCode::UNPROCESSABLE_ENTITY,
            "error",
            IssueType::BusinessRule,
            "nothing is stored: the patient who has this identifier was sent with another first day of it, and differs in name, birth date or sex; the same patient: send them as they were with the new Patient.identifier.period first, then the change; another patient: send the one who has it first with the end of the period, then this one",
        ),
        (
            Case::FeedHolderUnclear(Unclear::Removal),
            StatusCode::UNPROCESSABLE_ENTITY,
            "error",
            IssueType::BusinessRule,
            "nothing is removed: two patients had this identifier, or a message about it waits for a data steward, and a removal does not say whose it is; ask the data steward first when a message waits; or else send the patient with the end of Patient.identifier.period instead",
        ),
        (
            Case::FeedHolderUnclear(Unclear::Merge),
            StatusCode::UNPROCESSABLE_ENTITY,
            "error",
            IssueType::BusinessRule,
            "nothing is merged: one identifier may be over or had another patient, and the two patients differ in name, birth date or sex; send the patient under the surviving identifier, then the merge again, or let a steward join them",
        ),
        // PDQm 3.2.0 §2:3.78.4.1.3, Case 5
        (
            Case::NotAcceptable,
            StatusCode::NOT_ACCEPTABLE,
            "error",
            IssueType::NotSupported,
            "the requested response format is not supported",
        ),
        // FHIR R4 http.html §3.1.0.1.9
        (
            Case::UnsupportedMediaType,
            StatusCode::UNSUPPORTED_MEDIA_TYPE,
            "error",
            IssueType::NotSupported,
            "the request body is neither FHIR JSON nor FHIR XML",
        ),
        (
            Case::PayloadTooLarge,
            StatusCode::PAYLOAD_TOO_LARGE,
            "error",
            IssueType::TooCostly,
            "the request body is larger than this server accepts",
        ),
        (
            Case::StoreUnavailable,
            StatusCode::SERVICE_UNAVAILABLE,
            "error",
            IssueType::Transient,
            "the cross-reference store could not be reached; send the request again",
        ),
        (
            Case::Contention,
            StatusCode::SERVICE_UNAVAILABLE,
            "error",
            IssueType::Transient,
            "concurrent feeds changed the persons this feed joins; send it again",
        ),
        (
            Case::Unaudited,
            StatusCode::SERVICE_UNAVAILABLE,
            "error",
            IssueType::Transient,
            "the audit record of this request could not be stored, so the request was not processed",
        ),
        (
            Case::MessageTooLarge,
            StatusCode::PAYLOAD_TOO_LARGE,
            "error",
            IssueType::TooCostly,
            "the message holds more changes than this server applies in one transaction",
        ),
        (
            Case::Internal,
            StatusCode::INTERNAL_SERVER_ERROR,
            "error",
            IssueType::Exception,
            "the server could not complete the request",
        ),
    ];

    #[test]
    fn every_row_answers_its_status_severity_code_and_diagnostics() {
        assert_eq!(
            Case::ALL.to_vec(),
            TABLE.iter().map(|row| row.0).collect::<Vec<_>>(),
            "the test holds every row once"
        );
        for (case, status, severity, code, diagnostics) in TABLE {
            let answer = case.answer();
            assert_eq!(status, answer.status(), "{case:?}");
            assert_eq!(code, answer.issue_type(), "{case:?}");
            let issue = answer.resource().issue.first().expect("one issue");
            assert_eq!(Some(severity), issue.severity.value.as_deref(), "{case:?}");
            assert_eq!(
                Some(diagnostics),
                issue.diagnostics.as_ref().and_then(|d| d.value.as_deref()),
                "{case:?}"
            );
            assert_eq!(1, answer.resource().issue.len(), "{case:?}");
        }
    }

    #[test]
    fn each_422_of_a_feed_has_a_code_and_no_other_answer_has_one() {
        let mut codes = Vec::new();
        for case in Case::ALL {
            let answer = case.answer();
            let issue = answer.resource().issue.first().expect("one issue");
            let Some(details) = &issue.details else {
                assert_ne!(
                    StatusCode::UNPROCESSABLE_ENTITY,
                    answer.status(),
                    "{case:?}"
                );
                continue;
            };
            assert_eq!(
                StatusCode::UNPROCESSABLE_ENTITY,
                answer.status(),
                "{case:?}"
            );
            assert!(details.text.is_none(), "{case:?}");
            let [coding] = details.coding.as_slice() else {
                panic!("one coding: {case:?}");
            };
            let value = |uri: &Option<Uri>| uri.as_ref().and_then(|uri| uri.value.clone());
            assert_eq!(Some(FEED_REFUSAL), value(&coding.system).as_deref());
            codes.extend(coding.code.as_ref().and_then(|code| code.value.clone()));
        }
        let written: BTreeSet<&str> = codes.iter().map(String::as_str).collect();
        let all = FeedRefusal::ALL.iter().map(|refusal| refusal.code());
        assert_eq!(all.collect::<BTreeSet<_>>(), written, "each is written");
    }
}
