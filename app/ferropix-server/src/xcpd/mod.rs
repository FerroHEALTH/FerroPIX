// SPDX-FileCopyrightText: Cadasto B.V.
// SPDX-License-Identifier: BUSL-1.1

//! The XCPD Responding Gateway: ITI-55 answered over the cross-reference,
//! behind `[xcpd]`.
//!
//! `POST {base}/xcpd` reads one `PRPA_IN201305UV02` in its SOAP 1.2
//! envelope through `ihe-iti` (ITI TF-2 §3.55.4.1, §3.55.6) and answers the
//! `PRPA_IN201306UV02` of the case it settles (§3.55.4.2.3), on the same
//! exchange, or, when the request's `ReplyTo` names an endpoint, posted to
//! it later as Appendix V.5 describes; the gateway "shall support
//! Asynchronous Web Services Exchange" (§3.55.6):
//!
//! - An identifier of the query in a domain the store holds is looked up in
//!   the cross-reference: the persons found are Case 1 or Case 2, and an
//!   identifier the store has in two persons is Case 5 with
//!   `AnswerNotAvailable`, which the steward has to resolve.
//! - With no identifier found, the demographics are scored by the matcher as
//!   an ITI-119 input is: `certain` and `probable` persons are Case 1 or
//!   Case 2, `possible` ones alone are Case 3 asking for the scored
//!   attributes the query left out, and none is Case 4. `MinimumDegreeMatch`
//!   drops a person whose score, as a percentage, is below it
//!   (Table 3.55.4.1.2.2-1). The grades and the attributes asked for are our
//!   own design: IHE leaves matching to the gateway (§3.55.4.1.3.1).
//! - A person is answered with its identifiers in `[xcpd] domains`, and one
//!   with none is left out.
//! - A Deferred request is refused `NS250` (§3.55.4.1.3), a `ReplyTo` no
//!   `[xcpd] reply_endpoints` entry starts is a `Sender` fault, a query from an
//!   initiating community `[xcpd]` does not list is Case 5 with
//!   `AnswerNotAvailable`, a query targeted at another community is Case 5
//!   (§3.55.4.1.3.2), and a store that cannot be read is Case 5 with
//!   `InternalError`.
//!
//! A request that is no ITI-55 query is a SOAP 1.2 `Sender` fault, a
//! transmission error (§3.55.4.2.3). Every query writes the Responding
//! Gateway audit record before its answer leaves (§3.55.5.1.2), and an
//! answer whose record cannot be stored is replaced by Case 5. Transport
//! security, the mutual TLS of an ATNA Secure Node, is the deployment's, as
//! it is for the MLLP listener. No identifier or name reaches a log line.

pub mod person;

use std::collections::BTreeSet;
use std::net::SocketAddr;
use std::sync::Arc;

use axum::Router;
use axum::body::Body;
use axum::extract::{ConnectInfo, Request, State};
use axum::response::{IntoResponse as _, Response};
use axum::routing::post;
use http::{StatusCode, header};
use ihe_atna::balp::{NetworkAddress, Outcome as AuditOutcome, Peer};
use ihe_atna::user::OnBehalfOf;
use ihe_iti::xcpd::discovery::RequestedAttribute;
use ihe_iti::xcpd::error::DetectedIssue;
use ihe_iti::xcpd::responding::answer::{self, Blame, Candidate, MEDIA_TYPE, Outcome, Responder};
use ihe_iti::xcpd::responding::query::{self, Priority, ReceivedQuery};
use secrecy::{ExposeSecret as _, SecretString};
use sqlx::{Postgres, Transaction};
use uuid::Uuid;

use ferrohealth_server::revocation::{Clearing, RevocationCheck};

use crate::audit::Audit;
use crate::audit::records::{self, Call, Identifier};
use crate::audit::reserve::Place;
use crate::config::section::matching::{BlockingKey, Matching};
use crate::config::section::xcpd::{Delivery, XcpdSettings};
use crate::matching::scorer::{Grade, Scorer};
use crate::mount::XCPD;
use crate::outbox::{Backoff, HttpChannel};
use crate::pdqm::PdqError;
use crate::pdqm::patient::{self, Person};
use crate::store::demographics::DemographicsError;
use crate::store::outbox::Wake;
use crate::store::outbox::{self, Channel, Message};
use crate::store::xref::{self, Lookup};
use crate::store::{Store, StoreError};

/// The Responding Gateway over one store.
#[derive(Debug, Clone)]
pub struct Gateway {
    /// The store.
    store: Store,
    /// The scorer of the `[matching]` section.
    scorer: Scorer,
    /// The blocking keys, in the configured order.
    blocking: Vec<BlockingKey>,
    /// The system of the Master Patient Identification Domain.
    master: String,
    /// The `[xcpd]` section.
    settings: XcpdSettings,
    /// The audit trail.
    audit: Audit,
    /// The gateway's endpoint, as its records name it.
    endpoint: NetworkAddress,
    /// The client that posts an asynchronous answer.
    client: reqwest::Client,
    /// The revocation clearing of the reply endpoints under
    /// `[xcpd.tls] trust_roots_file`, held while the client is used.
    clearing: Option<Arc<Clearing>>,
    /// What wakes the outbox sender once an answer is written.
    wake: Wake,
}

/// Why the gateway's delivery client could not be built.
#[derive(Debug, thiserror::Error)]
pub enum GatewayError {
    /// The HTTP client could not be built.
    #[error("the delivery's HTTP client could not be built")]
    Client(#[from] reqwest::Error),
    /// The client refused the outbound TLS material of `[xcpd.tls]`.
    #[error("the delivery's HTTP client refused the outbound TLS material")]
    Tls(#[from] ferrohealth_server::tls_client::TlsClientError),
}

/// The client that posts an asynchronous answer under `delivery`: no
/// redirect, its timeout, and the outbound TLS material of `[xcpd.tls]`,
/// with the revocation check of its `trust_roots_file` roots.
///
/// # Errors
/// Returns [`GatewayError::Tls`] when the client refuses the TLS material,
/// and [`GatewayError::Client`] when it cannot be built.
fn delivery_client(
    delivery: &Delivery,
) -> Result<(reqwest::Client, Option<RevocationCheck>), GatewayError> {
    let platform = delivery.tls.platform_config()?;
    if let Some(roots) = platform.unchecked_roots() {
        tracing::warn!(
            roots,
            "the XCPD delivery trusts these roots with no revocation check"
        );
    }
    let builder = reqwest::Client::builder()
        .redirect(reqwest::redirect::Policy::none())
        .timeout(delivery.timeout);
    let client = platform.apply(builder).build()?;
    Ok((client, platform.check().cloned()))
}

/// Keeps the `https` origins of the reply endpoints in `delivery` cleared
/// with `check`, each round within the delivery's timeout, in a task of the
/// current runtime; a delivery to an endpoint no round has cleared fails and
/// is tried again.
fn clearing(check: RevocationCheck, delivery: &Delivery) -> Clearing {
    let endpoints = delivery
        .endpoints
        .iter()
        .filter(|endpoint| endpoint.scheme() == "https")
        .cloned()
        .collect();
    Clearing::spawn(check, endpoints, delivery.timeout)
}

impl Gateway {
    /// Returns the gateway over `store`, scoring with `matching`, answering
    /// as `settings` names it at `public_base_url`, recording to `audit`.
    /// It runs inside the Tokio runtime, where the revocation clearing of
    /// the reply endpoints starts.
    ///
    /// # Errors
    /// Returns [`GatewayError::Client`] when the HTTP client that posts an
    /// asynchronous answer cannot be built, and [`GatewayError::Tls`] when it
    /// refuses the client identity or a trust root of `[xcpd.tls]`.
    pub fn new(
        store: &Store,
        matching: &Matching,
        settings: XcpdSettings,
        public_base_url: &url::Url,
        audit: &Audit,
        wake: Wake,
    ) -> Result<Self, GatewayError> {
        let master = public_base_url.as_str().trim_end_matches('/').to_owned();
        let endpoint = url::Url::parse(&format!("{master}{XCPD}")).map_or_else(
            |_| NetworkAddress::uri(public_base_url),
            |url| NetworkAddress::uri(&url),
        );
        let (client, check) = delivery_client(&settings.delivery)?;
        let clearing = check.map(|check| Arc::new(clearing(check, &settings.delivery)));
        Ok(Self {
            store: store.clone(),
            scorer: Scorer::new(matching),
            blocking: matching.blocking_keys.clone(),
            master,
            settings,
            audit: audit.clone(),
            endpoint,
            client,
            clearing,
            wake,
        })
    }

    /// Returns the outbox channel that delivers this gateway's asynchronous
    /// answers: its client and the retry waits of `[xcpd]`.
    #[must_use]
    pub fn channel(&self) -> HttpChannel {
        HttpChannel {
            client: self.client.clone(),
            clearing: self.clearing.clone(),
            backoff: Backoff {
                initial: self.settings.delivery.initial_backoff,
                max: self.settings.delivery.max_backoff,
            },
        }
    }

    /// Returns the responder every answer names.
    fn responder(&self) -> Responder {
        Responder {
            device: self.settings.device.clone(),
            community: self.settings.community.clone(),
        }
    }

    /// Answers one request of media type `media` and body `body`, from
    /// `peer`.
    ///
    /// A request whose `ReplyTo` names an endpoint is the asynchronous
    /// exchange of ITI TF-2 V.5: the answer is settled and written to the
    /// outbox, whose sender posts it to the endpoint, and only then is the
    /// request accepted with `202` and no envelope (WS-Addressing 1.0 SOAP
    /// Binding §5.2.2: the response "SHOULD NOT" be the outbound message of
    /// the same exchange), so an accepted answer survives a restart.
    async fn answer(
        self: &Arc<Self>,
        media: Option<&str>,
        body: &[u8],
        peer: Option<SocketAddr>,
    ) -> Response {
        let received = match query::read(media, body) {
            Ok(received) => received,
            Err(refusal) => {
                tracing::warn!(refusal = %refusal, "an ITI-55 request is refused");
                return fault(Blame::Sender, &refusal.to_string());
            }
        };
        let call = self.call(&received, peer);
        let reply = received
            .reply_to
            .as_deref()
            .map(|reply_to| self.reply_endpoint(reply_to));
        if matches!(reply, Some(None)) {
            tracing::warn!(
                "an ITI-55 request is refused: its ReplyTo is no configured reply endpoint"
            );
            return fault(
                Blame::Sender,
                "the ReplyTo endpoint is not one this gateway answers",
            );
        }
        let reply = reply.flatten();
        let Ok(place) = self.audit.reserve() else {
            tracing::error!("an ITI-55 query is refused: its audit record has no room");
            if reply.is_some() {
                return fault(Blame::Receiver, "the audit record has no room");
            }
            return self.envelope(
                &received,
                &Outcome::Unable(vec![DetectedIssue::ResponderBusy]),
            );
        };
        if received.priority == Priority::Deferred {
            // NOTE: ITI TF-2 §3.55.4.1.3: FerroPIX does not offer the Deferred Response Option.
            let exchange = record(&call, &received, &[], AuditOutcome::MinorFailure);
            if place.record(std::slice::from_ref(&exchange)).await.is_err() {
                tracing::error!(
                    "an ITI-55 answer is withheld: its audit record could not be stored"
                );
                return fault(Blame::Receiver, "the audit record could not be stored");
            }
            return match answer::deferred_refused(&received, &self.responder()) {
                Ok(bytes) => soap(StatusCode::OK, bytes),
                Err(_) => fault(Blame::Receiver, "the answer could not be written"),
            };
        }
        let Some(endpoint) = reply else {
            return match self.concluded(&received, &call, place).await {
                Ok(bytes) => soap(StatusCode::OK, bytes),
                Err(_) => fault(Blame::Receiver, "the answer could not be written"),
            };
        };
        let Ok(bytes) = self.concluded(&received, &call, place).await else {
            return fault(Blame::Receiver, "the answer could not be written");
        };
        let message = Message {
            channel: Channel::Xcpd,
            destination: endpoint.to_string(),
            media_type: MEDIA_TYPE,
            payload: SecretString::from(String::from_utf8_lossy(&bytes).into_owned()),
            max_attempts: self.settings.delivery.attempts,
            subscription: None,
            consumer: None,
            carrying: None,
        };
        if let Err(error) = outbox::enqueue(self.store.pool(), self.store.sealer(), &message).await
        {
            tracing::error!(error = %ferrohealth_server::run::chain(&error), "an asynchronous ITI-55 answer could not be written to the outbox");
            return fault(Blame::Receiver, "the answer could not be queued");
        }
        self.wake.now();
        StatusCode::ACCEPTED.into_response()
    }

    /// Settles `received`, stores its audit record in `place`, and returns
    /// the answer: Case 5 when the record could not be stored.
    async fn concluded(
        &self,
        received: &ReceivedQuery,
        call: &Call,
        place: Place,
    ) -> std::io::Result<Vec<u8>> {
        let settled = self.settle(received).await;
        let patients: Vec<Identifier> = match &settled {
            Outcome::Matched(candidates) => candidates
                .iter()
                .map(|candidate| {
                    let (system, value) = person::patient_id(candidate);
                    Identifier { system, value }
                })
                .collect(),
            _ => Vec::new(),
        };
        let outcome = match &settled {
            Outcome::Unable(_) => AuditOutcome::MinorFailure,
            _ => AuditOutcome::Success,
        };
        let exchange = record(call, received, &patients, outcome);
        if place.record(std::slice::from_ref(&exchange)).await.is_err() {
            tracing::error!("an ITI-55 answer is withheld: its audit record could not be stored");
            return answer::envelope(
                received,
                &self.responder(),
                &Outcome::Unable(vec![DetectedIssue::InternalError]),
            );
        }
        answer::envelope(received, &self.responder(), &settled)
    }

    /// Returns `reply_to` as a URL when it starts with a configured reply
    /// endpoint.
    fn reply_endpoint(&self, reply_to: &str) -> Option<url::Url> {
        // NOTE: a ReplyTo that is no URL names no endpoint this gateway can post to.
        let endpoint = url::Url::parse(reply_to).ok()?;
        self.settings
            .delivery
            .endpoints
            .iter()
            .any(|prefix| endpoint.as_str().starts_with(prefix.as_str()))
            .then_some(endpoint)
    }

    /// Settles the case of `received`.
    async fn settle(&self, received: &ReceivedQuery) -> Outcome {
        let admitted = received
            .sender_community
            .as_ref()
            .is_some_and(|community| self.settings.initiating.contains(community));
        if !admitted {
            tracing::warn!(
                "an ITI-55 query from an initiating community not configured is answered with Case 5"
            );
            return Outcome::Unable(vec![DetectedIssue::AnswerNotAvailable]);
        }
        if received
            .target_community
            .as_ref()
            .is_some_and(|target| *target != self.settings.community)
        {
            tracing::info!("an ITI-55 query targeted at another community is answered with Case 5");
            return Outcome::Unable(Vec::new());
        }
        match self.discover(received).await {
            Ok(settled) => settled,
            Err(error) => {
                tracing::error!(error = %ferrohealth_server::run::chain(&error), "an ITI-55 query could not be answered");
                Outcome::Unable(vec![DetectedIssue::InternalError])
            }
        }
    }

    /// Finds the persons `received` names, in one read-only snapshot.
    async fn discover(&self, received: &ReceivedQuery) -> Result<Outcome, XcpdError> {
        let mut snapshot = self.snapshot().await?;
        let mut persons: BTreeSet<Uuid> = BTreeSet::new();
        for identifier in &received.parameters.ids {
            let system = identifier.authority().urn();
            let ask = xref::Ask {
                system: &system,
                value: identifier.value().expose_secret(),
                targets: &[],
                pseudonyms: false,
            };
            match xref::query(&mut snapshot, &self.store, &ask).await?.lookup {
                Lookup::Found(reference) => {
                    persons.insert(reference.person.uuid());
                }
                Lookup::Ambiguous { .. } => {
                    snapshot.commit().await.map_err(store)?;
                    return Ok(Outcome::Unable(vec![DetectedIssue::AnswerNotAvailable]));
                }
                Lookup::NotFound | Lookup::UnknownDomain => {}
            }
        }
        let parameters = &received.parameters;
        let mut wanted: Vec<Uuid> = persons.into_iter().collect();
        let mut short = false;
        if wanted.is_empty() && !parameters.names.is_empty() && parameters.birth_time.is_some() {
            let matched = crate::pdqm::matching::run(
                &mut snapshot,
                self.store.sealer(),
                &self.scorer,
                &self.blocking,
                &person::input(parameters),
            )
            .await?;
            let minimum = parameters.minimum_degree_match.map(f64::from);
            let kept: Vec<_> = matched
                .found
                .into_iter()
                .filter(|found| minimum.is_none_or(|minimum| found.score * 100.0 >= minimum))
                .collect();
            wanted = kept
                .iter()
                .filter(|found| matches!(found.grade, Grade::Certain | Grade::Probable))
                .map(|found| found.person)
                .collect();
            short = wanted.is_empty() && kept.iter().any(|found| found.grade == Grade::Possible);
        }
        let candidates = self.candidates(&mut snapshot, &wanted).await?;
        snapshot.commit().await.map_err(store)?;
        if !candidates.is_empty() {
            return Ok(Outcome::Matched(candidates));
        }
        let asked = if short {
            requested(parameters)
        } else {
            Vec::new()
        };
        Ok(if asked.is_empty() {
            Outcome::NoMatch
        } else {
            Outcome::MoreAttributes(asked)
        })
    }

    /// Returns the `RegistrationEvent` patient of each person of `ids` that
    /// holds an identifier in `[xcpd] domains`, in order.
    async fn candidates(
        &self,
        snapshot: &mut Transaction<'static, Postgres>,
        ids: &[Uuid],
    ) -> Result<Vec<Candidate>, XcpdError> {
        if ids.is_empty() {
            return Ok(Vec::new());
        }
        let persons = patient::persons(&mut *snapshot, ids).await?;
        let mut seen = BTreeSet::new();
        let active: Vec<Person> = ids
            .iter()
            .filter_map(|id| persons.get(id))
            .map(|person| Person {
                id: person.survivor.unwrap_or(person.id),
                survivor: None,
            })
            .filter(|person| seen.insert(person.id))
            .collect();
        let mut patients =
            patient::patients(&mut *snapshot, self.store.sealer(), &self.master, &active).await?;
        Ok(active
            .iter()
            .filter_map(|person| patients.remove(&person.id))
            .filter_map(|patient| {
                person::candidate(&patient, &self.settings.community, &self.settings.domains)
            })
            .collect())
    }

    /// Returns who called and where: the initiating gateway, named by its
    /// `ReplyTo` for an asynchronous exchange (ITI TF-2 §3.55.5.1.2) and by
    /// its community otherwise, at its network address.
    fn call(&self, received: &ReceivedQuery, peer: Option<SocketAddr>) -> Call {
        let who = received
            .reply_to
            .clone()
            .or_else(|| received.sender_community.as_ref().map(ToString::to_string))
            .or_else(|| {
                received
                    .sender_device
                    .as_ref()
                    .map(ihe_iti::xcpd::identifier::Oid::urn)
            })
            .unwrap_or_else(|| String::from("unknown"));
        Call {
            client: Peer {
                who,
                network: peer.map_or_else(
                    || self.endpoint.clone(),
                    |peer| NetworkAddress::Ip(peer.ip()),
                ),
            },
            on_behalf: OnBehalfOf::System,
            endpoint: self.endpoint.clone(),
            request_id: Some(received.message_id.clone()),
        }
    }

    /// Returns the answer of `settled` to `received`.
    fn envelope(&self, received: &ReceivedQuery, settled: &Outcome) -> Response {
        match answer::envelope(received, &self.responder(), settled) {
            Ok(bytes) => soap(StatusCode::OK, bytes),
            Err(_) => fault(Blame::Receiver, "the answer could not be written"),
        }
    }

    /// Opens a read-only transaction that sees one snapshot of the store.
    async fn snapshot(&self) -> Result<Transaction<'static, Postgres>, XcpdError> {
        self.store.snapshot().await.map_err(store)
    }
}

/// Returns the router of `POST {XCPD}`.
pub fn routes(gateway: Gateway) -> Router {
    Router::new()
        .route(XCPD, post(received))
        .with_state(Arc::new(gateway))
}

/// `POST {base}/xcpd`.
async fn received(State(gateway): State<Arc<Gateway>>, request: Request) -> Response {
    let (parts, body) = request.into_parts();
    let peer = parts
        .extensions
        .get::<ConnectInfo<SocketAddr>>()
        .map(|ConnectInfo(address)| *address);
    let Ok(body) = axum::body::to_bytes(body, query::LIMIT).await else {
        tracing::warn!(
            "an ITI-55 request is refused: its body exceeds the limit or did not arrive"
        );
        return fault(
            Blame::Sender,
            "the request body exceeds the limit or did not arrive",
        );
    };
    let media = parts
        .headers
        .get(header::CONTENT_TYPE)
        .and_then(|value| value.to_str().ok());
    gateway.answer(media, &body, peer).await
}

/// Returns the record of `received`, answered with `patients`.
fn record(
    call: &Call,
    received: &ReceivedQuery,
    patients: &[Identifier],
    outcome: AuditOutcome,
) -> ihe_atna::balp::Exchange {
    let community = received.sender_community.as_ref().map(ToString::to_string);
    records::xcpd_query(
        call,
        SecretString::from(received.query_by_parameter.expose_secret().to_owned()),
        community.as_deref(),
        patients,
        outcome,
    )
}

/// Returns the scored attributes of the query that `parameters` leaves out,
/// which Case 3 asks for (ITI TF-2 §3.55.4.2.2.6).
fn requested(parameters: &query::Parameters) -> Vec<RequestedAttribute> {
    [
        (
            parameters.gender.is_none(),
            RequestedAttribute::AdministrativeGender,
        ),
        (
            parameters.addresses.is_empty(),
            RequestedAttribute::PatientAddress,
        ),
        (
            parameters.telecom.is_empty(),
            RequestedAttribute::PatientTelecom,
        ),
        (
            parameters.mothers_maiden_name.is_none(),
            RequestedAttribute::MothersMaidenName,
        ),
    ]
    .into_iter()
    .filter_map(|(missing, attribute)| missing.then_some(attribute))
    .collect()
}

/// Returns a SOAP answer of `status` with `bytes`.
fn soap(status: StatusCode, bytes: Vec<u8>) -> Response {
    let mut response = Response::new(Body::from(bytes));
    *response.status_mut() = status;
    response.headers_mut().insert(
        header::CONTENT_TYPE,
        http::HeaderValue::from_static(MEDIA_TYPE),
    );
    response
}

/// Returns the SOAP 1.2 fault of `blame` with `reason`: `400` for the
/// sender's fault and `500` for the receiver's (SOAP 1.2 Part 2 §7.5.1.2).
fn fault(blame: Blame, reason: &str) -> Response {
    let status = match blame {
        Blame::Sender => StatusCode::BAD_REQUEST,
        Blame::Receiver => StatusCode::INTERNAL_SERVER_ERROR,
    };
    match answer::fault(blame, reason) {
        Ok(bytes) => soap(status, bytes),
        Err(_) => status.into_response(),
    }
}

/// Why a query could not be answered.
///
/// No variant carries a value from the request or the store.
#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum XcpdError {
    /// A statement on the store failed, or a sealed identifier did not open.
    #[error("the store could not be read")]
    Store(#[from] StoreError),
    /// Stored demographics are no `Patient`.
    #[error("the stored demographics could not be read")]
    Demographics(#[from] DemographicsError),
    /// The match could not be run.
    #[error("the match could not be run")]
    Match(#[from] PdqError),
}

/// Wraps a driver error.
fn store(source: sqlx::Error) -> XcpdError {
    XcpdError::Store(source.into())
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;
    use std::time::Duration;

    use ferrohealth_config::tls::TlsClientSection;
    use ferrohealth_server::tls_client::TlsClient;
    use ferropix_testkit::tls::{ClientAuth, FAMILY_OFFER, Keys, KxPeer, Pki};
    use http::StatusCode;
    use ihe_iti::xcpd::discovery::RequestedAttribute;
    use ihe_iti::xcpd::responding::query::Parameters;
    use tokio_rustls::rustls::NamedGroup;
    use tokio_rustls::rustls::crypto::aws_lc_rs::kx_group;

    use crate::config::section::xcpd::Delivery;

    use super::{delivery_client, requested};

    #[test]
    fn the_vendored_soap_binding_holds_the_section_the_gateway_cites() {
        let path = concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../docs/specs/w3c-ws-addressing/ws-addr-soap-1.0.html"
        );
        let text = std::fs::read_to_string(path).expect("the vendored Recommendation reads");
        assert!(text.contains("5.2.2 SOAP 1.2"), "§5.2.2 is in the text");
        assert!(
            text.contains("SHOULD NOT"),
            "§5.2.2 says the response SHOULD NOT be the outbound message"
        );
    }

    #[test]
    fn case_three_asks_for_the_scored_attributes_the_query_left_out() {
        assert_eq!(
            vec![
                RequestedAttribute::AdministrativeGender,
                RequestedAttribute::PatientAddress,
                RequestedAttribute::PatientTelecom,
                RequestedAttribute::MothersMaidenName,
            ],
            requested(&Parameters::default())
        );
        let full = Parameters {
            gender: Some(String::from("F")),
            telecom: vec![String::from("tel:+31301234567")],
            ..Parameters::default()
        };
        assert_eq!(
            vec![
                RequestedAttribute::PatientAddress,
                RequestedAttribute::MothersMaidenName,
            ],
            requested(&full)
        );
    }

    /// The delivery client, trusting the certificate of `peer` with no
    /// revocation check (the test CA publishes no revocation service), after one
    /// call to `peer`; returns the answer's status and the group it agreed on.
    /// The client presents the one-file client `identity` when one is given.
    async fn agreed_by_the_delivery_client(
        peer: &KxPeer,
        identity: Option<&str>,
    ) -> (StatusCode, Option<NamedGroup>) {
        let dir = tempfile::tempdir().expect("a directory");
        let roots = dir.path().join("roots.pem");
        std::fs::write(&roots, peer.certificate()).expect("the root is written");
        let identity = identity.map(|pem| {
            let path = dir.path().join("identity.pem");
            std::fs::write(&path, pem).expect("the identity is written");
            path
        });
        let section = TlsClientSection {
            trust_roots_without_revocation_file: Some(roots),
            client_identity_file: identity,
            ..TlsClientSection::default()
        };
        let delivery = Delivery {
            endpoints: Vec::new(),
            attempts: 1,
            initial_backoff: Duration::from_secs(1),
            max_backoff: Duration::from_secs(1),
            timeout: Duration::from_secs(10),
            tls: Arc::new(TlsClient::read("xcpd.tls", &section).expect("the root reads")),
        };
        let (client, check) = delivery_client(&delivery).expect("the client builds");
        assert!(
            check.is_none(),
            "the test CA is trusted with no revocation check"
        );
        let answer = client
            .post(format!("https://localhost:{}/", peer.address().port()))
            .send()
            .await
            .expect("the peer answers");
        (
            answer.status(),
            peer.agreed(0).expect("the connection is recorded"),
        )
    }

    #[tokio::test]
    async fn the_delivery_client_prefers_x25519mlkem768() {
        let peer = KxPeer::start(vec![kx_group::X25519, kx_group::X25519MLKEM768])
            .expect("the peer starts");
        assert_eq!(
            (StatusCode::NO_CONTENT, Some(NamedGroup::X25519MLKEM768)),
            agreed_by_the_delivery_client(&peer, None).await
        );
        assert_eq!(Ok(FAMILY_OFFER.to_vec()), peer.offered(0));
    }

    #[tokio::test]
    async fn the_delivery_client_connects_to_a_classical_only_peer() {
        let peer = KxPeer::start(vec![kx_group::X25519]).expect("the peer starts");
        assert_eq!(
            (StatusCode::NO_CONTENT, Some(NamedGroup::X25519)),
            agreed_by_the_delivery_client(&peer, None).await
        );
    }

    // NOTE: RFC 9881 and draft-ietf-tls-mldsa-06 (IANA TLS SignatureScheme 0x0905); every key is
    // ML-DSA-65 and the peer requires a client certificate, so both CertificateVerify signatures are ML-DSA.
    #[tokio::test]
    async fn the_delivery_client_verifies_an_ml_dsa_chain_and_presents_an_ml_dsa_identity() {
        let pki = Pki::generate(Keys::MlDsa65).expect("the ML-DSA material");
        let peer = KxPeer::serving(
            &pki,
            vec![kx_group::X25519MLKEM768, kx_group::X25519],
            ClientAuth::Required,
        )
        .expect("the peer starts");
        assert_eq!(
            (StatusCode::NO_CONTENT, Some(NamedGroup::X25519MLKEM768)),
            agreed_by_the_delivery_client(&peer, Some(&pki.client_identity())).await
        );
    }

    // NOTE: RFC 9881 and draft-ietf-tls-mldsa-06; on Linux rustls-platform-verifier reads only
    // SSL_CERT_FILE when it is set, so the case runs its client in a child process with it set.
    #[cfg(target_os = "linux")]
    mod platform_root {
        use std::sync::Arc;
        use std::time::Duration;

        use ferrohealth_config::tls::TlsClientSection;
        use ferrohealth_server::tls_client::TlsClient;
        use ferropix_testkit::tls::{ClientAuth, Keys, KxPeer, Pki};
        use http::StatusCode;
        use tokio_rustls::rustls::crypto::aws_lc_rs::kx_group;

        use super::super::delivery_client;
        use crate::config::section::xcpd::Delivery;

        /// The full path of the case, which the child run names.
        const CASE: &str = "xcpd::tests::platform_root::the_delivery_client_verifies_an_ml_dsa_chain_to_a_platform_root";

        /// The variable that carries the stand-in's port to the child run.
        const PORT: &str = "FERROPIX_TEST_PLATFORM_ROOT_PORT";

        /// The child run: the delivery client with no trust roots of its
        /// own, so the chain goes to the platform verifier.
        async fn deliver_through_the_platform(port: &str) {
            let delivery = Delivery {
                endpoints: Vec::new(),
                attempts: 1,
                initial_backoff: Duration::from_secs(1),
                max_backoff: Duration::from_secs(1),
                timeout: Duration::from_secs(10),
                tls: Arc::new(
                    TlsClient::read("xcpd.tls", &TlsClientSection::default())
                        .expect("an empty section reads"),
                ),
            };
            let (client, _) = delivery_client(&delivery).expect("the client builds");
            let answer = client
                .post(format!("https://localhost:{port}/"))
                .send()
                .await
                .expect("the platform verifier admits the chain");
            assert_eq!(StatusCode::NO_CONTENT, answer.status());
        }

        /// Runs this case again as a child with `SSL_CERT_FILE` naming
        /// `root` and the stand-in on `port`; returns whether it passed.
        async fn child(root: std::path::PathBuf, port: u16) -> bool {
            let output = tokio::task::spawn_blocking(move || {
                std::process::Command::new(std::env::current_exe().expect("the test binary"))
                    .args([CASE, "--exact", "--nocapture", "--test-threads=1"])
                    .env("SSL_CERT_FILE", root)
                    .env_remove("SSL_CERT_DIR")
                    .env(PORT, port.to_string())
                    .output()
            })
            .await
            .expect("the child's task")
            .expect("the child runs");
            output.status.success() && String::from_utf8_lossy(&output.stdout).contains("1 passed")
        }

        // NOTE: RFC 9881; every key is ML-DSA-65, the root of the stand-in's chain admits it and another
        // ML-DSA-65 root refuses it, so the platform verifier read SSL_CERT_FILE and verified ML-DSA.
        #[tokio::test]
        #[expect(
            clippy::disallowed_methods,
            reason = "the parent test names the stand-in's port through the child process's environment"
        )]
        async fn the_delivery_client_verifies_an_ml_dsa_chain_to_a_platform_root() {
            if let Ok(port) = std::env::var(PORT) {
                deliver_through_the_platform(&port).await;
                return;
            }
            let pki = Pki::generate(Keys::MlDsa65).expect("the ML-DSA material");
            let other = Pki::generate(Keys::MlDsa65).expect("another ML-DSA authority");
            let dir = tempfile::tempdir().expect("a directory");
            for (name, root, admitted) in [
                ("root.pem", pki.authority(), true),
                ("other.pem", other.authority(), false),
            ] {
                let path = dir.path().join(name);
                std::fs::write(&path, root).expect("the root is written");
                let peer = KxPeer::serving(
                    &pki,
                    vec![kx_group::X25519MLKEM768, kx_group::X25519],
                    ClientAuth::None,
                )
                .expect("the peer starts");
                assert_eq!(admitted, child(path, peer.address().port()).await, "{name}");
                let seen = peer.connection(0).expect("the connection is recorded");
                assert_eq!(admitted, seen.answered, "{name}");
            }
        }
    }
}
