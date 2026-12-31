// SPDX-FileCopyrightText: Cadasto B.V.
// SPDX-License-Identifier: BUSL-1.1

//! The HL7 v2 face: one MLLP listener with ITI-8, ITI-9 and ITI-21 on the
//! store the FHIR face serves (`docs/architecture.md` §7).
//!
//! Each frame runs through FerroBRIDGE's `ferrobridge_hl7v2`: the MLLP
//! Release 1 codec and listener, the MSH-18 decoder and the positional
//! parser over the `hl7v2-types` tables, which answer a message they cannot
//! read with `AR` or `AE` themselves. A message they parse is then taken by
//! its sender, MSH-3 and MSH-4, which `[[hl7v2.senders]]` must name (a
//! message from another is acknowledged `AR` and not applied), and by its
//! type:
//!
//! - ADT^A01, A04, A05 and A08 ([`feed`]): ITI-8's add or revise (ITI TF-2
//!   §3.8.4.1), and ADT^A40, ITI-8's merge (§3.8.4.2), applied by the feed
//!   transaction an ITI-104 message goes through, acknowledged in original
//!   mode.
//! - QBP^Q23 ([`pix`]): ITI-9, answered with RSP^K23 from the
//!   cross-reference ITI-83 reads (§3.9.4).
//! - QBP^Q22 and QCN^J01 ([`pdq`]): ITI-21, answered with RSP^K22 from the
//!   search ITI-78 runs, with the continuation protocol (§3.21.4).
//!
//! Every other type is acknowledged `AR` with `ERR` code `200`. The other
//! way, [`crate::v2::notification`] writes ITI-10's ADT^A31 to each configured consumer
//! after a cross-reference change, which the outbox sender delivers. No byte of a
//! message reaches a log line: the span names MSH-10 and the type, and the
//! events the acknowledgment code.

mod application_code;
pub mod cursor;
pub mod feed;
pub mod pdq;
pub mod pix;
pub mod receipt;

use std::future::Future;
use std::net::SocketAddr;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use ferrobridge_hl7v2::ack::{Code, Error, Header, Severity};
use ferrobridge_hl7v2::decode::{self, Charset};
use ferrobridge_hl7v2::inbound::{self, Inbound, Received};
use ferrobridge_hl7v2::mllp::listener::{self, Connection, Handler, Timeouts};
use ferrobridge_hl7v2::mllp::{Codec, Malformed};
use ferrobridge_hl7v2::parse::Message;
use ferrobridge_hl7v2::parse::profile::Profile;
use ferrobridge_hl7v2::parse::structure::structure_declared;
use ferrohealth_health::registry::{Check, HealthIndicator, Outcome};
use ferrohealth_usage_report::window::Window;
use ihe_atna::balp::{NetworkAddress, Peer};
use ihe_atna::user::OnBehalfOf;
use tokio::net::TcpListener;
use tokio::sync::Semaphore;
use tracing::Instrument as _;
use url::Url;

use crate::audit::Audit;
use crate::audit::records::Call;
use crate::config::section::hl7v2::authority::Authorities;
use crate::config::section::hl7v2::{Hl7v2Settings, Sender};
use crate::config::section::matching::Matching;
use crate::config::section::profiles::Deprecated;
use crate::feed::Feeder;
use crate::hl7v2::cursor::Cursors;
use crate::pdqm::Supplier;
use crate::store::Store;
use crate::v2::stamped::Stamped;
use ferrobridge_hl7v2::parse::{ErrorCode, Location};
use ferrobridge_hl7v2::write::value::{Component, Field, Repetition, Segment};

/// The answer to one message: its acknowledgment code and its text, before
/// it is encoded in the message's character set.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Answer {
    /// MSA-1.
    pub code: Code,
    /// The answer's segments.
    pub text: String,
}

/// The face: what one frame's answer is built from.
#[derive(Debug)]
pub struct Face {
    /// The cross-reference store.
    store: Store,
    /// The feed transaction ITI-104 goes through.
    feeder: Feeder,
    /// The PDQm Supplier, whose search ITI-21 runs.
    supplier: Supplier,
    /// The audit trail.
    audit: Audit,
    /// The character set a message with an empty MSH-18 is read in.
    charset: Charset,
    /// The senders accepted.
    senders: Vec<Sender>,
    /// The namespace ids of the domains.
    authorities: Authorities,
    /// The continuation pointers of ITI-21.
    cursors: Cursors,
    /// The listener's own address, as the records name it.
    endpoint: NetworkAddress,
    /// The system of the Master Patient Identification Domain.
    master: String,
    /// The usage report's window each message is counted in.
    usage: Option<Arc<Window>>,
    /// The terminology server every v2 table value is translated on, with
    /// the PID-3 assigning authorities it resolved held across messages.
    terminology: ferrobridge_hl7v2::map::terminology::Terminology,
}

impl Face {
    /// Returns the face over `store` that `settings` describes, scoring with
    /// `matching`, answering a merged person by `deprecated`, recording to
    /// `audit`, at `public_base_url`.
    #[must_use]
    pub fn new(
        store: &Store,
        matching: &Matching,
        deprecated: Deprecated,
        public_base_url: &Url,
        audit: &Audit,
        settings: &Hl7v2Settings,
    ) -> Self {
        Self {
            store: store.clone(),
            feeder: Feeder::new(store.clone(), matching),
            supplier: Supplier::new(store.clone(), matching, deprecated, public_base_url),
            audit: audit.clone(),
            charset: settings.default_charset,
            senders: settings.senders.clone(),
            authorities: Authorities::new(&settings.namespaces),
            cursors: Cursors::default(),
            endpoint: NetworkAddress::Ip(settings.listen.ip()),
            master: public_base_url.as_str().trim_end_matches('/').to_owned(),
            usage: None,
            terminology: ferrobridge_hl7v2::map::terminology::Terminology::new(
                settings.terminology.clone(),
            ),
        }
    }

    /// Returns the face keeping its continuation pointers in `cursors`.
    #[must_use]
    pub fn with_cursors(mut self, cursors: Cursors) -> Self {
        self.cursors = cursors;
        self
    }

    /// Returns the face counting its messages in `usage`, the window the
    /// server's usage report takes.
    #[must_use]
    pub fn with_usage(mut self, usage: Arc<Window>) -> Self {
        self.usage = Some(usage);
        self
    }

    /// Answers one frame's bytes: the answer's bytes, or `None` when no
    /// header can be read to address one.
    pub async fn answer(&self, message: &[u8], connection: &Connection) -> Option<Vec<u8>> {
        let header = Header::from_bytes(message);
        let span = tracing::info_span!(
            "hl7v2_message",
            control_id = header.as_ref().and_then(Header::control_id),
            message_type = header.as_ref().and_then(Header::type_code),
        );
        let started = Instant::now();
        let answered = async {
            let stamped = Stamped::now();
            match inbound::receive(message, self.charset, structure_declared, stamped.stamp()) {
                Received::Unanswerable => {
                    tracing::warn!("the message names no readable header and is not answered");
                    None
                }
                Received::Answered { code, errors, .. } => {
                    tracing::info!(ack = code.as_str(), "answered before it was read");
                    self.unread(message, code, &errors, &stamped)
                        .map(|reply| (code, reply))
                }
                Received::Parsed(inbound) => {
                    let answer = self.settle(&inbound, message, connection, &stamped).await;
                    tracing::info!(ack = answer.code.as_str(), "message answered");
                    Some(encoded(&inbound, &answer, &stamped))
                }
            }
        }
        .instrument(span)
        .await;
        if let Some(usage) = &self.usage {
            crate::usage_report::record_message(
                usage,
                started.elapsed(),
                answered.as_ref().map(|(code, _)| *code),
            );
        }
        answered.map(|(_, reply)| reply)
    }

    /// Returns the bytes of the acknowledgment of a message answered before it
    /// was read, or `None` when no header can be read to address one.
    fn unread(
        &self,
        message: &[u8],
        code: Code,
        errors: &[Error],
        stamped: &Stamped,
    ) -> Option<Vec<u8>> {
        let (header, charset) = match decode::decode(message, self.charset) {
            Ok(decoded) => (Header::from_text(&decoded.text)?, decoded.charset),
            Err(_) => (Header::from_bytes(message)?, Charset::Ascii),
        };
        decode::encode(&acknowledge(&header, code, errors, stamped).text, charset).ok()
    }

    /// Answers one parsed message by its sender and type.
    async fn settle(
        &self,
        inbound: &Inbound,
        raw: &[u8],
        connection: &Connection,
        stamped: &Stamped,
    ) -> Answer {
        let message = inbound.parsed().message();
        let header = inbound.header();
        let Some(sender) = self.senders.iter().find(|sender| names(sender, message)) else {
            connection.refuse();
            return acknowledge(
                header,
                Code::Reject,
                &[fault(
                    ErrorCode::Application,
                    "the sending application and facility are not accepted",
                )],
                stamped,
            );
        };
        let call = self.call(sender, message, connection.peer());
        match (message.message_type(1), message.message_type(2)) {
            (Some("ADT"), Some("A01" | "A04" | "A05" | "A08")) => {
                feed::receive(
                    self,
                    inbound.parsed(),
                    header,
                    sender,
                    &call,
                    false,
                    stamped,
                )
                .await
            }
            (Some("ADT"), Some("A40")) => {
                feed::receive(self, inbound.parsed(), header, sender, &call, true, stamped).await
            }
            (Some("QBP"), Some("Q23")) => {
                pix::query(self, message, header, &call, &self.text(raw), stamped).await
            }
            (Some("QBP"), Some("Q22")) => {
                pdq::query(
                    self,
                    message,
                    header,
                    sender,
                    &call,
                    &self.text(raw),
                    stamped,
                )
                .await
            }
            (Some("QCN"), Some("J01")) => pdq::cancel(self, message, header, sender, stamped),
            // NOTE: ITI TF-2 §3.22.4.2.2.7 and Table 3.22-4: a Supplier answers a PV1 per patient and
            // searches at least one visit field, and FerroPIX keeps no visit data.
            (Some("QBP"), Some("ZV1")) => acknowledge(
                header,
                Code::Reject,
                &[fault(
                    ErrorCode::UnsupportedMessageType,
                    "ITI-22 is not answered: this Supplier keeps no visit data; query with ITI-21",
                )],
                stamped,
            ),
            _ => acknowledge(
                header,
                Code::Reject,
                &[fault(
                    ErrorCode::UnsupportedMessageType,
                    "the message type and trigger event are not ones this Manager answers",
                )],
                stamped,
            ),
        }
    }

    /// Returns the message text the records carry, decoded as the parser
    /// read it.
    fn text(&self, raw: &[u8]) -> String {
        decode::decode(raw, self.charset).map_or_else(
            |_| String::from_utf8_lossy(raw).into_owned(),
            |decoded| decoded.text,
        )
    }

    /// Returns the call the records of `sender`'s message name: the sender
    /// as the facility and application joined by `|` (ITI TF-2 §3.8.5.1.2,
    /// Source `UserID`), at the connection's `peer` address (the listener's
    /// own when the socket reported none), and MSH-10 as the request id.
    fn call(&self, sender: &Sender, message: &Message, peer: Option<SocketAddr>) -> Call {
        Call {
            client: Peer {
                who: sender_key(sender),
                network: client_network(peer, &self.endpoint),
            },
            on_behalf: OnBehalfOf::System,
            endpoint: self.endpoint.clone(),
            request_id: message.control_id().map(str::to_owned),
        }
    }
}

impl Handler for Face {
    async fn handle(&self, message: Vec<u8>, connection: &Connection) -> Option<Vec<u8>> {
        self.answer(&message, connection).await
    }

    fn malformed(&self, kind: Malformed, partial: &[u8]) -> Option<Vec<u8>> {
        let stamped = Stamped::now();
        let reply = Header::from_bytes(partial).map(|header| {
            let faults = [fault(ErrorCode::Application, kind.to_string())];
            acknowledge(&header, Code::Reject, &faults, &stamped)
                .text
                .into_bytes()
        });
        if let Some(usage) = &self.usage
            && reply.is_some()
        {
            crate::usage_report::record_message(usage, Duration::ZERO, Some(Code::Reject));
        }
        reply
    }
}

/// The network address a record names for the client at `peer`: its IP
/// address, or `endpoint`, the listener's, when the socket reported none,
/// as an HTTP call with no remote address names its endpoint's host.
fn client_network(peer: Option<SocketAddr>, endpoint: &NetworkAddress) -> NetworkAddress {
    peer.map_or_else(|| endpoint.clone(), |peer| NetworkAddress::Ip(peer.ip()))
}

/// Encodes `answer` in the character set of `message`; an answer that holds
/// a character the set lacks is replaced by an `AE` that says so.
fn encoded(inbound: &Inbound, answer: &Answer, stamped: &Stamped) -> (Code, Vec<u8>) {
    let charset = inbound.parsed().message().charset();
    if let Ok(bytes) = decode::encode(&answer.text, charset) {
        return (answer.code, bytes);
    }
    tracing::warn!("the answer holds a character the message's character set lacks");
    let fallback = acknowledge(
        inbound.header(),
        Code::Error,
        &[fault(
            ErrorCode::Application,
            "the answer holds a character the message's character set cannot carry",
        )],
        stamped,
    );
    let bytes =
        decode::encode(&fallback.text, charset).unwrap_or_else(|_| fallback.text.into_bytes());
    (fallback.code, bytes)
}

/// Returns the name a sender's records and receipts carry: its facility
/// and application joined by `|` (ITI TF-2 §3.8.5.1.2).
#[must_use]
pub fn sender_key(sender: &Sender) -> String {
    format!("{}|{}", sender.facility, sender.application)
}

/// Returns whether `sender` names the sending application and facility of
/// `message`: MSH-3 and MSH-4, each by its namespace id or universal id.
#[must_use]
pub fn names(sender: &Sender, message: &Message) -> bool {
    let named = |position: usize, wanted: &str| {
        message
            .header()
            .and_then(|header| header.field(position))
            .and_then(|field| field.repetitions().first())
            .is_some_and(|hd| {
                [1, 2].into_iter().any(|part| {
                    hd.component(part)
                        .and_then(|component| component.subcomponent(1))
                        == Some(wanted)
                })
            })
    };
    named(3, &sender.application) && named(4, &sender.facility)
}

/// Returns the acknowledgment of the message `header` opens: `ACK` with its
/// trigger event, MSA with `code`, and one `ERR` per fault.
///
/// It is in original mode whatever MSH-15 and MSH-16 ask for, where
/// `ferrobridge_hl7v2::ack::render` answers those in enhanced mode.
#[must_use]
pub fn acknowledge(header: &Header, code: Code, faults: &[Error], stamped: &Stamped) -> Answer {
    acknowledged(header, code, faults.iter().map(Segment::from), stamped)
}

/// Returns the acknowledgment [`acknowledge`] describes, with the `ERR` segments `errors`.
fn acknowledged(
    header: &Header,
    code: Code,
    errors: impl IntoIterator<Item = Segment>,
    stamped: &Stamped,
) -> Answer {
    // NOTE: ITI TF-2 §C.2.3: a transaction that does not require the enhanced mode "shall use
    // only original mode", and ITI-8, ITI-9 and ITI-21 do not.
    let type_code = header.type_code();
    let event = type_code
        .as_deref()
        .and_then(|joined| joined.split_once('^'))
        .map_or("", |(_, event)| event);
    let message_type = Repetition::from_iter([
        Component::from("ACK"),
        Component::from(event),
        Component::from("ACK"),
    ]);
    let mut segments = vec![
        header.reply(Field::from(message_type), stamped.stamp()),
        header.msa(code),
    ];
    segments.extend(errors);
    Answer {
        code,
        text: header.writer().message(&segments),
    }
}

/// A query response: its MSH-9, its code, its faults, the QAK-2 status and
/// the segments after the echoed QPD.
#[derive(Debug)]
pub struct Response<'a> {
    /// MSH-9: the message code, trigger event and structure.
    pub message_type: [&'static str; 3],
    /// MSA-1.
    pub code: Code,
    /// One `ERR` each.
    pub faults: &'a [Error],
    /// QAK-2, the query response status.
    pub status: &'a str,
    /// The segments after QPD.
    pub body: Vec<Segment>,
    /// The integration profile whose constraints the structure MSH-9
    /// declares is checked under, [`Profile::BASE`] for none.
    pub profile: &'static Profile,
}

/// Writes `response` to `message`, which `header` opens.
///
/// The segments are MSH, MSA, one ERR per fault, QAK with QPD-2 echoed, the
/// QPD echoed and the body (ITI TF-2 §3.9.4.2.2 and §3.21.4.2.2), checked
/// against the structure MSH-9 declares as `response.profile` constrains
/// it. A response that does not conform is answered `AE` instead.
#[must_use]
pub fn respond(
    header: &Header,
    message: &Message,
    response: Response<'_>,
    stamped: &Stamped,
) -> Answer {
    let writer = header.writer().with_profile(response.profile);
    let message_type = Repetition::from_iter(response.message_type);
    let mut segments = vec![
        header.reply(Field::from(message_type), stamped.stamp()),
        header.msa(response.code),
    ];
    segments.extend(response.faults.iter().map(Segment::from));
    let qpd = message
        .segments()
        .iter()
        .find(|segment| segment.id() == "QPD");
    let tag = qpd
        .and_then(|qpd| qpd.field(2))
        .map(|field| writer.echo(field, message.delimiters()))
        .transpose();
    let echoed = writer.echo_segment(message, "QPD");
    let (Ok(tag), Ok(echoed)) = (tag, echoed) else {
        return unwritten(header, stamped);
    };
    segments.push(Segment::new(
        "QAK",
        [tag.unwrap_or_default(), Field::from(response.status)],
    ));
    segments.extend(echoed);
    segments.extend(response.body);
    match writer.compose(&segments, structure_declared, message.charset()) {
        Ok(composed) => Answer {
            code: response.code,
            text: composed.into_text(),
        },
        Err(error) => {
            tracing::error!(error = %ferrohealth_server::run::chain(&error), "a query response does not conform to its structure");
            unwritten(header, stamped)
        }
    }
}

/// The `AE` that answers a message whose response could not be written.
fn unwritten(header: &Header, stamped: &Stamped) -> Answer {
    acknowledge(
        header,
        Code::Error,
        &[fault(
            ErrorCode::Application,
            "the response could not be written",
        )],
        stamped,
    )
}

/// An `ERR` at `location`, with a text that quotes nothing from the message.
#[must_use]
pub fn fault_at(location: Location, code: ErrorCode, text: impl Into<String>) -> Error {
    Error {
        severity: Severity::Error,
        locations: vec![location],
        code,
        text: text.into(),
    }
}

/// An `ERR` with no location, with a text that quotes nothing from the
/// message.
#[must_use]
pub fn fault(code: ErrorCode, text: impl Into<String>) -> Error {
    Error {
        severity: Severity::Error,
        locations: Vec::new(),
        code,
        text: text.into(),
    }
}

/// The `ERR` of severity `W` beside an `AA`: the part of the message at
/// `location` was left out, with a text that quotes nothing from it.
// NOTE: HL7 v2.5.1 §2.15.5.4: a warning says that the message was taken and something in it was not.
#[must_use]
pub fn warning_at(location: Location, code: ErrorCode, text: impl Into<String>) -> Error {
    Error {
        severity: Severity::Warning,
        ..fault_at(location, code, text)
    }
}

/// Returns the location of field `field` of the `sequence`th segment `id`,
/// narrowed to `repetition` and `component` when they are given.
#[must_use]
pub fn location(
    id: &str,
    sequence: usize,
    field: usize,
    repetition: Option<usize>,
    component: Option<usize>,
) -> Location {
    let mut location = Location::segment(id, sequence).with_field(field);
    location.repetition = repetition;
    location.component = component;
    location
}

/// Whether the MLLP listener's socket is accepting, the readiness indicator
/// of the face (`docs/architecture.md` §9).
#[derive(Debug, Clone, Default)]
pub struct Listening {
    /// Up while the listener accepts.
    up: Arc<AtomicBool>,
}

impl Listening {
    /// Returns whether the listener is accepting.
    #[must_use]
    pub fn is_up(&self) -> bool {
        self.up.load(Ordering::Acquire)
    }

    /// Records whether the listener is accepting.
    fn set(&self, up: bool) {
        self.up.store(up, Ordering::Release);
    }
}

impl HealthIndicator for Listening {
    fn name(&self) -> &'static str {
        ferropix_operator_api::health::MLLP_LISTENER
    }

    fn check(&self) -> Check<'_> {
        Box::pin(async move {
            if self.is_up() {
                Outcome::up()
            } else {
                Outcome::down("the MLLP listener is not accepting")
            }
        })
    }
}

/// How the MLLP listener runs.
#[derive(Debug, Clone)]
pub struct Listener {
    /// The frame codec, with its ceiling.
    pub codec: Codec,
    /// How long a connection and a frame may wait on the peer.
    pub timeouts: Timeouts,
    /// The permits an open connection holds, `max_connections` of them.
    pub connections: Arc<Semaphore>,
    /// How long the drain may take after the stop signal.
    pub drain: Duration,
}

impl Listener {
    /// Returns the listener `settings` describe, draining within `drain`,
    /// the HTTP server's drain window.
    #[must_use]
    pub fn of(settings: &Hl7v2Settings, drain: Duration) -> Self {
        Self {
            codec: Codec::new(settings.frame_limit),
            timeouts: Timeouts {
                idle: Some(settings.idle_timeout),
                frame: Some(settings.frame_timeout),
            },
            connections: Arc::new(Semaphore::new(settings.max_connections.get())),
            drain,
        }
    }
}

/// Serves `face` on an already-bound `socket` until `shutdown` completes,
/// then lets every connection finish the message it is answering within the
/// drain.
///
/// A message in flight when the signal arrives is applied and acknowledged;
/// a connection still open when the drain elapses is dropped, as the HTTP
/// server's are. `listening` reads up from the first accept until the
/// signal. While it accepts, the receipts past their retention are
/// pruned ([`receipt::start_pruning`]). A failed `accept` is logged and the listener goes on accepting
/// (`ferrobridge_hl7v2::mllp::listener::serve_with`). No specification
/// governs the drain: our own design.
pub async fn serve_until<F>(
    socket: TcpListener,
    face: Arc<Face>,
    listener: Listener,
    listening: Listening,
    shutdown: F,
) where
    F: Future<Output = ()> + Send + 'static,
{
    let pruning = receipt::start_pruning(face.store.pool().clone());
    let signalled = Arc::new(tokio::sync::Notify::new());
    let inner = Arc::clone(&signalled);
    let flag = listening.clone();
    listening.set(true);
    let server = listener::serve_with(
        socket,
        face,
        listener.codec,
        listener.timeouts,
        Arc::clone(&listener.connections),
        async move {
            shutdown.await;
            flag.set(false);
            inner.notify_one();
        },
    );
    let mut server = std::pin::pin!(server);
    let ended = tokio::select! {
        () = &mut server => true,
        () = signalled.notified() => false,
    };
    pruning.abort();
    if ended {
        listening.set(false);
        return;
    }
    if tokio::time::timeout(listener.drain, server).await.is_err() {
        tracing::warn!(
            drain_ms = listener.drain.as_millis(),
            "the MLLP drain did not finish in time; the remaining connections are dropped"
        );
    }
}

#[cfg(test)]
mod tests {
    use ferrobridge_hl7v2::ack::Code;
    use ferrobridge_hl7v2::decode::Charset;
    use ferrobridge_hl7v2::parse::lex::lex;

    #[test]
    fn a_record_names_the_peer_and_the_listener_only_when_no_peer_was_reported() {
        use ihe_atna::balp::NetworkAddress;
        let listener = NetworkAddress::Ip(std::net::IpAddr::from([10, 0, 0, 1]));
        let peer = std::net::SocketAddr::from(([192, 0, 2, 7], 40_001));
        assert_eq!(
            NetworkAddress::Ip(peer.ip()),
            super::client_network(Some(peer), &listener)
        );
        assert_eq!(listener, super::client_network(None, &listener));
    }

    use std::collections::BTreeMap;

    use ferrobridge_hl7v2::write;
    use fhir_types::codec::Value;

    use super::{Response, acknowledge, fault, fault_at, location, names, respond, sender_key};
    use crate::config::section::hl7v2::Sender;
    use crate::config::section::hl7v2::authority::Authorities;
    use crate::v2::pid::{self, Shown};
    use crate::v2::stamped::Stamped;
    use ferrobridge_hl7v2::ack::Header;
    use ferrobridge_hl7v2::parse::ErrorCode;
    use ferrobridge_hl7v2::parse::profile::{IHE_ITI_21, Profile};

    fn sender(application: &str, facility: &str) -> Sender {
        Sender {
            application: application.to_owned(),
            facility: facility.to_owned(),
            domain: String::from("urn:oid:2.999.1.1"),
        }
    }

    #[test]
    fn a_sender_is_named_by_the_namespace_or_universal_id_of_msh_3_and_msh_4() {
        let message = lex(
            "MSH|^~\\&|ADT^1.2.3^ISO|EAST|PIX|NORTH|20261025||ADT^A08^ADT_A01|M-2|P|2.5\r",
            Charset::Ascii,
        )
        .expect("the header lexes")
        .message;
        assert!(names(&sender("ADT", "EAST"), &message));
        assert!(names(&sender("1.2.3", "EAST"), &message));
        assert!(!names(&sender("ADT", "WEST"), &message));
        assert!(!names(&sender("LAB", "EAST"), &message));
        assert_eq!(sender_key(&sender("ADT", "EAST")), "EAST|ADT");
    }

    #[test]
    fn an_acknowledgment_names_the_trigger_event_and_echoes_msh_10() {
        let header =
            Header::from_text("MSH|^~\\&|ADT|EAST|PIX|NORTH|20261025||ADT^A01^ADT_A01|M-3|P|2.5\r")
                .expect("the header reads");
        let stamped = Stamped {
            control_id: String::from("ACK-3"),
            timestamp: String::from("20261025120000+0000"),
        };
        let answer = acknowledge(
            &header,
            Code::Reject,
            &[fault(ErrorCode::Application, "refused")],
            &stamped,
        );
        assert_eq!(answer.code, Code::Reject);
        assert_eq!(
            answer.text,
            "MSH|^~\\&|PIX|NORTH|ADT|EAST|20261025120000+0000||ACK^A01^ACK|ACK-3|P|2.5\rMSA|AR|M-3\rERR|||207^Application internal error^HL70357|E||||refused\r"
        );
    }

    #[test]
    fn an_acknowledgment_stays_in_original_mode_when_msh_15_and_msh_16_ask_for_another() {
        let stamped = stamp();
        for (accept, application) in [("AL", "NE"), ("AL", "AL"), ("NE", "NE"), ("ER", "")] {
            let header = Header::from_text(&format!(
                "MSH|^~\\&|ADT|EAST|PIX|NORTH|20261025||ADT^A01^ADT_A01|M-3|P|2.5|||{accept}|{application}\r"
            ))
            .expect("the header reads");
            for (code, expected) in [
                (Code::Accept, "\rMSA|AA|M-3\r"),
                (Code::Error, "\rMSA|AE|M-3\r"),
                (Code::Reject, "\rMSA|AR|M-3\r"),
            ] {
                let answer = acknowledge(&header, code, &[], &stamped);
                assert!(answer.text.contains(expected), "{}", answer.text);
            }
        }
    }

    const PIX_QUERY: &str = "MSH|^~\\&|PORTAL|NORTH|PIX|NORTH|20261025100000||QBP^Q23^QBP_Q21|Q-1|P|2.5\rQPD|IHE PIX Query|T-1|A\\S\\1^^^EAST&2.999.1.1&ISO|^^^&2.999.1.2&ISO\rRCP|I\r";

    fn stamp() -> Stamped {
        Stamped {
            control_id: String::from("ANSWER-1"),
            timestamp: String::from("20261025100001+0000"),
        }
    }

    #[test]
    fn a_pix_response_echoes_the_query_and_names_the_identifiers_pseudonymously() {
        let message = lex(PIX_QUERY, Charset::Ascii)
            .expect("the query lexes")
            .message;
        let header = Header::from_text(PIX_QUERY).expect("the header reads");
        let authorities = Authorities::new(&BTreeMap::from([(
            String::from("urn:oid:2.999.1.2"),
            String::from("WEST"),
        )]));
        let identifiers = [(String::from("urn:oid:2.999.1.2"), String::from("W-1"))];
        let answer = respond(
            &header,
            &message,
            Response {
                message_type: ["RSP", "K23", "RSP_K23"],
                code: Code::Accept,
                faults: &[],
                status: "OK",
                profile: &Profile::BASE,
                body: vec![pid::segment(
                    &authorities,
                    1,
                    &identifiers,
                    Shown::Pseudonymous,
                )],
            },
            &stamp(),
        );
        assert_eq!(answer.code, Code::Accept);
        assert_eq!(
            answer.text,
            "MSH|^~\\&|PIX|NORTH|PORTAL|NORTH|20261025100001+0000||RSP^K23^RSP_K23|ANSWER-1|P|2.5\r\
             MSA|AA|Q-1\r\
             QAK|T-1|OK\r\
             QPD|IHE PIX Query|T-1|A\\S\\1^^^EAST&2.999.1.1&ISO|^^^&2.999.1.2&ISO\r\
             PID|1||W-1^^^WEST&2.999.1.2&ISO||~^^^^^^S\r"
        );
    }

    #[test]
    fn an_error_response_carries_an_err_per_fault_before_the_qak() {
        let message = lex(PIX_QUERY, Charset::Ascii)
            .expect("the query lexes")
            .message;
        let header = Header::from_text(PIX_QUERY).expect("the header reads");
        let answer = respond(
            &header,
            &message,
            Response {
                message_type: ["RSP", "K23", "RSP_K23"],
                code: Code::Error,
                faults: &[fault_at(
                    location("QPD", 1, 3, Some(1), Some(4)),
                    ErrorCode::UnknownKeyIdentifier,
                    "a domain of QPD-3 is not recognized",
                )],
                status: "AE",
                profile: &Profile::BASE,
                body: Vec::new(),
            },
            &stamp(),
        );
        assert_eq!(answer.code, Code::Error);
        assert_eq!(
            answer.text,
            "MSH|^~\\&|PIX|NORTH|PORTAL|NORTH|20261025100001+0000||RSP^K23^RSP_K23|ANSWER-1|P|2.5\r\
             MSA|AE|Q-1\r\
             ERR||QPD^1^3^1^4|204^Unknown key identifier^HL70357|E||||a domain of QPD-3 is not recognized\r\
             QAK|T-1|AE\r\
             QPD|IHE PIX Query|T-1|A\\S\\1^^^EAST&2.999.1.1&ISO|^^^&2.999.1.2&ISO\r"
        );
    }

    /// The RSP^K22 of one found `patient`, written with the PDQ query's
    /// header.
    async fn pdq_answer(patient: &fhir_types::codec::Object) -> super::Answer {
        let query = "MSH|^~\\&|PORTAL|NORTH|PIX|NORTH|20261025100000||QBP^Q22^QBP_Q21|Q-2|P|2.5\rQPD|IHE PDQ Query|T-2|@PID.8^F\rRCP|I|1^RD\r";
        let message = lex(query, Charset::Ascii).expect("the query lexes").message;
        let header = Header::from_text(query).expect("the header reads");
        let authorities = Authorities::new(&BTreeMap::from([(
            String::from("urn:oid:2.999.1.1"),
            String::from("EAST"),
        )]));
        let identifiers = [(String::from("urn:oid:2.999.1.1"), String::from("E-1"))];
        let (_server, _stub, terminology) = pid::stub_terminology().await;
        respond(
            &header,
            &message,
            Response {
                message_type: ["RSP", "K22", "RSP_K21"],
                code: Code::Accept,
                faults: &[],
                status: "OK",
                profile: &IHE_ITI_21,
                body: vec![
                    pid::demographics(&authorities, 1, &identifiers, patient, &terminology)
                        .await
                        .expect("the Patient writes back"),
                    write::value::Segment::new("DSC", ["P-1", "I"]),
                ],
            },
            &stamp(),
        )
    }

    /// A found `Patient`, with a name when `named`.
    fn found(named: bool) -> fhir_types::codec::Object {
        let mut text = String::from(r#"{"gender": "female", "birthDate": "1980-02-29""#);
        if named {
            text.push_str(r#", "name": [{"family": "Family", "given": ["Given"]}]"#);
        }
        text.push('}');
        match Value::from_serde_json(serde_json::from_str(&text).expect("a JSON literal")) {
            Value::Object(object) => object,
            other => panic!("not an object: {other:?}"),
        }
    }

    #[tokio::test]
    async fn a_pdq_response_writes_each_patient_and_the_continuation_pointer() {
        let answer = pdq_answer(&found(true)).await;
        assert_eq!(answer.code, Code::Accept, "{}", answer.text);
        assert!(
            answer.text.ends_with(
                "QPD|IHE PDQ Query|T-2|@PID.8^F\rPID|1||E-1^^^EAST&2.999.1.1&ISO||Family^Given||19800229|F\rDSC|P-1|I\r"
            ),
            "{}",
            answer.text
        );
    }

    #[tokio::test]
    async fn a_pdq_response_that_does_not_conform_to_rsp_k21_is_answered_ae() {
        // NOTE: HL7 v2.5 PID-5 is required, and IHE ITI TF-2 §3.21.4.2.2 Table 3.21-6 keeps PID in
        // the query response group, so a PID with no name does not conform.
        let answer = pdq_answer(&found(false)).await;
        assert_eq!(answer.code, Code::Error, "{}", answer.text);
        assert!(
            answer.text.contains("the response could not be written"),
            "{}",
            answer.text
        );
    }
}
