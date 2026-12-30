// SPDX-FileCopyrightText: Cadasto B.V.
// SPDX-License-Identifier: BUSL-1.1

//! The outbox sender: one task that delivers every due message of the
//! outbox and retries a failed one with a doubling wait.
//!
//! An XCPD answer is abandoned once its attempts are spent. A message that says
//! who a person is, an ITI-93 message or an ITI-10 notification, is not: after the
//! attempts it is tried again at the longest wait until its recipient takes it
//! or an operator passes over it, and the subscriber's subscription says `error`
//! meanwhile (PMIR 1.6.0 §2:3.94.4.1.3). An ITI-93 message a subscriber answers with
//! `fatal-error` waits without another attempt until an operator decides on it. A
//! message of a channel that is switched off, or for a consumer the configuration no
//! longer names, waits for it to come back.
//!
//! The sender wakes when a message is written, when the next one falls due,
//! and at least every [`IDLE`]. Every [`PRUNE_EVERY`] it deletes the
//! delivered and abandoned messages older than the `[outbox]` retention,
//! never a pending one, and takes out each number that no longer has too many
//! holders ([`shared_number::settle`]). When the next one is due, and at least every
//! [`IDLE`], it takes out the identifiers whose period ended ([`ended::step`]). On `SIGTERM` it finishes the message in
//! flight and claims no other; the server waits for it within its drain
//! timeout, and a message it never reached stays in the outbox for the next
//! start. [`Backlog`] is its readiness indicator, and [`Behind`] names the
//! recipients that do not take their messages. An ITI-10 notification
//! goes over MLLP through `ferrobridge-hl7v2`'s sender ([`MllpChannel`]),
//! its acknowledgment read and checked (ITI TF-2 §3.10.4.1.2). An ITI-93
//! message to an endpoint under a `[[pmir.feed.consumers]]` prefix goes
//! through that Consumer's client, with its IUA token and its ATNA client
//! certificate (PMIR 1.6.0 §2:3.93.5). No specification governs the sender:
//! our own design.

mod ending;
mod feed;

use std::sync::Arc;
use std::time::Duration;

use ferrohealth_health::registry::{Check, HealthIndicator, Outcome};
use ferrohealth_server::revocation::Clearing;
use secrecy::ExposeSecret as _;
use tokio::sync::watch;

use crate::audit::Audit;
use crate::audit::records::{self, Identifier};
use crate::config::section::hl7v2::Consumer;
use crate::config::section::hl7v2::authority::Authorities;
use crate::config::section::outbox::Retention;
use crate::config::section::profiles::FeedConsumer;
use crate::feed::{ended, load};
use crate::store::channel_header::Headers;
use crate::store::outbox::{self, Channel, Claimed, LEASE, Next, Wake};
use crate::store::{Store, StoreError, shared_number};
use crate::v2::notification::{self, Acknowledged, Party};

/// The longest the sender sleeps without looking at the outbox.
pub const IDLE: Duration = Duration::from_secs(30);

/// The shortest the sender sleeps after a claim that took no row, so a row
/// that reads as due but cannot be claimed never makes it spin.
pub const NOTHING_CLAIMED: Duration = Duration::from_secs(1);

/// How often the sender prunes the settled messages past their retention.
pub const PRUNE_EVERY: Duration = Duration::from_secs(3600);

/// The waits of a message whose channel is switched off, or whose consumer the
/// configuration does not name, which waits for either to come back.
const SWITCHED_OFF: Backoff = Backoff {
    initial: Duration::from_secs(300),
    max: Duration::from_secs(300),
};

/// The rows one claim takes.
const BATCH: i64 = 16;

/// The wait before the first retry, and the longest between two, of a
/// channel's messages.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Backoff {
    /// The wait before the first retry.
    pub initial: Duration,
    /// The longest wait between two attempts.
    pub max: Duration,
}

impl Backoff {
    /// The wait after the `attempts`-th failed attempt: `initial` doubled per
    /// earlier failure, at most `max`.
    #[must_use]
    pub fn after(self, attempts: u32) -> Duration {
        let doublings = attempts.saturating_sub(1).min(32);
        self.initial
            .saturating_mul(2_u32.saturating_pow(doublings))
            .min(self.max)
    }
}

/// The HTTP delivery of one channel.
#[derive(Debug, Clone)]
pub struct HttpChannel {
    /// The client, with the channel's timeout and identity.
    pub client: reqwest::Client,
    /// The revocation clearing of the client's endpoints, held while the
    /// client is used.
    pub clearing: Option<Arc<Clearing>>,
    /// The retry waits.
    pub backoff: Backoff,
}

/// The HTTP delivery of the ITI-93 messages to PMIR subscribers.
#[derive(Debug, Clone)]
pub struct PmirChannel {
    /// The client of an endpoint under no Consumer's prefix, which presents
    /// no credential.
    pub client: reqwest::Client,
    /// The Patient Identity Consumers, each with the client that
    /// authenticates to it.
    pub consumers: Arc<[FeedConsumer]>,
    /// The retry waits.
    pub backoff: Backoff,
}

/// What the end of a subscription is recorded with ([`crate::store::ending`]).
#[derive(Debug, Clone)]
pub struct Ends {
    /// The audit trail that names an ended subscriber who is not told of an erasure.
    pub audit: Audit,
    /// The base URL of the server, which that record names.
    pub registry: url::Url,
}

/// The MLLP delivery of the ITI-10 notifications.
#[derive(Debug, Clone)]
pub struct MllpChannel {
    /// The consumers, each found by the name its notifications carry.
    pub consumers: Arc<[Consumer]>,
    /// The assigning authority of each domain, to read a notification back.
    pub authorities: Authorities,
    /// The largest acknowledgment one frame may carry.
    pub frame_limit: usize,
    /// The retry waits.
    pub backoff: Backoff,
    /// The audit trail each delivered notification is recorded on.
    pub audit: Audit,
}

/// The channels the sender delivers.
#[derive(Debug, Clone, Default)]
pub struct Channels {
    /// The XCPD asynchronous answers, when `[xcpd]` is on.
    pub xcpd: Option<HttpChannel>,
    /// The ITI-93 messages to PMIR subscribers, when `[pmir]` is on.
    pub pmir: Option<PmirChannel>,
    /// The ITI-10 notifications, when `[[hl7v2.consumers]]` names one.
    pub hl7v2: Option<MllpChannel>,
    /// What stops the sending to an ended subscription, also while `[pmir]` is off.
    pub ends: Option<Ends>,
}

impl Channels {
    /// The retry waits of `channel`, `None` for one that is switched off.
    fn backoff(&self, channel: Channel) -> Option<Backoff> {
        match channel {
            Channel::Xcpd => self.xcpd.as_ref().map(|xcpd| xcpd.backoff),
            Channel::Pmir => self.pmir.as_ref().map(|pmir| pmir.backoff),
            Channel::Hl7v2 => self.hl7v2.as_ref().map(|hl7v2| hl7v2.backoff),
        }
    }
}

/// Starts the sender over `store`, delivering through `channels` and pruning
/// by `retention`, woken by `wake`, until `stopped` is raised.
#[must_use]
pub fn start(
    store: Store,
    channels: Channels,
    retention: Retention,
    wake: Wake,
    stopped: watch::Receiver<bool>,
) -> tokio::task::JoinHandle<()> {
    tokio::spawn(run(store, channels, retention, wake, stopped))
}

/// The sender's loop.
async fn run(
    store: Store,
    channels: Channels,
    retention: Retention,
    wake: Wake,
    mut stopped: watch::Receiver<bool>,
) {
    let mut pruned: Option<tokio::time::Instant> = None;
    let mut ends = tokio::time::Instant::now();
    loop {
        if *stopped.borrow() {
            return;
        }
        if pruned.is_none_or(|at| at.elapsed() >= PRUNE_EVERY) {
            prune(&store, retention).await;
            settle(&store).await;
            pruned = Some(tokio::time::Instant::now());
        }
        // Read when it may be due alone, so that a feed that wakes the sender costs none.
        if ends <= tokio::time::Instant::now() {
            let next = ended::step(&store).await.unwrap_or_else(|error| {
                tracing::error!(error = %ferrohealth_server::run::chain(&error), "the identifiers whose period ended could not be read");
                None
            });
            ends = tokio::time::Instant::now() + next.unwrap_or(IDLE).min(IDLE);
        }
        let mut progressed = false;
        match outbox::claim(&store, BATCH, LEASE).await {
            Ok(claimed) => {
                progressed = !claimed.is_empty();
                for row in claimed {
                    deliver(&store, &channels, row).await;
                    if *stopped.borrow() {
                        tracing::info!("the outbox sender stops: the server is draining");
                        return;
                    }
                }
            }
            Err(error) => {
                tracing::error!(error = %ferrohealth_server::run::chain(&error), "the outbox could not be read");
            }
        }
        let next = match outbox::next_due(&store).await {
            Ok(next) => next,
            Err(error) => {
                tracing::error!(error = %ferrohealth_server::run::chain(&error), "the outbox could not be read");
                Next::default()
            }
        };
        if let Some(ends) = channels.ends.as_ref().filter(|_| next.over) {
            ending::end(&store, ends).await;
        }
        if next.load {
            match load::step(&store).await {
                Ok(true) => continue,
                Ok(false) => {}
                Err(error) => {
                    tracing::error!(error = %ferrohealth_server::run::chain(&error), "the pseudonyms that exist could not be written for a subscriber");
                }
            }
        }
        let until = ends.saturating_duration_since(tokio::time::Instant::now());
        let wait = wait_after(progressed, next.due).min(until);
        if wait.is_zero() {
            continue;
        }
        tokio::select! {
            () = tokio::time::sleep(wait) => {}
            () = wake.woken() => {}
            _ = stopped.wait_for(|stop| *stop) => return,
        }
    }
}

/// How long the sender sleeps before its next claim: until the next row
/// `due`, at most [`IDLE`], and at least [`NOTHING_CLAIMED`] unless the
/// last claim `progressed`, so only a claim that took rows is followed at
/// once by another.
fn wait_after(progressed: bool, due: Option<Duration>) -> Duration {
    let wait = due.unwrap_or(IDLE).min(IDLE);
    if progressed {
        wait
    } else {
        wait.max(NOTHING_CLAIMED)
    }
}

/// How long a due message may wait before the sender counts as stuck: a
/// lease and two idle wakes, past which a running sender has claimed it.
pub const STUCK: Duration = Duration::from_secs(LEASE.as_secs() + 2 * IDLE.as_secs());

/// The readiness indicator of the outbox sender's backlog.
///
/// It is down while a due message has waited past [`STUCK`], which a running
/// sender never lets happen. A recipient that refuses its messages leaves them
/// retried, never overdue, and [`Behind`] names it.
#[derive(Debug, Clone)]
pub struct Backlog {
    /// The store whose outbox is read.
    store: Store,
}

impl Backlog {
    /// The name the indicator answers under in the readiness document.
    pub const NAME: &str = ferropix_operator_api::health::FEED_SENDER;

    /// Returns the indicator of `store`'s outbox.
    #[must_use]
    pub fn new(store: Store) -> Self {
        Self { store }
    }
}

impl HealthIndicator for Backlog {
    fn name(&self) -> &'static str {
        Self::NAME
    }

    fn check(&self) -> Check<'_> {
        Box::pin(async move {
            match outbox::overdue(&self.store).await {
                Ok(Some(late)) if late > STUCK => Outcome::down(format!(
                    "a due outbox message has waited {} s; the sender claims none",
                    late.as_secs()
                )),
                Ok(_) => Outcome::up(),
                Err(error) => Outcome::down(format!(
                    "the outbox could not be read: {}",
                    ferrohealth_server::run::chain(&error)
                )),
            }
        })
    }
}

/// The readiness indicator of the recipients that are behind.
///
/// It is degraded while a PMIR subscriber or an HL7 v2 consumer did not take the
/// first message waiting for it, and names the one behind the longest. The
/// server serves on, so it stays ready.
#[derive(Debug, Clone)]
pub struct Behind {
    /// The store whose outbox is read.
    store: Store,
}

impl Behind {
    /// The name the indicator answers under in the readiness document.
    pub const NAME: &str = ferropix_operator_api::health::FEED_RECIPIENTS;

    /// Returns the indicator of the recipients of `store`'s outbox.
    #[must_use]
    pub fn new(store: Store) -> Self {
        Self { store }
    }
}

impl HealthIndicator for Behind {
    fn name(&self) -> &'static str {
        Self::NAME
    }

    fn check(&self) -> Check<'_> {
        Box::pin(async move {
            match outbox::behind(self.store.pool()).await {
                Ok(behind) => match behind.first() {
                    None => Outcome::up(),
                    Some(first) => Outcome::degraded(format!(
                        "{} recipients do not take their messages; {} is behind since {} with {} waiting",
                        behind.len(),
                        recipient(first),
                        first.since,
                        first.waiting
                    )),
                },
                Err(error) => Outcome::down(format!(
                    "the outbox could not be read: {}",
                    ferrohealth_server::run::chain(&error)
                )),
            }
        })
    }
}

/// Returns the name a recipient is shown by: the host of a subscriber's
/// endpoint, which may hold more in its query, or a consumer's name.
#[must_use]
pub fn recipient(behind: &outbox::Behind) -> String {
    if behind.subscription.is_none() {
        return behind.destination.clone();
    }
    url::Url::parse(&behind.destination)
        .ok()
        .and_then(|url| url.host_str().map(str::to_owned))
        .unwrap_or_else(|| String::from("a subscriber"))
}

/// Takes out each number few enough persons hold again to say who a record is
/// about.
async fn settle(store: &Store) {
    match shared_number::settle(store).await {
        Ok(0) => {}
        Ok(settled) => tracing::info!(
            settled,
            "numbers too many persons held count again: few hold them now"
        ),
        Err(error) => {
            tracing::error!(error = %ferrohealth_server::run::chain(&error), "the numbers many persons hold could not be counted");
        }
    }
}

/// Deletes every settled message past `retention`, a batch at a time.
async fn prune(store: &Store, retention: Retention) {
    let mut total: u64 = 0;
    loop {
        match outbox::prune(store, retention.keep, retention.batch).await {
            Ok(deleted) => {
                total = total.saturating_add(deleted);
                if deleted < u64::from(retention.batch) {
                    break;
                }
            }
            Err(error) => {
                tracing::error!(error = %ferrohealth_server::run::chain(&error), "the outbox could not be pruned");
                break;
            }
        }
    }
    if total > 0 {
        tracing::info!(
            deleted = total,
            "settled outbox messages past their retention are pruned"
        );
    }
}

/// Why a recipient did not take a message, in words that name no patient.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Failure {
    /// The message is tried again.
    Again(String),
    /// The recipient refuses the message as it is, so only an operator, or the
    /// subscriber's own enable, has it tried again.
    Refused(String),
}

impl From<String> for Failure {
    fn from(failure: String) -> Self {
        Self::Again(failure)
    }
}

/// Returns the headers `row` is sent with, `None` when it is not to be sent now.
///
/// It is asked right before each message, as a whole batch was claimed before the first one
/// went out and its subscription can have ended meanwhile (#1363).
async fn sending(store: &Store, channels: &Channels, row: &Claimed) -> Option<Headers> {
    let error = match crate::store::subscription::sending(store, row).await {
        Ok(Some(headers)) => return Some(headers),
        Ok(None) => {
            tracing::info!(row = %row.id, channel = row.channel.as_str(), "an outbox message is not sent: it no longer waits for its recipient there");
            return None;
        }
        Err(error) => error,
    };
    let retry = channels
        .backoff(row.channel)
        .unwrap_or(SWITCHED_OFF)
        .after(row.attempts.saturating_add(1));
    tracing::error!(row = %row.id, error = %ferrohealth_server::run::chain(&error), "whether an outbox message is to be sent still could not be read; it is asked again");
    let failure = "whether the message is to be sent still could not be read";
    if let Err(error) = outbox::failed(store, row.id, failure, Some(retry)).await {
        tracing::error!(row = %row.id, error = %ferrohealth_server::run::chain(&error), "the outcome of an outbox delivery could not be recorded; the row falls due again after its lease");
    }
    None
}

/// Delivers one claimed row and records how it went.
async fn deliver(store: &Store, channels: &Channels, row: Claimed) {
    let row = match readable(store, row).await {
        Ok(Some(row)) => row,
        Ok(None) => return,
        Err(error) => {
            tracing::error!(error = %ferrohealth_server::run::chain(&error), "whether a subscriber may read a pseudonym could not be asked; its message falls due again after its lease");
            return;
        }
    };
    let Some(headers) = sending(store, channels, &row).await else {
        return;
    };
    let (outcome, backoff) = match row.channel {
        Channel::Xcpd => match channels.xcpd.as_ref() {
            Some(channel) => (
                post(&channel.client, &row, http::HeaderMap::new())
                    .await
                    .map(drop)
                    .map_err(Failure::from),
                Some(channel.backoff),
            ),
            None => (
                Err(Failure::Again(String::from("the channel is switched off"))),
                None,
            ),
        },
        Channel::Pmir => match channels.pmir.as_ref() {
            Some(channel) => (
                feed::feed(channel, &row, &headers).await,
                Some(channel.backoff),
            ),
            None => (
                Err(Failure::Again(String::from("the channel is switched off"))),
                Some(SWITCHED_OFF),
            ),
        },
        Channel::Hl7v2 => match channels.hl7v2.as_ref().and_then(|channel| {
            let consumer = configured(channel, &row)?;
            Some((channel, consumer))
        }) {
            Some((channel, consumer)) => (
                notify(channel, consumer, &row).await.map_err(Failure::from),
                Some(channel.backoff),
            ),
            None => (
                Err(Failure::Again(String::from(
                    "no configured consumer has the notification's name",
                ))),
                Some(SWITCHED_OFF),
            ),
        },
    };
    let attempt = row.attempts.saturating_add(1);
    let recorded = match outcome {
        Ok(()) => {
            tracing::info!(row = %row.id, channel = row.channel.as_str(), attempt, "an outbox message is delivered");
            outbox::delivered(store, row.id).await
        }
        Err(Failure::Refused(failure)) => {
            tracing::error!(row = %row.id, channel = row.channel.as_str(), attempt, failure = %failure, "a recipient refuses a message for good; it waits for an operator");
            subscription_failed(store, &row, &failure).await;
            outbox::refused(store, row.id, &failure).await
        }
        Err(Failure::Again(failure)) => {
            let spent = attempt >= row.max_attempts;
            let retry = backoff
                .filter(|_| !spent || row.channel != Channel::Xcpd)
                .map(|backoff| backoff.after(attempt));
            if retry.is_some() && attempt == row.max_attempts {
                tracing::error!(row = %row.id, channel = row.channel.as_str(), attempt, failure = %failure, "a recipient does not take its messages; they wait until it does");
            } else if retry.is_some() {
                tracing::warn!(row = %row.id, channel = row.channel.as_str(), attempt, failure = %failure, "an outbox message is not delivered; it is tried again");
            } else {
                tracing::error!(row = %row.id, channel = row.channel.as_str(), attempt, failure = %failure, "an outbox message is abandoned after its last attempt");
            }
            if spent {
                subscription_failed(store, &row, &failure).await;
            }
            outbox::failed(store, row.id, &failure, retry).await
        }
    };
    if let Err(error) = recorded {
        tracing::error!(row = %row.id, error = %ferrohealth_server::run::chain(&error), "the outcome of an outbox delivery could not be recorded; the row falls due again after its lease");
    }
}

/// Returns `row` as its recipient may read it now.
///
/// A message with pseudonyms goes out without them when its subscription
/// carries them no more. When that leaves nothing to say, the row is settled and
/// `None` returned.
async fn readable(store: &Store, mut row: Claimed) -> Result<Option<Claimed>, StoreError> {
    let Some((carrying, subscription)) = row.carrying.take().zip(row.subscription) else {
        return Ok(Some(row));
    };
    if crate::store::subscription::carries(store, subscription, carrying.domain).await? {
        return Ok(Some(row));
    }
    let Some(without) = carrying.without else {
        outbox::withdrawn(store, row.id).await?;
        return Ok(None);
    };
    row.payload = without;
    Ok(Some(row))
}

/// Sets the subscription of an ITI-93 row to `error`, whose attempts are spent or
/// whose subscriber refused it.
///
/// It holds the latest failure, so the subscriber reads why it is behind (PMIR 1.6.0
/// §2:3.94.4.1.3).
async fn subscription_failed(store: &Store, row: &Claimed, failure: &str) {
    let Some(subscription) = row.subscription else {
        return;
    };
    let text = format!("an ITI-93 message could not be delivered: {failure}");
    match crate::store::subscription::failed(store, subscription, &text).await {
        Ok(true) => {
            tracing::warn!(subscription = %subscription, "a PMIR subscription is in error; its messages wait");
        }
        Ok(false) => {}
        Err(error) => {
            tracing::error!(subscription = %subscription, error = %ferrohealth_server::run::chain(&error), "a PMIR subscription could not be set to error");
        }
    }
}

/// Returns the consumer the configuration gives the row's name to.
fn configured<'c>(channel: &'c MllpChannel, row: &Claimed) -> Option<&'c Consumer> {
    let name = row.consumer.as_deref().unwrap_or(row.destination.as_str());
    channel
        .consumers
        .iter()
        .find(|consumer| consumer.name == name)
}

/// Sends the row's ITI-10 notification to `consumer` over MLLP and reads
/// the acknowledgment: `AA` for this notification is delivered, anything
/// else a failure named by its kind, never the message's content.
///
/// The audit place is taken before the send, so a full spool keeps the
/// notification in the outbox, and the record is stored once the consumer
/// answered, `AA` a success and another code a minor failure (ITI TF-2
/// §3.10.5.1.1). A consumer that never answered received nothing to audit;
/// no specification governs that choice: our own design.
async fn notify(channel: &MllpChannel, consumer: &Consumer, row: &Claimed) -> Result<(), String> {
    let text = row.payload.expose_secret();
    let Some(written) = notification::read(text, &channel.authorities) else {
        return Err(String::from("the notification does not read back"));
    };
    let place = channel
        .audit
        .reserve()
        .map_err(|_full| String::from("the audit spool has no room for the record"))?;
    let timeouts = ferrobridge_hl7v2::mllp::sender::SendTimeouts {
        connect: consumer.connect_timeout.get(),
        reply: consumer.reply_timeout.get(),
    };
    let reply = ferrobridge_hl7v2::mllp::sender::send(
        consumer.address.as_str(),
        text.as_bytes(),
        ferrobridge_hl7v2::mllp::Codec::new(channel.frame_limit),
        timeouts,
    )
    .await
    .map_err(|error| sent_failure(&error))?;
    let answered = notification::acknowledged(&reply, &written.control_id);
    let outcome = if answered == Acknowledged::Accepted {
        ihe_atna::balp::Outcome::Success
    } else {
        ihe_atna::balp::Outcome::MinorFailure
    };
    let identifiers: Vec<Identifier> = written
        .identifiers
        .iter()
        .map(|(system, value)| Identifier {
            system: system.clone(),
            value: secrecy::SecretString::from(value.clone()),
        })
        .collect();
    let destination = Party {
        application: &consumer.application,
        facility: &consumer.facility,
    };
    let host = consumer
        .address
        .rsplit_once(':')
        .map_or(consumer.address.as_str(), |(host, _port)| host);
    let exchange = records::pix_update_notification(
        ihe_atna::balp::Peer {
            who: destination.audit_id(),
            network: ihe_atna::balp::NetworkAddress::host(host),
        },
        &written.control_id,
        &identifiers,
        outcome,
    );
    if let Err(error) = place.record_sent(&exchange).await {
        tracing::error!(consumer = %consumer.name, error = %ferrohealth_server::run::chain(&error), "the audit record of an ITI-10 notification could not be stored");
    }
    match answered {
        Acknowledged::Accepted => Ok(()),
        Acknowledged::Refused(code) => Err(format!("the consumer acknowledged {code}")),
        Acknowledged::Unrelated(why) => Err(why.to_owned()),
    }
}

/// The failure text of an MLLP send that returned no reply, by its kind.
fn sent_failure(error: &ferrobridge_hl7v2::mllp::sender::SendError) -> String {
    use ferrobridge_hl7v2::mllp::sender::SendError;
    match error {
        SendError::Refused(_) => String::from("the consumer refused the connection"),
        SendError::PeerCertificate(_) => {
            String::from("the certificate of the consumer is not accepted")
        }
        SendError::CertificateRefused(_) => {
            String::from("the consumer does not accept our certificate")
        }
        SendError::Handshake(_) => String::from("the TLS handshake with the consumer failed"),
        SendError::ConnectTimedOut { .. } => String::from("the connection timed out"),
        SendError::ReplyTimedOut { .. } => String::from("the acknowledgment timed out"),
        SendError::Closed | SendError::Truncated => {
            String::from("the consumer closed the connection before its acknowledgment")
        }
        SendError::TooLarge { .. } => String::from("the acknowledgment runs past the frame limit"),
        SendError::Malformed { .. } => String::from("the acknowledgment is no MLLP frame"),
        SendError::Unframable => String::from("the notification cannot be framed"),
        SendError::Connect(_) | SendError::Io(_) => String::from("the connection failed"),
    }
}

/// The answer `response` when it is a `2xx`, and anything else a failure named by
/// its status.
fn answered(response: reqwest::Response) -> Result<reqwest::Response, String> {
    let status = response.status();
    if status.is_success() {
        Ok(response)
    } else {
        Err(format!("the endpoint answered {status}"))
    }
}

/// The failure of a request that got no answer, by its kind.
fn unanswered(error: &reqwest::Error) -> String {
    if error.is_timeout() {
        String::from("the attempt timed out")
    } else if error.is_connect() {
        String::from("the endpoint refused the connection")
    } else {
        String::from("the request failed")
    }
}

/// Posts the row's payload to its destination through `client` with
/// `headers`, and returns the `2xx`: anything else is a failure named by its status or
/// its kind, never its body.
async fn post(
    client: &reqwest::Client,
    row: &Claimed,
    headers: http::HeaderMap,
) -> Result<reqwest::Response, String> {
    let sent = client
        .post(row.destination.as_str())
        .headers(headers)
        .header(http::header::CONTENT_TYPE, row.media_type.as_str())
        .body(row.payload.expose_secret().to_owned())
        .send()
        .await;
    match sent {
        Ok(response) => answered(response),
        Err(error) => Err(unanswered(&error)),
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use ferrobridge_hl7v2::mllp::sender::SendError;

    use super::{Backoff, IDLE, NOTHING_CLAIMED, sent_failure, wait_after};

    #[test]
    fn a_certificate_the_consumer_shows_and_we_refuse_is_named_without_its_cause() {
        let error = SendError::PeerCertificate(rustls::Error::InvalidCertificate(
            rustls::CertificateError::Expired,
        ));
        assert_eq!(
            "the certificate of the consumer is not accepted",
            sent_failure(&error)
        );
    }

    #[test]
    fn a_certificate_of_ours_the_consumer_refuses_is_named_without_its_cause() {
        let error = SendError::CertificateRefused(rustls::Error::AlertReceived(
            rustls::AlertDescription::UnknownCA,
        ));
        assert_eq!(
            "the consumer does not accept our certificate",
            sent_failure(&error)
        );
    }

    #[test]
    fn a_failed_tls_handshake_is_named_without_its_cause() {
        let error = SendError::Handshake(std::io::Error::other("consumer.example.org:2575"));
        assert_eq!(
            "the TLS handshake with the consumer failed",
            sent_failure(&error)
        );
    }

    #[test]
    fn the_wait_doubles_from_the_first_retry_up_to_its_bound() {
        let backoff = Backoff {
            initial: Duration::from_millis(100),
            max: Duration::from_millis(500),
        };
        assert_eq!(
            vec![100, 200, 400, 500, 500],
            (1..=5)
                .map(|attempt| u64::try_from(backoff.after(attempt).as_millis()).expect("small"))
                .collect::<Vec<_>>()
        );
    }

    #[test]
    fn a_claim_that_took_nothing_is_never_followed_at_once_by_another() {
        assert_eq!(NOTHING_CLAIMED, wait_after(false, Some(Duration::ZERO)));
    }

    #[test]
    fn a_claim_that_took_rows_is_followed_at_once_while_a_row_is_due() {
        assert_eq!(Duration::ZERO, wait_after(true, Some(Duration::ZERO)));
    }

    #[test]
    fn with_nothing_waiting_the_sender_sleeps_its_idle_wait() {
        assert_eq!(IDLE, wait_after(false, None));
        assert_eq!(IDLE, wait_after(true, None));
    }

    #[test]
    fn the_sender_sleeps_until_the_next_row_falls_due_within_its_idle_wait() {
        assert_eq!(
            Duration::from_secs(7),
            wait_after(false, Some(Duration::from_secs(7)))
        );
        assert_eq!(IDLE, wait_after(true, Some(Duration::from_hours(1))));
    }
}
