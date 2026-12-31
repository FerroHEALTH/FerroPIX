// SPDX-FileCopyrightText: Cadasto B.V.
// SPDX-License-Identifier: MIT OR Apache-2.0

//! Why an ITI-83 exchange has no cross-reference to give.
//!
//! No error here carries a request URL or body, an identifier value, or text
//! the PIX Manager wrote (an `OperationOutcome`'s `diagnostics` or `details`, a
//! JSON parse snippet, a parameter name): the URL of a `GET` and the body of a
//! `POST` hold the source identifier, and the Manager's text may quote it.

use crate::outcome::Unreadable;

/// Why no identifier of a domain is the patient's current one.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
#[non_exhaustive]
pub enum Undecided {
    /// The answer holds several that it does not state as old.
    #[error("the answer holds {current} identifiers of the domain that are not old")]
    Several {
        /// How many.
        current: usize,
    },
    /// The answer states every one as old.
    #[error("the answer states each of the {old} identifiers of the domain as old")]
    OnlyOld {
        /// How many.
        old: usize,
    },
}

/// An argument the client refuses before anything is sent.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
#[non_exhaustive]
pub enum InvalidInput {
    /// An assigning authority or a target system is not an absolute URI.
    #[error("an assigning authority is not an absolute URI")]
    System,
    /// The source identifier value is empty.
    #[error("the source identifier value is empty")]
    EmptyValue,
    /// The PIX Manager's base URL is not an `http` or `https` URL without a
    /// query or a fragment.
    #[error("the PIX Manager base URL is not an http(s) URL without a query or a fragment")]
    Base,
}

manager_error! {
/// Why an ITI-83 exchange did not end in a cross-reference.
#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum PixmError {
    /// The PIX Manager answered a status the profile gives no meaning to for
    /// this request, with the issue types its `OperationOutcome` carried, if it
    /// sent one (§2:3.83.4.2.2).
    Rejected {}
    /// The PIX Manager does not recognise the source identifier's assigning
    /// authority: a `400` with a `code-invalid` issue (§2:3.83.4.2.2.3).
    #[error("the PIX Manager does not recognise the source identifier's assigning authority")]
    SourceDomainNotRecognized,
    /// The PIX Manager does not recognise one or more target systems: a `403`
    /// with a `code-invalid` issue (§2:3.83.4.2.2.4).
    #[error("the PIX Manager does not recognise a target system")]
    TargetDomainNotRecognized,
    /// The answer does not hold to ITI-83.
    #[error("the PIX Manager's answer does not hold to ITI-83")]
    Malformed(#[from] Malformation),
    /// The `Parameters` body of a `POST` could not be written, so nothing was
    /// sent.
    #[error("the request to the PIX Manager could not be written")]
    Unwritable(#[source] serde_json::Error),
    /// The audit recorder could not accept the exchange's audit record, so
    /// its answer is not used (feature `balp`, §2:3.83.5.1.1).
    #[cfg(feature = "balp")]
    #[error("the ITI-83 audit record could not be recorded")]
    Audit(#[source] ihe_atna::balp::AuditError),
}
}

/// How an answer departs from ITI-83 (§2:3.83.4.2.2.1, the
/// `$ihe-pix` `OperationDefinition`).
///
/// A parameter is named by its position in the answer's `parameter` list,
/// never by its name or its value.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[non_exhaustive]
pub enum Malformation {
    /// The answer is not a FHIR JSON resource.
    #[error(transparent)]
    Unreadable(#[from] Unreadable),
    /// The answer is a resource ITI-83 does not answer with.
    #[error("the answer is a resource ITI-83 does not answer with")]
    UnexpectedResource,
    /// A Bundle answer holds entries, which the profile's post-merge answer
    /// does not (§2:3.83.4.2.2.5).
    #[error("the Bundle answer holds entries")]
    BundleWithEntries,
    /// A parameter is neither `targetIdentifier` nor `targetId`.
    #[error("parameter {index} is not an output of $ihe-pix")]
    UnexpectedParameter {
        /// The parameter's position.
        index: usize,
    },
    /// A parameter carries a `resource` or nested `part`s.
    #[error("parameter {index} carries a resource or parts")]
    UnexpectedShape {
        /// The parameter's position.
        index: usize,
    },
    /// A `targetIdentifier` is not a `valueIdentifier`.
    #[error("parameter {index} is a targetIdentifier without a valueIdentifier")]
    NotAnIdentifier {
        /// The parameter's position.
        index: usize,
    },
    /// A `targetIdentifier` has no assigning authority (ITI TF-2 Appendix E.3).
    #[error("parameter {index} is an identifier without an assigning authority")]
    NoAssigningAuthority {
        /// The parameter's position.
        index: usize,
    },
    /// A `targetIdentifier` has no value.
    #[error("parameter {index} is an identifier without a value")]
    NoIdentifierValue {
        /// The parameter's position.
        index: usize,
    },
    /// A `targetIdentifier` states a `use` FHIR R4 does not define.
    #[error("parameter {index} is an identifier of a use FHIR R4 does not define")]
    UnknownUse {
        /// The parameter's position.
        index: usize,
    },
    /// A `targetIdentifier` belongs to a domain the request did not ask about
    /// (§2:3.83.4.1.2.2).
    #[error("parameter {index} is an identifier from a domain the request did not ask about")]
    UnaskedDomain {
        /// The parameter's position.
        index: usize,
    },
    /// A `targetIdentifier` is the source identifier itself, which "shall not
    /// be included in the returned Response" (§2:3.83.4.2.2.1).
    #[error("parameter {index} returns the source identifier")]
    SourceEchoed {
        /// The parameter's position.
        index: usize,
    },
    /// A `targetId` is not a `valueReference` with a `reference`.
    #[error("parameter {index} is a targetId without a reference")]
    NoReference {
        /// The parameter's position.
        index: usize,
    },
}
