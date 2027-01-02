// SPDX-FileCopyrightText: Cadasto B.V.
// SPDX-License-Identifier: BUSL-1.1

//! The operator API under `{base}/operator`, the routes the console reads
//! (`docs/architecture.md` §12.4), each behind the product scope
//! [`crate::auth::table`] names.
//!
//! - [`overview`]: the dashboard.
//! - [`search`]: by identifier and by demographics, both posted.
//! - [`person`]: the person with its identifiers, records, history and
//!   pseudonyms, which records a `view` action.
//! - [`reveal`]: one identifier or pseudonym unmasked, a privacy disclosure.
//! - [`domains`]: the identifier domains and, behind the administrator
//!   scope, their writes.
//! - [`pseudonyms`]: the pseudonymisation domains and their writes, a
//!   steward's mint and the audited reverse resolution.
//! - [`sources`]: the systems allowed to feed, read from the configuration.
//! - [`matching`]: the matching configuration in effect, and
//!   [`configuration`] the rest of the running settings with where each
//!   came from.
//! - [`actions`]: the audit trail and its export.
//! - [`candidates`]: the review queue, one candidate and the steward's
//!   decision. [`pair`] adds what a link would do and the other pairs of
//!   either record.
//! - [`persons`]: every person, the latest change first, and [`merged`] the
//!   merges made and one merge, with [`listing`] the paging and the text
//!   filter they share.
//! - [`erasures`]: the erasure of a record, behind the administrator scope.
//! - [`erased_numbers`]: an erased number that is taken again.
//! - [`merges`]: a steward's merge, its revert and the preview of either.
//!
//! Every answer is a [`ferropix_operator_api`] document in JSON, never kept
//! by a cache (`Cache-Control: no-store`); a refusal is an RFC 9457
//! problem of a [`crate::problem::Kind`] whose detail quotes nothing from
//! the request. A
//! route that reads a person, a search or an export writes its BALP record
//! into the place the audit layer reserved before it answers, and a record
//! that cannot be stored refuses the answer with `503`. No log line, span or
//! error carries an identifier, a name or a query value. No specification
//! governs the API: our own design.

pub mod actions;
pub mod candidates;
pub mod change;
pub mod configuration;
pub mod deliveries;
pub mod demographics;
pub mod domains;
pub mod erased_numbers;
pub mod erasures;
mod former;
pub mod given_back;
pub mod listing;
pub mod matching;
pub mod merged;
pub mod merges;
pub mod overview;
pub mod pair;
pub mod person;
pub mod persons;
pub mod placed;
pub mod pseudonyms;
pub mod questions;
pub mod reveal;
pub mod search;
pub mod separate;
pub mod shared_numbers;
pub mod sources;
pub mod subscriptions;
pub mod two_numbers;
pub mod wire;

use std::sync::Arc;

use axum::extract::Request;
use axum::routing::{MethodFilter, MethodRouter, on};
use ferropix_operator_api::patient::{Channel, DomainKind, DomainRef, Grade};
use http::Method;
use sqlx::{Postgres, Transaction};
use url::Url;

use crate::audit::Audit;
use crate::auth::source::Sources;
use crate::auth::table::Route;
use crate::config::section::matching::{BlockingKey, Matching};
use crate::matching::scorer::Scorer;
use crate::store::demographics::DemographicsError;
use crate::store::seal::{IdentifierValue, SealError, Sealer};
use crate::store::{Store, StoreError};

/// What the operator API shows of the running server.
///
/// The running tree and where each setting came from, the HL7 v2 senders,
/// the ports the listeners bind and the HTTP request rate.
#[derive(Debug, Clone, Default)]
pub struct Configured {
    /// Where each setting came from.
    pub provenance: ferrohealth_config::provenance::Provenance,
    /// The running tree as it serializes, its secrets redacted.
    pub running: toml::Table,
    /// The HL7 v2 senders, empty when the face is off.
    pub senders: Vec<crate::config::section::hl7v2::Sender>,
    /// The port the HTTP listener binds.
    pub http_port: u16,
    /// The port the MLLP listener binds, `None` when the HL7 v2 face is off.
    pub mllp_port: Option<u16>,
    /// The requests the HTTP listener finishes.
    pub rate: Arc<crate::http::rate::RequestRate>,
    /// When the server started serving.
    pub started_at: jiff::Timestamp,
}

/// What every operator route reads.
#[derive(Debug, Clone)]
pub struct Operator {
    /// The cross-reference store.
    store: Store,
    /// The `[matching]` section, resolved.
    matching: Matching,
    /// The scorer of that section.
    scorer: Scorer,
    /// The blocking keys, in the configured order.
    blocking: Vec<BlockingKey>,
    /// The audit trail.
    audit: Audit,
    /// Who may feed which domain, which a domain write replaces.
    sources: Sources,
    /// The operator API's base, `{public_base_url}/operator`, which the audit
    /// records name as the endpoint.
    endpoint: Url,
    /// The rest of the configuration the operator API shows.
    configured: Configured,
}

impl Operator {
    /// Returns the routes' state over `store`, with `matching` and the rest
    /// of the configuration `configured`, recording to `audit`, replacing the
    /// domains of `sources` on a domain write, for a server reached at
    /// `public_base_url`.
    #[must_use]
    pub fn new(
        store: Store,
        matching: &Matching,
        configured: Configured,
        audit: Audit,
        sources: Sources,
        public_base_url: &Url,
    ) -> Self {
        let master = public_base_url.as_str().trim_end_matches('/').to_owned();
        let endpoint =
            Url::parse(&format!("{master}/operator")).unwrap_or_else(|_| public_base_url.clone());
        Self {
            store,
            matching: matching.clone(),
            scorer: Scorer::new(matching),
            blocking: matching.blocking_keys.clone(),
            audit,
            sources,
            endpoint,
            configured,
        }
    }
}

/// Why an operator route could not answer.
///
/// No variant carries a value from the request or the store.
#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum OperatorError {
    /// A statement on the store failed, or a sealed value did not open.
    #[error("the store could not be read")]
    Store(#[from] StoreError),
    /// Stored demographics are no `Patient`.
    #[error("the stored demographics could not be read")]
    Demographics(#[from] DemographicsError),
    /// The store holds a value its schema does not admit.
    #[error("the store holds a {0} its schema does not admit")]
    Unadmitted(&'static str),
    /// The scorer could not read the store.
    #[error("the match could not be run")]
    Match(#[from] crate::pdqm::PdqError),
}

impl From<sqlx::Error> for OperatorError {
    fn from(source: sqlx::Error) -> Self {
        Self::Store(source.into())
    }
}

/// Returns the handler of `route` when the operator API serves it, under
/// `filter`.
#[must_use]
pub fn handler(
    route: &Route,
    filter: MethodFilter,
    operator: &Arc<Operator>,
) -> Option<MethodRouter> {
    if let Some(handler) = pseudonyms::handler(route, filter, operator) {
        return Some(handler);
    }
    if let Some(handler) = listing::handler(route, filter, operator) {
        return Some(handler);
    }
    let operator = Arc::clone(operator);
    let handler = match (route.method.clone(), route.path) {
        (Method::GET, "/operator/overview") => on(filter, move |request: Request| {
            let operator = Arc::clone(&operator);
            async move { overview::answer(&operator, request).await }
        }),
        (Method::POST, "/operator/search/identifier") => on(filter, move |request: Request| {
            let operator = Arc::clone(&operator);
            async move { search::by_identifier(&operator, request).await }
        }),
        (Method::POST, "/operator/search/demographics") => on(filter, move |request: Request| {
            let operator = Arc::clone(&operator);
            async move { search::by_demographics(&operator, request).await }
        }),
        (Method::GET, "/operator/persons/{id}") => on(filter, move |request: Request| {
            let operator = Arc::clone(&operator);
            async move { person::answer(&operator, request).await }
        }),
        (Method::POST, "/operator/persons/{id}/reveal") => on(filter, move |request: Request| {
            let operator = Arc::clone(&operator);
            async move { reveal::answer(&operator, request).await }
        }),
        (Method::POST, "/operator/domains") => on(filter, move |request: Request| {
            let operator = Arc::clone(&operator);
            async move { domains::create(&operator, request).await }
        }),
        (Method::PATCH, "/operator/domains/{id}") => on(filter, move |request: Request| {
            let operator = Arc::clone(&operator);
            async move { domains::update(&operator, request).await }
        }),
        (Method::GET, "/operator/domains") => on(filter, move |request: Request| {
            let operator = Arc::clone(&operator);
            async move { domains::list(&operator, request).await }
        }),
        (Method::GET, "/operator/domains/{id}") => on(filter, move |request: Request| {
            let operator = Arc::clone(&operator);
            async move { domains::one(&operator, request).await }
        }),
        (Method::GET, "/operator/candidates") => on(filter, move |request: Request| {
            let operator = Arc::clone(&operator);
            async move { candidates::list(&operator, request).await }
        }),
        (Method::GET, "/operator/candidates/{id}") => on(filter, move |request: Request| {
            let operator = Arc::clone(&operator);
            async move { candidates::one(&operator, request).await }
        }),
        (Method::POST, "/operator/candidates/{id}/decide") => {
            on(filter, move |request: Request| {
                let operator = Arc::clone(&operator);
                async move { candidates::decide(&operator, request).await }
            })
        }
        (Method::GET, "/operator/merges/preview") => on(filter, move |request: Request| {
            let operator = Arc::clone(&operator);
            async move { merges::preview(&operator, request).await }
        }),
        (Method::POST, "/operator/merges") => on(filter, move |request: Request| {
            let operator = Arc::clone(&operator);
            async move { merges::create(&operator, request).await }
        }),
        (Method::POST, "/operator/merges/{id}/revert") => on(filter, move |request: Request| {
            let operator = Arc::clone(&operator);
            async move { merges::revert(&operator, request).await }
        }),
        (Method::GET, "/operator/matching") => on(filter, move || {
            let operator = Arc::clone(&operator);
            async move { matching::answer(&operator).await }
        }),
        (Method::GET, "/operator/sources") => on(filter, move || {
            let operator = Arc::clone(&operator);
            async move { sources::list(&operator).await }
        }),
        (Method::GET, "/operator/sources/{id}") => on(filter, move |request: Request| {
            let operator = Arc::clone(&operator);
            async move { sources::one(&operator, request).await }
        }),
        (Method::GET, "/operator/configuration") => on(filter, move || {
            let operator = Arc::clone(&operator);
            async move { configuration::answer(&operator) }
        }),
        (Method::GET, "/operator/actions") => on(filter, move |request: Request| {
            let operator = Arc::clone(&operator);
            async move { actions::list(&operator, request).await }
        }),
        (Method::POST, "/operator/actions/export") => on(filter, move |request: Request| {
            let operator = Arc::clone(&operator);
            async move { actions::export(&operator, request).await }
        }),
        _ => return None,
    };
    Some(handler)
}

/// Opens one read-only snapshot, so every statement of an answer reads the
/// same state.
///
/// # Errors
///
/// Returns [`OperatorError::Store`] when the transaction cannot begin.
pub async fn snapshot(store: &Store) -> Result<Transaction<'static, Postgres>, OperatorError> {
    Ok(store.snapshot().await?)
}

/// Returns a count the store answered, which is never negative.
#[must_use]
pub const fn count(stored: i64) -> u64 {
    stored.unsigned_abs()
}

/// Returns the grade the store spells `stored`.
///
/// # Errors
///
/// Returns [`OperatorError::Unadmitted`] for a grade the schema refuses.
pub fn grade(stored: &str) -> Result<Grade, OperatorError> {
    match stored {
        "certain" => Ok(Grade::Certain),
        "probable" => Ok(Grade::Probable),
        "possible" => Ok(Grade::Possible),
        _ => Err(OperatorError::Unadmitted("candidate grade")),
    }
}

/// Returns the channel the store spells `stored`.
///
/// # Errors
///
/// Returns [`OperatorError::Unadmitted`] for a channel the schema refuses.
pub fn channel(stored: &str) -> Result<Channel, OperatorError> {
    match stored {
        "fhir" => Ok(Channel::Fhir),
        "v2" => Ok(Channel::V2),
        "pmir" => Ok(Channel::Pmir),
        _ => Err(OperatorError::Unadmitted("channel")),
    }
}

/// Returns the domain kind the store spells `stored`.
///
/// # Errors
///
/// Returns [`OperatorError::Unadmitted`] for a kind the schema refuses.
pub fn domain_kind(stored: &str) -> Result<DomainKind, OperatorError> {
    match stored {
        "local" => Ok(DomainKind::Local),
        "authoritative" => Ok(DomainKind::Authoritative),
        "master" => Ok(DomainKind::Master),
        _ => Err(OperatorError::Unadmitted("domain kind")),
    }
}

/// Returns the domain `id` as the documents name it, of the kind the store
/// spells `kind`.
///
/// # Errors
///
/// Returns [`OperatorError::Unadmitted`] for a kind the schema refuses.
pub fn domain_ref(
    id: uuid::Uuid,
    system: String,
    name: String,
    kind: &str,
) -> Result<DomainRef, OperatorError> {
    Ok(DomainRef {
        id: id.to_string(),
        system,
        name,
        kind: domain_kind(kind)?,
    })
}

/// Opens the identifier a row holds sealed in a sensitive domain or plain in
/// another, under `keys`.
///
/// # Errors
///
/// Returns [`OperatorError::Store`] when the sealed value does not open or
/// the row holds neither form.
pub fn opened(
    keys: &Sealer,
    domain: uuid::Uuid,
    sealed: Option<&[u8]>,
    plain: Option<&str>,
) -> Result<IdentifierValue, OperatorError> {
    match (sealed, plain) {
        (Some(sealed), _) => Ok(keys.open(domain, sealed).map_err(StoreError::Seal)?),
        (None, Some(plain)) => IdentifierValue::new(plain)
            .ok_or(OperatorError::Store(StoreError::Seal(SealError::Malformed))),
        (None, None) => Err(OperatorError::Store(StoreError::Seal(SealError::Malformed))),
    }
}

/// What one steward action row names.
#[derive(Debug, Clone, Default)]
pub struct Recorded {
    /// The action's kind.
    pub kind: &'static str,
    /// Who acted.
    pub actor: String,
    /// The person the action concerns.
    pub person: Option<uuid::Uuid>,
    /// The record the action concerns.
    pub record: Option<uuid::Uuid>,
    /// The identifier domain the action wrote or whose identifier it
    /// revealed.
    pub domain: Option<uuid::Uuid>,
    /// The pseudonymisation domain whose pseudonym the action revealed.
    pub pseudonym_domain: Option<uuid::Uuid>,
    /// The reason given.
    pub reason: Option<String>,
    /// The request the action was made in.
    pub request_id: Option<String>,
}

/// Writes the steward action row `recorded` and returns its id.
///
/// A person who is erased meanwhile (#1352) is not named, and the reason goes with
/// them: the row then says who did what and when, as an erasure leaves every other.
///
/// # Errors
///
/// Returns [`OperatorError::Store`] when the statement fails.
pub async fn record_action<'c, E>(
    executor: E,
    recorded: &Recorded,
) -> Result<uuid::Uuid, OperatorError>
where
    E: sqlx::PgExecutor<'c>,
{
    let id = sqlx::query_scalar(
        "WITH held AS MATERIALIZED (SELECT id FROM pix.person WHERE id = $3 FOR KEY SHARE)
         INSERT INTO pix.steward_action
             (kind, actor, person_id, record_id, domain_id, pseudonym_domain_id, reason, request_id)
         SELECT $1, $2, (SELECT id FROM held), $4, $5, $6,
                CASE WHEN $3::uuid IS NULL OR EXISTS (SELECT 1 FROM held) THEN $7 END, $8
         RETURNING id",
    )
    .bind(recorded.kind)
    .bind(&recorded.actor)
    .bind(recorded.person)
    .bind(recorded.record)
    .bind(recorded.domain)
    .bind(recorded.pseudonym_domain)
    .bind(recorded.reason.as_deref())
    .bind(recorded.request_id.as_deref())
    .fetch_one(executor)
    .await?;
    Ok(id)
}
