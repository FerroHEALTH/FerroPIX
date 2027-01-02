// SPDX-FileCopyrightText: Cadasto B.V.
// SPDX-License-Identifier: BUSL-1.1

//! The PIXm Manager over the store (`docs/architecture.md` §6.1).
//!
//! - ITI-83, `$ihe-pix` by `GET` (PIXm 3.1.0 §2:3.83.4.1.2) and by `POST`
//!   of a `Parameters` body (FHIR R4 Operations, "Executing an Operation"),
//!   read by `ihe-iti`'s [`PixQuery`], answered from [`xref::query`] by
//!   [`answer::cross_references`] or the refusal the transaction names
//!   (§2:3.83.4.2.2), and recorded as the PIXm Query Manager audit profile
//!   before the answer leaves (§2:3.83.5.1.2).
//! - ITI-104, the conditional update and delete of `Patient` (§2:3.104.4),
//!   read by `ihe-iti`'s [`Feed`] and [`Removal`], applied by the feed
//!   transaction ([`Feeder`]) and recorded as the PIXm Feed Manager audit
//!   profiles after the commit (§2:3.104.5.1.2).
//!
//! The guard in front has admitted the caller by the permission table and,
//! for ITI-104, as the Source of the condition's domain (§2:3.104.5). The
//! audit layer has taken the record's place in the spool. No identifier,
//! value or name reaches a log line, a span or an error: the handlers log
//! the outcome's case alone (#52).

use std::sync::Arc;

use axum::body::Body;
use axum::extract::Request;
use axum::response::Response;
use ferrohealth_smart::resource::Access;
use fhir_types::r4::operation_outcome::OperationOutcomeIssue;
use http::request::Parts;
use http::{HeaderName, HeaderValue, Method, header};
use ihe_atna::balp::Outcome;
use ihe_iti::outcome::IssueType;
use ihe_iti::pixm::audit::manager_query;
use ihe_iti::pixm::identifier::{IdentifierUse, PatientReference, TargetIdentifier, TargetSystem};
use ihe_iti::pixm::server::answer;
use ihe_iti::pixm::server::feed::{Feed, Removal};
use ihe_iti::pixm::server::query::PixQuery;
use ihe_iti::server::answer::Answer;
use ihe_iti::server::format::Format;
use jiff::Timestamp;
use secrecy::{ExposeSecret as _, SecretString};

use crate::audit::Audit;
use crate::audit::records::{self, Call};
use crate::audit::reserve::Pending;
use crate::auth::Smart;
use crate::config::section::matching::Matching;
use crate::feed::untaken::{Fed, listed, untaken};
use crate::feed::{self, Action, Applied, Context, FeedError, Feeder, Recording, undone};
use crate::fhir::left_out;
use crate::fhir::status::Case;
use crate::fhir::wire;
use crate::store::Store;
use crate::store::label;
use crate::store::pseudonym;
use crate::store::record::Channel;
use crate::store::xref::{self, Lookup};
use ferrohealth_telemetry::request_log::RequestId;

/// The PIXm Manager: the store it reads, the feed transaction it writes
/// through, and the audit trail it records to.
#[derive(Debug)]
pub struct Manager {
    /// The cross-reference store.
    store: Store,
    /// The feed transaction over the store.
    feeder: Feeder,
    /// The audit trail.
    audit: Audit,
    /// The resource server, with the Source of each domain.
    smart: Arc<Smart>,
    /// The base path the routes are mounted under.
    base: String,
    /// `public_base_url` without its trailing slash.
    public: String,
    /// The FHIR base, `{public_base_url}/fhir`.
    endpoint: url::Url,
}

impl Manager {
    /// Returns the Manager over `store` with the `[matching]` section
    /// `matching`, recording to `audit`, for routes under `base` reached at
    /// `public_base_url`.
    #[must_use]
    pub fn new(
        store: &Store,
        matching: &Matching,
        audit: &Audit,
        smart: &Arc<Smart>,
        base: &str,
        public_base_url: &url::Url,
    ) -> Self {
        let public = public_base_url.as_str().trim_end_matches('/').to_owned();
        // NOTE: no specification governs this: our own design; the configuration
        // admitted the public base, so the FHIR base under it parses too.
        let endpoint = url::Url::parse(&format!("{public}/fhir"))
            .unwrap_or_else(|_unparsed| public_base_url.clone());
        Self {
            store: store.clone(),
            feeder: Feeder::new(store.clone(), matching).at(&endpoint),
            audit: audit.clone(),
            smart: Arc::clone(smart),
            base: base.to_owned(),
            public,
            endpoint,
        }
    }

    /// ITI-83 by `GET` or `POST`.
    pub async fn query(&self, request: Request) -> Response {
        let (parts, body) = request.into_parts();
        let query = parts.uri.query();
        let mut format = match wire::negotiate(query, &parts.headers) {
            Ok(format) => format,
            Err(refused) => return *refused,
        };
        let read = if parts.method == Method::POST {
            let read = match wire::body_format(&parts.headers) {
                Ok(body_format) => bytes(body).await.map(|bytes| (body_format, bytes)),
                Err(case) => Err(case),
            };
            let (body_format, bytes) = match read {
                Ok(read) => read,
                Err(case) => return wire::send(&case.answer(), format),
            };
            PixQuery::from_body(body_format, &bytes).map(|pix| {
                let text = SecretString::from(String::from_utf8_lossy(&bytes).into_owned());
                (pix, Some((body_format, text)))
            })
        } else {
            PixQuery::from_query(query.unwrap_or_default()).map(|pix| (pix, None))
        };
        let (pix, posted) = match read {
            Ok(read) => read,
            Err(error) => {
                tracing::debug!(%error, "an ITI-83 request is refused");
                return wire::send(&error.refusal(), format);
            }
        };
        if let Some(asked) = pix.format() {
            let accept = parts
                .headers
                .get(header::ACCEPT)
                .and_then(|value| value.to_str().ok());
            format = match Format::negotiate(Some(asked), accept) {
                Ok(asked) => asked,
                Err(_unacceptable) => return wire::send(&Case::NotAcceptable.answer(), format),
            };
        }
        let client = parts
            .extensions
            .get::<Access>()
            .and_then(|access| access.caller())
            .and_then(|caller| caller.client_id().map(str::to_owned));
        let call = Call::of_request(&parts, &self.endpoint);
        let answered = self.lookup(&pix, client.as_deref(), &call).await;
        let outcome = match &answered {
            Ok(_) => Outcome::Success,
            Err(case) => outcome_of(*case),
        };
        let url = self.request_url(&parts);
        let raw = records::raw_request(
            &url,
            posted
                .as_ref()
                .map(|(body_format, text)| (body_format.media_type(), text)),
        );
        let exchange = manager_query(&call.received(), raw, pix.source(), outcome);
        if let Err(error) = record(&self.audit, &parts, &exchange).await {
            tracing::error!(error = %ferrohealth_server::run::chain(&error), "an ITI-83 answer is withheld: its audit record could not be stored");
            return wire::send(&Case::Unaudited.answer(), format);
        }
        match answered {
            Ok(found) => wire::send(&found, format),
            Err(case) => {
                let mut response = wire::send(&case.answer(), format);
                response
                    .headers_mut()
                    .extend(case.again_at().and_then(retry_after));
                response
            }
        }
    }

    /// Reads the cross-reference `pix` asks for, for the caller of client id
    /// `client`, minting the pseudonyms it asks for in one transaction with
    /// the record of each mint, made by `call` (#742).
    ///
    /// Only a pseudonymisation domain's consumer reads its pseudonyms. A
    /// domain it names as `targetSystem` answers the person's pseudonym,
    /// minted on this ask when the person has none; with no `targetSystem`,
    /// the answer carries the pseudonyms already minted in the caller's own
    /// domains and mints none. The pseudonyms of the persons merged into this
    /// one come beside its own with `use` `old`. Another Consumer gets no pseudonym (PIXm
    /// 3.1.0 §2:3.83.4.1.2.2 and §2:3.83.4.1.3 leave the selection to the
    /// Manager).
    async fn lookup(
        &self,
        pix: &PixQuery,
        client: Option<&str>,
        call: &Call,
    ) -> Result<Answer<fhir_types::r4::parameters::Parameters>, Case> {
        let source = pix.source();
        let targets: Vec<&str> = pix.targets().iter().map(TargetSystem::as_str).collect();
        let mut connection = self.store.pool().acquire().await.map_err(unavailable)?;
        let answered = xref::query(
            &mut connection,
            &self.store,
            &xref::Ask {
                system: source.system(),
                value: source.value().expose_secret(),
                targets: &targets,
                pseudonyms: true,
            },
        )
        .await
        .map_err(|error| store_failure(&error))?;
        if answered.lookup == Lookup::UnknownDomain {
            return own_domain(&mut connection, pix, client).await;
        }
        let asked: Vec<&xref::Pseudonymised> = answered
            .pseudonymised
            .iter()
            .filter(|held| {
                !held.domain.retired
                    && targets
                        .iter()
                        .any(|target| *target == held.domain.namespace)
            })
            .collect();
        let known = |(system, identifier_domain): &(String, bool)| {
            *identifier_domain || asked.iter().any(|held| held.domain.namespace == *system)
        };
        if !answered.targets.iter().all(known) {
            return Err(Case::TargetDomainNotRecognized);
        }
        let cross_reference = match &answered.lookup {
            Lookup::Found(cross_reference) => cross_reference,
            Lookup::Ambiguous { until } => {
                return Err(until.map_or(
                    Case::SourceIdentifierAmbiguous,
                    Case::SourceIdentifierHandedOn,
                ));
            }
            Lookup::UnknownDomain | Lookup::NotFound => {
                return Err(Case::SourceIdentifierNotFound);
            }
        };
        let person = cross_reference.person;
        let mut held: Vec<(String, String)> = cross_reference
            .identifiers
            .iter()
            .map(|(system, value)| (system.clone(), value.expose().to_owned()))
            .collect();
        // A query naming no domain reads what is there and mints nothing.
        let minted = !targets.is_empty();
        let read = if minted {
            asked
        } else {
            answered.pseudonymised.iter().collect()
        };
        let mut old = Vec::new();
        let mut minting = Vec::new();
        for read in read.iter().filter(|read| read.domain.serves(client)) {
            let domain = &read.domain;
            let named = |value: &uuid::Uuid| (domain.namespace.clone(), value.to_string());
            old.extend(read.old.iter().map(named));
            match &read.current {
                Some(value) => held.push(named(value)),
                // NOTE: PIXm 3.1.0 §2:3.83.4.1.2.2: a requested domain is answered "if a value is
                // known", so a client that only reads gets none for a person that has none.
                None if minted && domain.mints(client) => minting.push(domain),
                None => {}
            }
        }
        if !minting.is_empty() {
            held.extend(self.mint(&mut connection, person, &minting, call).await?);
        }
        let identifiers = stated(held, old)?;
        let patient = PatientReference::new(SecretString::from(format!(
            "Patient/{}",
            cross_reference.person.uuid()
        )))
        .map_err(|_invalid| internal("a person id is no Patient reference"))?;
        Ok(answer::cross_references(pix, &identifiers, &[patient]))
    }

    /// Mints the pseudonym of `person` in each domain of `minting`, in one
    /// transaction with the record of each mint, made by `call` (#742), and
    /// returns each domain's namespace with the pseudonym.
    async fn mint(
        &self,
        connection: &mut sqlx::PgConnection,
        person: crate::store::record::PersonId,
        minting: &[&pseudonym::PseudonymDomain],
        call: &Call,
    ) -> Result<Vec<(String, String)>, Case> {
        let mut transaction = sqlx::Acquire::begin(&mut *connection)
            .await
            .map_err(unavailable)?;
        let mut held = Vec::with_capacity(minting.len());
        let mut minted = Vec::new();
        for domain in minting.iter().copied() {
            let resolved = pseudonym::resolve(&mut transaction, person, domain.id, true)
                .await
                .map_err(|error| store_failure(&error))?;
            if let Some(resolved) = resolved {
                if resolved.minted {
                    minted.push(records::pseudonym_minted(
                        call,
                        &format!("Patient/{}", person.uuid()),
                        &domain.namespace,
                        Outcome::Success,
                    ));
                    feed::announce::pseudonyms(&mut transaction, &self.store, &[person], domain.id)
                        .await
                        .map_err(|error| untold(&error))?;
                }
                held.push((domain.namespace.clone(), resolved.value.to_string()));
            }
        }
        if let Err(error) = self.audit.enlist(&mut transaction, &minted).await {
            tracing::error!(error = %ferrohealth_server::run::chain(&error), "an ITI-83 answer is withheld: the record of a minted pseudonym could not be kept, so nothing was minted");
            return Err(Case::Unaudited);
        }
        transaction.commit().await.map_err(unavailable)?;
        if !minted.is_empty() {
            self.audit.committed();
            self.store.announced();
            tracing::info!(minted = minted.len(), "ITI-83 minted pseudonyms");
        }
        Ok(held)
    }

    /// ITI-104's conditional update: Add or Revise Patient, or Resolve
    /// Duplicate Patient.
    pub async fn update(&self, request: Request) -> Response {
        let (parts, body) = request.into_parts();
        let query = parts.uri.query();
        let format = match wire::negotiate(query, &parts.headers) {
            Ok(format) => format,
            Err(refused) => return *refused,
        };
        let read = match wire::body_format(&parts.headers) {
            Ok(body_format) => bytes(body).await.map(|bytes| (body_format, bytes)),
            Err(case) => Err(case),
        };
        let (body_format, bytes) = match read {
            Ok(read) => read,
            Err(case) => return wire::send(&case.answer(), format),
        };
        let message = match Feed::from_update(query.unwrap_or_default(), body_format, &bytes) {
            Ok(message) => message,
            Err(error) => {
                tracing::debug!(%error, "an ITI-104 message is refused");
                return wire::send(&error.refusal(), format);
            }
        };
        let context = self.context(&parts);
        let call = Call::of_request(&parts, &self.endpoint);
        let condition = match &message {
            Feed::Revise(revision) => revision.identifier(),
            Feed::ResolveDuplicate(merge) => merge.subsumed(),
            _ => return wire::send(&Case::Internal.answer(), format),
        };
        let records = |outcome: Result<&Applied, &FeedError>| {
            let mut exchanges = vec![feed::feed_record(&call, condition, false, outcome)];
            if let Ok(applied) = outcome {
                exchanges.extend(feed::minted_records(&call, &applied.minted));
            }
            exchanges
        };
        let recording = Recording::new(&self.audit, &records);
        let applied = match &message {
            Feed::Revise(revision) => self.feeder.revise(revision, &context, recording).await,
            Feed::ResolveDuplicate(merge) => {
                self.feeder
                    .resolve_duplicate(merge, None, &context, recording)
                    .await
            }
            _ => return wire::send(&Case::Internal.answer(), format),
        };
        let warnings = match &applied {
            Ok(applied) => self.warnings(applied, &message).await,
            Err(_refused) => Vec::new(),
        };
        self.answer_feed(applied, warnings, false, format)
    }

    /// ITI-104's conditional delete: Remove Patient (§2:3.104.4.3).
    pub async fn remove(&self, request: Request) -> Response {
        let (parts, _body) = request.into_parts();
        let query = parts.uri.query();
        let format = match wire::negotiate(query, &parts.headers) {
            Ok(format) => format,
            Err(refused) => return *refused,
        };
        let removal = match Removal::from_delete(query.unwrap_or_default()) {
            Ok(removal) => removal,
            Err(error) => {
                tracing::debug!(%error, "an ITI-104 removal is refused");
                return wire::send(&error.refusal(), format);
            }
        };
        let call = Call::of_request(&parts, &self.endpoint);
        let records = |outcome: Result<&Applied, &FeedError>| {
            vec![feed::feed_record(
                &call,
                removal.identifier(),
                true,
                outcome,
            )]
        };
        let applied = self
            .feeder
            .remove(
                &removal,
                &self.context(&parts),
                Recording::new(&self.audit, &records),
            )
            .await;
        self.answer_feed(applied, Vec::new(), true, format)
    }

    /// Returns a warning for each identifier of `message` that does not find its
    /// patient after `applied`, for each link whose statement the store does not hold,
    /// for each security label it does not keep, for each element whose value is not
    /// read and for a change of who the patient is, named by its place in the `Patient`.
    async fn warnings(&self, applied: &Applied, message: &Feed) -> Vec<OperationOutcomeIssue> {
        let (patient, condition, survivor) = match message {
            Feed::Revise(revision) => (revision.patient(), revision.identifier(), None),
            Feed::ResolveDuplicate(merge) => {
                (merge.patient(), merge.subsumed(), Some(merge.survivor()))
            }
            _ => return Vec::new(),
        };
        let own = condition.value().expose_secret();
        let fed = Fed {
            system: condition.system(),
            values: &[
                own,
                survivor.map_or(own, |kept| kept.value().expose_secret()),
            ],
        };
        let warning =
            |(code, text): (IssueType, &str), place: Option<String>| OperationOutcomeIssue {
                severity: "warning".into(),
                code: code.to_string().into(),
                diagnostics: Some(text.into()),
                expression: place.map(Into::into).into_iter().collect(),
                ..OperationOutcomeIssue::default()
            };
        let identifiers = untaken(applied, self.store.sealer(), &fed, listed(patient, applied))
            .into_iter()
            .map(|untaken| {
                let place = untaken
                    .place
                    .map(|place| format!("Patient.identifier[{place}]"));
                let (issue, text) = left_out::words_with_day(untaken.why);
                warning((issue, text.as_ref()), place)
            });
        let unused = left_out::unused_links(&self.store, &self.endpoint, applied, patient).await;
        let links = unused
            .into_iter()
            .map(|(place, words)| warning(words, Some(format!("Patient.link[{place}]"))));
        let labels = label::left_out(patient).map(|place| {
            let place = format!("Patient.meta.security[{place}]");
            warning(left_out::LABEL, Some(place))
        });
        let active = left_out::still_active(&self.store, applied, patient)
            .await
            .then(|| warning(left_out::STILL_ACTIVE, Some(String::from("Patient.active"))));
        let dead = left_out::served_dead(&self.store, applied, patient)
            .await
            .then(|| {
                warning(
                    left_out::SERVED_DEAD,
                    Some(String::from("Patient.deceased")),
                )
            });
        let unread = left_out::warned(patient, applied)
            .map(|(place, words)| warning(words, Some(place.to_owned())));
        identifiers
            .chain(links)
            .chain(labels)
            .chain(unread)
            .chain(active)
            .chain(dead)
            .collect()
    }

    /// Answers the outcome of a feed, whose record the feed transaction
    /// kept with it, with `warnings` beside a success.
    fn answer_feed(
        &self,
        applied: Result<Applied, FeedError>,
        warnings: Vec<OperationOutcomeIssue>,
        removal: bool,
        format: Format,
    ) -> Response {
        let applied = match applied {
            Ok(applied) => applied,
            Err(error) => {
                let case = feed_case(&error, removal);
                if matches!(
                    case,
                    Case::StoreUnavailable | Case::Internal | Case::Unaudited
                ) {
                    tracing::error!(error = %ferrohealth_server::run::chain(&error), "an ITI-104 message could not be applied");
                } else {
                    tracing::debug!(error = %ferrohealth_server::run::chain(&error), "an ITI-104 message is refused");
                }
                let answer = case.answer();
                let FeedError::Subsumed(Some(merge)) = error else {
                    return wire::send(&answer, format);
                };
                let mut outcome = answer.resource().clone();
                for issue in &mut outcome.issue {
                    issue.diagnostics = Some(undone::advice(merge).into());
                }
                return wire::send_resource(answer.status(), &outcome, format);
            }
        };
        let case = match applied.action {
            Action::Create => Case::FeedCreated,
            Action::Update | Action::ResolveDuplicate => Case::FeedUpdated,
            Action::Remove => Case::FeedRemoved,
        };
        let answer = case.answer();
        let mut outcome = answer.resource().clone();
        if !warnings.is_empty() {
            tracing::info!(
                left_out = warnings.len(),
                "an ITI-104 message is applied with warnings"
            );
            outcome.issue.extend(warnings);
        }
        let mut response = wire::send_resource(answer.status(), &outcome, format);
        // NOTE: FHIR R4 http.html §3.1.0.4, an update "SHOULD return a Location
        // header"; it names the person, the Patient FerroPIX serves (§6, our own design).
        if let Some(person) = applied.person
            && let Ok(location) =
                HeaderValue::from_str(&format!("{}/fhir/Patient/{}", self.public, person.uuid()))
        {
            response.headers_mut().insert(header::LOCATION, location);
        }
        response
    }

    /// Returns the context the feed transaction records for the request.
    fn context(&self, parts: &Parts) -> Context {
        let actor = parts
            .extensions
            .get::<Access>()
            .and_then(|access| {
                self.smart
                    .sources()
                    .client(access)
                    .map(str::to_owned)
                    .or_else(|| {
                        access
                            .caller()
                            .map(|caller| caller.client_id().unwrap_or(caller.subject()).to_owned())
                    })
            })
            .unwrap_or_else(|| String::from("-"));
        Context {
            actor,
            channel: Channel::Fhir,
            zone: None,
            request_id: parts
                .extensions
                .get::<RequestId>()
                .map(RequestId::id)
                .map(str::to_owned),
        }
    }

    /// Returns the URL the request was made to, under the public base, as
    /// BALP's query entity records it (BALP 1.1.4 §1:52.4.1.4).
    fn request_url(&self, parts: &Parts) -> url::Url {
        let path = parts.uri.path();
        let relative = path.strip_prefix(self.base.as_str()).unwrap_or(path);
        let query = parts
            .uri
            .query()
            .map_or_default(|query| format!("?{query}"));
        url::Url::parse(&format!("{}{relative}{query}", self.public))
            .unwrap_or_else(|_unparsed| self.endpoint.clone())
    }
}

/// Returns the audit record's place in the spool, filled with `exchange`.
async fn record(
    audit: &Audit,
    parts: &Parts,
    exchange: &ihe_atna::balp::Exchange,
) -> Result<(), crate::audit::Unrecorded> {
    match parts.extensions.get::<Pending>() {
        Some(pending) => pending.record(audit, std::slice::from_ref(exchange)).await,
        None => audit.record(std::slice::from_ref(exchange)).await,
    }
}

/// Reads a request body under the server's ceiling.
async fn bytes(body: Body) -> Result<axum::body::Bytes, Case> {
    axum::body::to_bytes(body, usize::MAX)
        .await
        .map_err(|_too_large| Case::PayloadTooLarge)
}

/// Returns the BALP outcome of the answer `case` gives (FHIR R4
/// `audit-event-outcome`), the mapping the ITI-104 feed record shares.
fn outcome_of(case: Case) -> Outcome {
    Outcome::of_answer(Some(case.answer().status()))
}

/// Returns the `Retry-After` that names `moment`, a whole second, as an HTTP date.
// NOTE: RFC 9110 §10.2.3, `Retry-After` is an HTTP-date or a number of seconds; §5.6.7, the date
// is an IMF-fixdate.
fn retry_after(moment: Timestamp) -> Option<(HeaderName, HeaderValue)> {
    let date = moment.strftime("%a, %d %b %Y %H:%M:%S GMT").to_string();
    let date = HeaderValue::from_str(&date).ok()?;
    Some((header::RETRY_AFTER, date))
}

/// Returns the row of the status table a feed failure answers.
pub(crate) fn feed_case(error: &FeedError, removal: bool) -> Case {
    match error {
        FeedError::UnknownDomain => Case::FeedDomainNotRecognized,
        FeedError::Identifier { .. } => Case::FeedIdentifierRefused,
        FeedError::Subsumed(_) => Case::FeedSubsumed,
        FeedError::Erased(_) => Case::FeedErased,
        FeedError::Gender => Case::FeedGenderRefused,
        FeedError::HolderUnclear(why) => Case::FeedHolderUnclear(*why),
        // NOTE: FHIR R4 http.html §3.1.0.7, a delete of what does not exist answers 200.
        FeedError::NotFound if removal => Case::FeedNothingToRemove,
        FeedError::NotFound | FeedError::SurvivorNotFound => Case::FeedSurvivorNotFound,
        FeedError::Contention => Case::Contention,
        FeedError::Store(_) => Case::StoreUnavailable,
        FeedError::Unrecorded(_) => Case::Unaudited,
        FeedError::Demographics(_)
        | FeedError::Evidence
        | FeedError::Notice
        | FeedError::Notification(_) => Case::Internal,
    }
}

/// Answers a pseudonym given as the source identifier of `pix`: the other
/// pseudonyms of the same person in the same domain, for a caller of client id
/// `client` the domain names.
///
/// Such an answer never leads to the person. It holds no patient number, no
/// pseudonym of another domain and no `targetId`, whose person id is the same in
/// every domain and opens the demographics. It mints nothing. Every other question
/// about a pseudonym is one about a domain the Manager does not recognise, whether
/// the pseudonym exists or not.
///
/// # Errors
/// Returns [`Case::SourceDomainNotRecognized`] unless the domain is the one
/// `targetSystem` and serves the caller, and [`Case::SourceIdentifierNotFound`]
/// for a value nobody has in it.
// NOTE: PIXm 3.1.0 §2:3.83.4.2.2.1 asks for a `targetId` per matching Patient; leaving it out is
// our deviation, on GDPR Art. 4(5) and Art. 25(1). Who may ask is our own design (#1300).
async fn own_domain(
    connection: &mut sqlx::PgConnection,
    pix: &PixQuery,
    client: Option<&str>,
) -> Result<Answer<fhir_types::r4::parameters::Parameters>, Case> {
    let source = pix.source();
    let namespace = source.system();
    let alone = matches!(pix.targets(), [target] if target.as_str() == namespace);
    let failed = |error: crate::store::StoreError| store_failure(&error);
    let domain = pseudonym::domain(connection, namespace)
        .await
        .map_err(failed)?
        .filter(|domain| alone && domain.serves(client))
        .ok_or(Case::SourceDomainNotRecognized)?;
    // NOTE: a value that is no UUID legitimately names nobody, since every pseudonym is one.
    let Ok(value) = source.value().expose_secret().parse::<uuid::Uuid>() else {
        return Err(Case::SourceIdentifierNotFound);
    };
    let person = pseudonym::reverse(connection, namespace, value)
        .await
        .map_err(failed)?
        .ok_or(Case::SourceIdentifierNotFound)?;
    let every = pseudonym::told(connection, &[person.uuid()], domain.id)
        .await
        .map_err(failed)?;
    let (held, old): (Vec<_>, Vec<_>) = every.iter().partition(|one| one.current);
    let named = |one: &pseudonym::Told| (namespace.to_owned(), one.value.to_string());
    let identifiers = stated(
        held.into_iter().map(named).collect(),
        old.into_iter().map(named).collect(),
    )?;
    Ok(answer::cross_references(pix, &identifiers, &[]))
}

/// Returns the identifiers an answer states: `held`, then `old`, those of the
/// persons merged into this one, each a system and a value.
// NOTE: PIXm 3.1.0 §2:3.83.4.2.2.1 asks for each business identifier and does not say how an older
// one is told apart: `Identifier.use` `old` (FHIR R4) is our own design.
fn stated(
    held: Vec<(String, String)>,
    old: Vec<(String, String)>,
) -> Result<Vec<TargetIdentifier>, Case> {
    let identifier = |(system, value): (String, String)| {
        TargetIdentifier::new(system, SecretString::from(value))
            .map_err(|_invalid| internal("a stored identifier is no target identifier"))
    };
    let old = old
        .into_iter()
        .map(|one| identifier(one).map(|one| one.used_as(IdentifierUse::Old)));
    held.into_iter().map(identifier).chain(old).collect()
}

/// The case of a pool that could not lend a connection.
fn unavailable(error: sqlx::Error) -> Case {
    store_failure(&crate::store::StoreError::from(error))
}

/// Logs a store failure and returns its case.
fn store_failure(error: &crate::store::StoreError) -> Case {
    tracing::error!(error = %ferrohealth_server::run::chain(error), "an ITI-83 query could not read the store");
    Case::StoreUnavailable
}

/// Logs a pseudonym that could not be announced and returns the case of the
/// ask that made it, which is undone.
fn untold(error: &FeedError) -> Case {
    tracing::error!(error = %ferrohealth_server::run::chain(error), "a pseudonym is not made: its subscribers could not be told");
    feed_case(error, false)
}

/// Logs a fault of the server and returns its case.
fn internal(what: &'static str) -> Case {
    tracing::error!(fault = what, "an ITI-83 answer could not be written");
    Case::Internal
}

#[cfg(test)]
mod tests {
    use ihe_atna::balp::Outcome;
    use jiff::Timestamp;

    use super::outcome_of;
    use crate::fhir::status::Case;

    #[test]
    fn an_iti_83_refusal_is_a_minor_failure() {
        for case in [
            Case::SourceIdentifierNotFound,
            Case::SourceDomainNotRecognized,
            Case::TargetDomainNotRecognized,
            Case::SourceIdentifierAmbiguous,
            Case::SourceIdentifierHandedOn(Timestamp::UNIX_EPOCH),
            Case::NotAcceptable,
        ] {
            assert_eq!(Outcome::MinorFailure, outcome_of(case), "{case:?}");
        }
    }

    #[test]
    fn an_iti_83_query_the_server_could_not_answer_is_a_serious_failure() {
        for case in [Case::StoreUnavailable, Case::Internal, Case::Unaudited] {
            assert_eq!(Outcome::SeriousFailure, outcome_of(case), "{case:?}");
        }
    }
}
