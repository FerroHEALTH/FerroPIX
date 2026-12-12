// SPDX-FileCopyrightText: Cadasto B.V.
// SPDX-License-Identifier: MIT OR Apache-2.0

//! XCPD, Cross-Community Patient Discovery (feature `xcpd`).
//!
//! The Initiating Gateway side of ITI-55, Cross Gateway Patient Discovery
//! (ITI TF-2 §3.55, Revision 20.1): a `PRPA_IN201305UV02` query sent to a
//! Responding Gateway in a SOAP 1.2 envelope with its WS-Addressing headers
//! (Appendix V), answered synchronously with a `PRPA_IN201306UV02` that
//! names, per matching record, the community that holds it.
//!
//! [`XcpdClient::discover`] asks one responding gateway by the shared patient
//! identifier (§3.55.1, the identifier mode; no demographics are sent) and
//! reads the answer into a [`discovery::Discovery`] for Cases 1 to 4 of
//! §3.55.4.2.3, or an [`error::XcpdError`] for Case 5, a SOAP fault, a
//! transport failure or an answer that does not hold to the transaction. A
//! deployment broadcasts by asking each gateway it knows; the client keeps no
//! state between requests and caches no correlation (§3.55.4.2.3.1 leaves
//! caching to the deployment, and no `CorrelationTimeToLive` is sent).
//!
//! The patient identifier is a directly identifying value. It travels only
//! in the request body to the responding gateway, which is the transaction's
//! purpose; every type that carries it, and every identifier an answer
//! returns, redacts it in `Debug`, and no error carries a value, the request
//! or the gateway's free text. A SAML 2.0 XUA assertion
//! ([`security::XuaAssertion`]) the deployment supplies rides in a
//! WS-Security header; the crate signs nothing. Each exchange can record
//! its ITI-55 audit message through an [`audit::AuditRecorder`] the
//! deployment routes to its audit repository (§3.55.5.1.1).
//!
//! The asynchronous and deferred exchanges (§3.55.6.2, Appendix V.5) are not
//! offered: the initiating gateway claims neither option (ITI TF-1 §27.2),
//! and every request asks for an immediate response.
//!
//! # Examples
//!
//! ```no_run
//! use std::time::Duration;
//!
//! use ferrohealth_smart::client::outbound::OutboundClient;
//! use ferrohealth_smart::config::TlsBuilder;
//! use ferrohealth_smart::config::endpoint::EndpointSection;
//! use ihe_iti::xcpd::XcpdClient;
//! use ihe_iti::xcpd::discovery::Discovery;
//! use ihe_iti::xcpd::identifier::{Oid, PatientIdentifier};
//! use ihe_atna::user::OnBehalfOf;
//! use ihe_iti::xcpd::request::{DiscoveryQuery, RespondingGateway};
//! use secrecy::SecretString;
//! use url::Url;
//!
//! # fn configured() -> (EndpointSection, &'static dyn TlsBuilder) {
//! #     unimplemented!("the product's configuration and its reader of TLS material")
//! # }
//! # async fn run() -> Result<(), Box<dyn std::error::Error>> {
//! // The gateway's endpoint table, whose `tls` names the Secure Node's
//! // client certificate and whose `url` is the gateway's SOAP endpoint.
//! let (endpoint, tls) = configured();
//! let client = XcpdClient::new(OutboundClient::build(&endpoint, "xcpd.endpoint", tls)?);
//! let gateway = RespondingGateway::new(
//!     Url::parse("https://xcpd.example.org/RespondingGateway")?,
//!     Oid::new("2.999.50.1")?,
//! )?;
//! let patient = PatientIdentifier::new(Oid::new("2.999.1")?, SecretString::from("9999"))?;
//! let query = DiscoveryQuery::new(Oid::new("2.999.40.1")?, patient);
//! let on_behalf = OnBehalfOf::System;
//! match client
//!     .discover(&gateway, &query, None, &on_behalf, Duration::from_secs(5))
//!     .await?
//! {
//!     Discovery::Matched(found) => {
//!         for record in found {
//!             let _community = record.community();
//!         }
//!     }
//!     Discovery::NoMatch => {}
//!     _ => {}
//! }
//! # Ok(())
//! # }
//! # fn main() {
//! #     let _pending = run();
//! # }
//! ```

pub mod audit;
pub mod discovery;
pub mod error;
pub mod identifier;
pub mod request;
pub mod responding;
mod response;
pub mod security;
mod v3;

use std::fmt;
use std::sync::Arc;
use std::time::Duration;

use ferrohealth_smart::client::outbound::OutboundClient;

use crate::soap;
use audit::{AuditEvent, AuditRecorder, EventOutcome, NetworkAccessPoint};
use discovery::Discovery;
use error::XcpdError;
use ihe_atna::balp::recording::{Late, Recorded, within};
use ihe_atna::user::OnBehalfOf;
use request::{DiscoveryQuery, Ids, RespondingGateway};
use security::XuaAssertion;

/// The WS-Security 1.0 extension namespace.
const WSSE: &str =
    "http://docs.oasis-open.org/wss/2004/01/oasis-200401-wss-wssecurity-secext-1.0.xsd";

/// The HL7 v3 namespace.
const HL7: &str = "urn:hl7-org:v3";

/// The WS-Addressing action of the request (§3.55.6.1.1).
const ACTION: &str = "urn:hl7-org:v3:PRPA_IN201305UV02:CrossGatewayPatientDiscovery";

/// The code system of the attributes a gateway asks for (§3.55.4.2.2.6).
const REQUEST_SYSTEM: &str = "1.3.6.1.4.1.19376.1.2.27.1";

/// The code system of the problems a gateway reports (§3.55.4.2.2.7).
const ISSUE_SYSTEM: &str = "1.3.6.1.4.1.19376.1.2.27.3";

/// The SOAP 1.2 media type of the request, with the action parameter of the
/// SOAP 1.2 HTTP binding (RFC 3902).
const SOAP_REQUEST: &str = "application/soap+xml; charset=UTF-8; action=\"urn:hl7-org:v3:PRPA_IN201305UV02:CrossGatewayPatientDiscovery\"";

/// An XCPD Initiating Gateway, the client side of ITI-55.
///
/// `Debug` shows whether the client carries a credential, never the
/// credential itself.
#[derive(Clone)]
pub struct XcpdClient {
    client: OutboundClient,
    audit: Option<Arc<dyn AuditRecorder>>,
}

impl XcpdClient {
    /// Creates a client sending through `client`, to the gateways on the
    /// origin of `client`'s URL.
    ///
    /// `client` carries the transport its endpoint table names: the mutual
    /// TLS of the ATNA Secure Node the actor is grouped with (ITI TF-1 Table
    /// 27.1.3-1), the trust roots of the network and the retry table. It
    /// follows no redirect: the request body holds the patient identifier,
    /// and a client that follows a `307` sends it wherever the gateway
    /// points.
    #[must_use]
    pub fn new(client: OutboundClient) -> Self {
        Self {
            client,
            audit: None,
        }
    }

    /// This client, recording the audit message of every exchange through
    /// `recorder` (§3.55.5.1.1).
    #[must_use]
    pub fn audited(mut self, recorder: Arc<dyn AuditRecorder>) -> Self {
        self.audit = Some(recorder);
        self
    }

    /// Asks `gateway` whether its community knows the patient `query` names
    /// (§3.55.4.1), with `assertion` in the WS-Security header when given, on
    /// behalf of `on_behalf`, whom an audited client's message names as its
    /// Human Requestor (§3.55.5.1.1).
    ///
    /// `timeout` bounds the whole exchange, from connecting until the answer
    /// is read, and an audited client's record of it ([`ihe_atna::balp::recording`]).
    ///
    /// # Errors
    /// [`XcpdError::ForeignGateway`] before anything is sent or recorded for
    /// a gateway off the client's origin; an [`XcpdError`] for Case 5 of
    /// §3.55.4.2.3, a SOAP fault, an HTTP status with no ITI-55 answer, a
    /// timeout, a transport failure, a credential that could not be had, and
    /// an answer that does not hold to ITI-55; when audited,
    /// [`XcpdError::Audit`] for an audit message the recorder refused, or
    /// did not accept within `timeout` for an exchange that succeeded.
    pub async fn discover(
        &self,
        gateway: &RespondingGateway,
        query: &DiscoveryQuery,
        assertion: Option<&XuaAssertion>,
        on_behalf: &OnBehalfOf,
        timeout: Duration,
    ) -> Result<Discovery, XcpdError> {
        // NOTE: no specification governs this: our own design, so the client's
        // credential and the patient identifier reach no gateway its table does not name.
        if gateway.endpoint().origin() != self.client.url().origin() {
            return Err(XcpdError::ForeignGateway);
        }
        let deadline = ihe_atna::balp::recording::deadline(timeout);
        let ids = Ids::fresh();
        let written = request::envelope(query, gateway, &ids, assertion)?;
        let answer = self.exchange(gateway, written.body, &ids, timeout).await;
        if let Some(recorder) = &self.audit {
            let event = AuditEvent {
                date_time: jiff::Timestamp::now(),
                outcome: match &answer {
                    Ok(_) => EventOutcome::Success,
                    Err(error) if error.status().is_some() => EventOutcome::MinorFailure,
                    Err(_) => EventOutcome::SeriousFailure,
                },
                process_id: std::process::id(),
                destination: audit::destination(gateway.endpoint()),
                destination_access_point: NetworkAccessPoint::of(gateway.endpoint()),
                query: written.query,
                home_community: query.community().cloned(),
                on_behalf: on_behalf.clone(),
            };
            // NOTE: ITI TF-2 §3.55.5.1, ITI TF-1 Table 27.1.3-1: the actor shall record the
            // exchange, so an answer whose audit message was not accepted is not used.
            match within(deadline, recorder.record(event)).await {
                Recorded::Refused(error) => return Err(XcpdError::Audit(error)),
                Recorded::Late if answer.is_ok() => {
                    return Err(XcpdError::Audit(audit::AuditError(Box::new(Late::new()))));
                }
                Recorded::Accepted | Recorded::Late => {}
            }
        }
        answer
    }

    /// Posts `body` to `gateway` and reads the answer.
    async fn exchange(
        &self,
        gateway: &RespondingGateway,
        body: Vec<u8>,
        ids: &Ids,
        timeout: Duration,
    ) -> Result<Discovery, XcpdError> {
        let answer = soap::post::<XcpdError>(
            &self.client,
            gateway.endpoint(),
            SOAP_REQUEST,
            &body,
            timeout,
            response::LIMIT,
            |request| request,
        )
        .await?;
        response::read(
            answer.status,
            answer.media.as_deref(),
            &answer.body,
            &ids.message_urn(),
        )
    }
}

impl fmt::Debug for XcpdClient {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("XcpdClient")
            .field("authorization", &self.client.authorization().is_some())
            .finish_non_exhaustive()
    }
}
