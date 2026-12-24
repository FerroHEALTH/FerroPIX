// SPDX-FileCopyrightText: Cadasto B.V.
// SPDX-License-Identifier: MIT OR Apache-2.0

//! Why an ITI-78 exchange has no result set to give.
//!
//! No error here carries a demographic value, a request URL or body, a page
//! link, or text the Patient Demographics Supplier wrote (an
//! `OperationOutcome`'s `diagnostics` or `details`, a JSON parse snippet): the
//! query is directly identifying, and the Supplier's text may quote it.

use ferrohealth_smart::client::outbound::SendError;
use http::StatusCode;

use crate::exchange::Unanswered;
use crate::outbound::Unauthenticated;
use crate::outcome::{IssueType, Unreadable};

/// An argument the client refuses before anything is sent.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
#[non_exhaustive]
pub enum InvalidInput {
    /// An identifier system is not an absolute URI.
    #[error("an identifier system is not an absolute URI")]
    System,
    /// A search value is empty.
    #[error("a search value is empty")]
    EmptyValue,
    /// An `_id` value is not a FHIR `id`: one to 64 of `A-Z`, `a-z`, `0-9`,
    /// `-` and `.`.
    #[error("an _id value is not a FHIR id")]
    Id,
    /// A `birthdate` value is not a FHIR `date`: `YYYY`, `YYYY-MM` or
    /// `YYYY-MM-DD`.
    #[error("a birthdate value is not a FHIR date")]
    Date,
    /// A match input's name has no family name and no given name.
    #[error("a name has no family name and no given name")]
    EmptyName,
    /// A nationality or a birth place country is not an ISO 3166-1 code: two
    /// or three upper-case letters.
    #[error("a country is not an ISO 3166-1 code")]
    Country,
    /// A birth place names no locality, region or country.
    #[error("a birth place names no locality, region or country")]
    EmptyPlace,
    /// The Supplier's base URL is not an `http` or `https` URL without a query
    /// or a fragment.
    #[error("the Supplier base URL is not an http(s) URL without a query or a fragment")]
    Base,
}

/// Why an ITI-78 exchange did not end in a result set.
#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum PdqmError {
    /// The Supplier does not recognise an identifier domain the query names:
    /// a `404` with a `not-found` issue (§2:3.78.4.1.3, Case 4).
    #[error("the Supplier does not recognise an identifier domain the query names")]
    DomainNotRecognized,
    /// The Supplier answered a status the profile gives no meaning to for this
    /// request, with the issue types its `OperationOutcome` carried, if it sent
    /// one (§2:3.78.4.1.3, Case 5 among them).
    #[error("the Supplier answered {status}")]
    Rejected {
        /// The HTTP status.
        status: StatusCode,
        /// The issue types of the `OperationOutcome`, in order.
        issues: Vec<IssueType>,
    },
    /// The id to retrieve is not a FHIR `id`, so it names no Patient and nothing
    /// was sent.
    #[error("the id to retrieve is not a FHIR id")]
    NoId,
    /// A page link points away from the Supplier the client is bound to, so
    /// the client does not follow it.
    #[error("the page link points away from the Supplier")]
    ForeignPage,
    /// No answer arrived within the timeout.
    #[error("the Supplier did not answer within the timeout")]
    Timeout,
    /// The request could not be sent or the answer could not be read.
    #[error("the Supplier could not be reached")]
    Transport(#[source] reqwest::Error),
    /// No token could be obtained for the request, or a refused one renewed
    /// (IUA ITI-72 §3.72.4.3).
    #[error("the request to the Supplier could not be authenticated")]
    Unauthenticated(#[source] SendError),
    /// The answer does not hold to ITI-78, or to ITI-119 for a match.
    #[error("the Supplier's answer does not hold to the transaction")]
    Malformed(#[from] Malformation),
    /// The request body could not be written, so nothing was sent.
    #[error("the request to the Supplier could not be written")]
    Unwritable(#[source] serde_json::Error),
    /// The audit recorder could not accept the request's audit record, so
    /// its answer is not used (feature `balp`, §2:3.78.5.1, §2:3.119.5.1.1).
    #[cfg(feature = "balp")]
    #[error("the PDQm audit record could not be recorded")]
    Audit(#[source] ihe_atna::balp::AuditError),
}

/// How an answer departs from ITI-78 (§2:3.78.4.2.2, the Query Patient
/// Resource Response Message profile).
///
/// An entry is named by its position in the Bundle's `entry` list, never by
/// its content.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[non_exhaustive]
pub enum Malformation {
    /// The answer is not a FHIR JSON resource.
    #[error(transparent)]
    Unreadable(#[from] Unreadable),
    /// The answer is a resource other than a Bundle.
    #[error("the answer is not a Bundle")]
    UnexpectedResource,
    /// The answer to a retrieve is a resource other than a Patient
    /// (§2:3.78.4.4).
    #[error("the answer is not a Patient")]
    NotAPatient,
    /// The answer to a retrieve is another Patient than the one asked for.
    #[error("the answer is not the Patient asked for")]
    AnotherPatient,
    /// The Bundle's `type` is not `searchset`.
    #[error("the Bundle is not a searchset")]
    NotSearchset,
    /// The Bundle has no `total`.
    #[error("the Bundle has no total")]
    NoTotal,
    /// The Bundle holds more matches than its `total` counts.
    #[error("the Bundle holds more matches than its total")]
    TotalBelowMatches,
    /// An entry has no `fullUrl`.
    #[error("entry {index} has no fullUrl")]
    NoFullUrl {
        /// The entry's position.
        index: usize,
    },
    /// An entry has no `resource`.
    #[error("entry {index} has no resource")]
    NoResource {
        /// The entry's position.
        index: usize,
    },
    /// An entry holds a resource that is neither a `Patient` nor an
    /// `OperationOutcome`.
    #[error("entry {index} holds a resource ITI-78 does not answer with")]
    UnexpectedEntry {
        /// The entry's position.
        index: usize,
    },
    /// An entry's `search.score` is not a finite decimal.
    #[error("entry {index} has a score that is not a finite decimal")]
    Score {
        /// The entry's position.
        index: usize,
    },
    /// An entry's `match-grade` extension carries no code of its value set.
    #[error("entry {index} has a match-grade outside its value set")]
    MatchGrade {
        /// The entry's position.
        index: usize,
    },
    /// The `next` link is not a URL.
    #[error("the next link is not a URL")]
    NextLink,
    /// A `$match` entry's `search.mode` is not `match` (the PDQm Match Output
    /// Bundle profile, `Bundle.entry:patient.search.mode`).
    #[error("entry {index} is not in search mode match")]
    NotMatchMode {
        /// The entry's position.
        index: usize,
    },
    /// A `$match` entry has no `search.score` between 0 and 1
    /// (§2:3.119.4.1.3, Case 1; §2:3.119.4.2.2.4).
    #[error("entry {index} has no score between 0 and 1")]
    NoScore {
        /// The entry's position.
        index: usize,
    },
    /// A `$match` entry has no `match-grade` extension (§2:3.119.4.2.2.4).
    #[error("entry {index} has no match-grade")]
    NoMatchGrade {
        /// The entry's position.
        index: usize,
    },
    /// A `$match` answer of `200` carries an `OperationOutcome` of `error` or
    /// `fatal` severity, which only a failure status carries (§2:3.119.4.1.3,
    /// Cases 7, 9 and 10).
    #[error("entry {index} is an error outcome in a successful answer")]
    ErrorOutcome {
        /// The entry's position.
        index: usize,
    },
}

impl Unanswered for PdqmError {
    fn timeout() -> Self {
        Self::Timeout
    }

    fn transport(source: reqwest::Error) -> Self {
        Self::Transport(source)
    }
}

impl Unauthenticated for PdqmError {
    fn unauthenticated(source: SendError) -> Self {
        Self::Unauthenticated(source)
    }
}
