// SPDX-FileCopyrightText: Cadasto B.V.
// SPDX-License-Identifier: BUSL-1.1

//! The outbox's rows: a message written before its request is acknowledged,
//! claimed by the sender when it falls due, and settled as delivered,
//! retried later, held for an operator, or abandoned.
//!
//! A message that says who a person is, an ITI-93 message or an ITI-10
//! notification, waits until its recipient takes it, however long that is, and
//! the later ones of that recipient wait behind it. A merge concerns two persons
//! and their later changes, so no message overtakes another. Only an operator
//! passes over one ([`Decision::PassOver`]).
//!
//! The payload names a patient, so it is sealed under the store's key with
//! the row's id as the associated data. A claim moves the row's `next_at`
//! ahead by a lease, so two senders on one store never deliver one row at
//! once, and a sender that stops mid-delivery leaves the row due again when
//! the lease runs out. A settled row holds no payload: the store empties it
//! with the statement that settles it, so what is kept names no patient. No
//! specification governs the outbox: our own design.

use std::fmt;
use std::sync::Arc;
use std::time::Duration;

use secrecy::{ExposeSecret as _, SecretString};
use sqlx::{PgConnection, PgExecutor};
use uuid::Uuid;

use crate::config::section::hl7v2::authority::Authorities;
use crate::config::section::hl7v2::{Consumer, Notification};
use crate::store::ending::OVER;
use crate::store::seal::{IdentifierValue, SealError, Sealer};
use crate::store::subscription::OPEN_DEATHS;
use crate::store::{Store, StoreError};

/// What wakes the outbox sender: a message written.
#[derive(Debug, Clone, Default)]
pub struct Wake(Arc<tokio::sync::Notify>);

impl Wake {
    /// Wakes the sender to look at the outbox now.
    pub fn now(&self) {
        self.0.notify_one();
    }

    /// Waits until the sender is woken.
    pub async fn woken(&self) {
        self.0.notified().await;
    }
}

/// What a cross-reference change is notified with while consumers are
/// configured.
#[derive(Debug, Clone)]
pub struct Notifying {
    /// The Manager's sending application and facility.
    pub manager: (String, String),
    /// The consumers, in configuration order.
    pub consumers: Arc<[Consumer]>,
    /// The assigning authority of each domain.
    pub authorities: Authorities,
    /// The retry bounds.
    pub notification: Notification,
    /// What wakes the outbox sender.
    pub wake: Wake,
}

/// How long a message whose payload does not open waits before it is read
/// again.
const UNREADABLE: Duration = Duration::from_secs(300);

/// How long a claimed row stays out of reach of another claim.
pub const LEASE: Duration = Duration::from_secs(300);

/// Who delivers a message.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Channel {
    /// An XCPD asynchronous answer, posted to its reply endpoint.
    Xcpd,
    /// An ITI-93 message to a PMIR subscriber, posted to its channel
    /// endpoint in the order the subscription's messages were written.
    Pmir,
    /// An ITI-10 notification to an HL7 v2 consumer, sent over MLLP in the
    /// order the consumer's notifications were written.
    Hl7v2,
}

impl Channel {
    /// The value the `channel` column holds.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Xcpd => "xcpd",
            Self::Pmir => "pmir",
            Self::Hl7v2 => "hl7v2",
        }
    }

    /// The channel the `channel` column names.
    fn of(text: &str) -> Option<Self> {
        match text {
            "xcpd" => Some(Self::Xcpd),
            "pmir" => Some(Self::Pmir),
            "hl7v2" => Some(Self::Hl7v2),
            _ => None,
        }
    }
}

/// One message to write.
pub struct Message {
    /// Who delivers it.
    pub channel: Channel,
    /// Where it goes: a URL for an HTTP channel, the consumer's name for
    /// the HL7 v2 channel.
    pub destination: String,
    /// The media type of the payload.
    pub media_type: &'static str,
    /// The payload, which names a patient.
    pub payload: SecretString,
    /// The most attempts to deliver it.
    pub max_attempts: u32,
    /// The subscription an ITI-93 message is for, `None` on another channel.
    pub subscription: Option<Uuid>,
    /// The consumer an ITI-10 notification is for, `None` on another
    /// channel.
    pub consumer: Option<String>,
    /// The pseudonyms an ITI-93 message carries, `None` for one without.
    pub carrying: Option<Carrying>,
}

/// What a message with pseudonyms in it says of them.
pub struct Carrying {
    /// The pseudonymisation domain they are of.
    pub domain: Uuid,
    /// The same message without them, sent in its place when the subscriber
    /// may not read the domain any more; `None` for a message that tells of a
    /// pseudonym alone, which then goes to nobody.
    pub without: Option<SecretString>,
    /// Whether it says whose a pseudonym in question is, which no later message repeats.
    pub decides: bool,
}

impl fmt::Debug for Carrying {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Carrying")
            .field("domain", &self.domain)
            .finish_non_exhaustive()
    }
}

impl fmt::Debug for Message {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Message")
            .field("channel", &self.channel)
            .field("media_type", &self.media_type)
            .field("max_attempts", &self.max_attempts)
            .finish_non_exhaustive()
    }
}

/// One claimed row, its payload opened.
pub struct Claimed {
    /// The row.
    pub id: Uuid,
    /// Who delivers it.
    pub channel: Channel,
    /// Where it goes.
    pub destination: String,
    /// The media type of the payload.
    pub media_type: String,
    /// The payload.
    pub payload: SecretString,
    /// The attempts made before this one.
    pub attempts: u32,
    /// The most attempts.
    pub max_attempts: u32,
    /// The subscription an ITI-93 message is for.
    pub subscription: Option<Uuid>,
    /// The consumer an ITI-10 notification is for.
    pub consumer: Option<String>,
    /// The pseudonyms the payload carries.
    pub carrying: Option<Carrying>,
}

impl fmt::Debug for Claimed {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Claimed")
            .field("id", &self.id)
            .field("channel", &self.channel)
            .field("attempts", &self.attempts)
            .field("max_attempts", &self.max_attempts)
            .finish_non_exhaustive()
    }
}

/// The rows a sender may claim once due.
///
/// They are every waiting XCPD answer, and the first waiting row of each subscription
/// that is sent to or ending ([`crate::store::ending`]) and of each consumer, so a
/// recipient receives its messages one at a time and in order.
///
/// Each recipient costs one index probe, however many rows wait behind its
/// first.
const PENDING: &str = "(
    SELECT a.id, a.next_at FROM pix.outbox a
    WHERE a.channel = 'xcpd' AND a.delivered_at IS NULL AND a.abandoned_at IS NULL
    UNION ALL
    SELECT f.id, f.next_at FROM pix.subscription s
    CROSS JOIN LATERAL (
        SELECT w.id, w.next_at FROM pix.outbox w
        WHERE w.subscription_id = s.id AND w.delivered_at IS NULL AND w.abandoned_at IS NULL
        ORDER BY w.id LIMIT 1) f
    WHERE (s.status IN ('active', 'error') AND s.deleted_at IS NULL)
       OR s.ending_until > now()
    UNION ALL
    SELECT f.id, f.next_at FROM (
        WITH RECURSIVE waiting(consumer) AS (
            SELECT min(w.consumer) FROM pix.outbox w
            WHERE w.consumer IS NOT NULL AND w.delivered_at IS NULL AND w.abandoned_at IS NULL
            UNION ALL
            SELECT (SELECT min(w.consumer) FROM pix.outbox w
                    WHERE w.consumer > waiting.consumer
                      AND w.delivered_at IS NULL AND w.abandoned_at IS NULL)
            FROM waiting WHERE waiting.consumer IS NOT NULL)
        SELECT consumer FROM waiting WHERE consumer IS NOT NULL) c
    CROSS JOIN LATERAL (
        SELECT w.id, w.next_at FROM pix.outbox w
        WHERE w.consumer = c.consumer AND w.delivered_at IS NULL AND w.abandoned_at IS NULL
        ORDER BY w.id LIMIT 1) f
)";

/// What a message of an erasure tells, as its row keeps it (`outbox.news`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum News {
    /// That a person is deleted, without demographics.
    Deletion,
    /// The person whose record was erased, who stays with their other records.
    Stays,
    /// Somebody else, whom a withdrawn message named too.
    Other,
}

impl News {
    /// Returns the word the row has for it.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Deletion => "deletion",
            Self::Stays => "stays",
            Self::Other => "other",
        }
    }
}

/// A claimed row as it is read.
type Row = (
    Uuid,
    String,
    String,
    String,
    Vec<u8>,
    i32,
    i32,
    Option<Uuid>,
    Option<String>,
    Option<Uuid>,
    Option<Vec<u8>>,
    bool,
);

/// The text a payload seals.
fn sealed(sealer: &Sealer, id: Uuid, payload: &SecretString) -> Result<Vec<u8>, SealError> {
    let payload = IdentifierValue::new(payload.expose_secret().to_owned());
    sealer.seal(id, &payload.ok_or(SealError::Malformed)?)
}

/// Writes `message` to the outbox through `executor`, sealed under `sealer`,
/// and returns its id; `None` when its subscription ended, so that nobody waits for it.
///
/// An ending subscription takes the deletions of an erasure alone
/// ([`crate::store::ending`]).
///
/// # Errors
/// Returns [`StoreError::Seal`] when the payload is empty or cannot be
/// sealed, and [`StoreError::Query`] when the statement fails.
pub async fn enqueue<'c, E>(
    executor: E,
    sealer: &Sealer,
    message: &Message,
) -> Result<Option<Uuid>, StoreError>
where
    E: PgExecutor<'c>,
{
    let id = Uuid::now_v7();
    let ciphertext = sealed(sealer, id, &message.payload)?;
    let carrying = message.carrying.as_ref();
    let without = carrying
        .and_then(|carrying| carrying.without.as_ref())
        .map(|payload| sealed(sealer, id, payload))
        .transpose()?;
    let attempts = i32::try_from(message.max_attempts).unwrap_or(i32::MAX);
    // NOTE: PostgreSQL 18 §13.2.1: a locking SELECT that waited reads the row again as it is
    // committed, so a feed that waits for the end of the subscription finds it ended.
    let written = sqlx::query(
        "WITH taking AS MATERIALIZED (
             SELECT 1 FROM pix.subscription
             WHERE id = $8 AND (deleted_at IS NULL OR (ending_until > now()
                 AND current_setting('pix.erasure_news', true) = 'deletion'))
             FOR KEY SHARE)
         INSERT INTO pix.outbox
             (id, channel, destination, media_type, payload_sealed, key_id, max_attempts,
              subscription_id, consumer, pseudonym_domain_id, without_sealed, decides)
         SELECT $1::uuid, $2::text, $3::text, $4::text, $5::bytea, $6::bytea, $7::integer,
                $8::uuid, $9::text, $10::uuid, $11::bytea,
                $12::boolean
         WHERE $8 IS NULL OR EXISTS (SELECT 1 FROM taking)",
    )
    .bind(id)
    .bind(message.channel.as_str())
    .bind(&message.destination)
    .bind(message.media_type)
    .bind(ciphertext)
    .bind(sealer.key_id().as_bytes().as_slice())
    .bind(attempts)
    .bind(message.subscription)
    .bind(message.consumer.as_deref())
    .bind(carrying.map(|carrying| carrying.domain))
    .bind(without)
    .bind(carrying.is_some_and(|carrying| carrying.decides))
    .execute(executor)
    .await?;
    Ok((written.rows_affected() > 0).then_some(id))
}

/// Claims up to `limit` due rows for `lease`, oldest first, and opens their
/// payloads.
///
/// An ITI-93 row is claimed only while no earlier row of its subscription
/// waits and the subscriber did not disable it, and an ITI-10 row only while no
/// earlier row of its consumer waits.
///
/// An XCPD answer whose payload does not open under the store's key is
/// abandoned with that reason. Any other message then waits like one its
/// recipient refuses, so an operator sees what it holds back.
///
/// # Errors
/// Returns [`StoreError::Query`] when a statement fails.
pub async fn claim(store: &Store, limit: i64, lease: Duration) -> Result<Vec<Claimed>, StoreError> {
    let lease_ms = i64::try_from(lease.as_millis()).unwrap_or(i64::MAX);
    let rows: Vec<Row> = sqlx::query_as(sqlx::AssertSqlSafe(format!(
        "UPDATE pix.outbox SET next_at = now() + make_interval(secs => $2::double precision / 1000)
         WHERE id IN (
             SELECT o.id FROM pix.outbox o
             WHERE o.id IN (SELECT p.id FROM {PENDING} p) AND o.next_at <= now()
               AND o.delivered_at IS NULL AND o.abandoned_at IS NULL
             ORDER BY o.next_at, o.id LIMIT $1 FOR UPDATE OF o SKIP LOCKED)
         RETURNING id, channel, destination, media_type, payload_sealed, attempts, max_attempts,
                   subscription_id, consumer, pseudonym_domain_id, without_sealed, decides"
    )))
    .bind(limit)
    .bind(lease_ms)
    .fetch_all(store.pool())
    .await?;
    let mut claimed = Vec::with_capacity(rows.len());
    for (
        id,
        channel,
        destination,
        media_type,
        sealed,
        attempts,
        max_attempts,
        subscription,
        consumer,
        pseudonyms,
        without,
        decides,
    ) in rows
    {
        let opened = Channel::of(&channel).map(|channel| {
            let open = |sealed: &[u8]| store.sealer().open(id, sealed);
            let without = without.as_deref().map(open).transpose();
            let payloads = open(&sealed).and_then(|payload| Ok((payload, without?)));
            (channel, payloads)
        });
        let (channel, (payload, without)) = match opened {
            Some((channel, Ok(payloads))) => (channel, payloads),
            Some((channel, Err(_))) => {
                tracing::error!(row = %id, channel = channel.as_str(), "the payload of an outbox message does not open under the store's key");
                let retry = (channel != Channel::Xcpd).then_some(UNREADABLE);
                failed(
                    store,
                    id,
                    "the payload does not open under the store's key",
                    retry,
                )
                .await?;
                continue;
            }
            None => {
                tracing::error!(row = %id, "an outbox message is abandoned: no sender delivers its channel");
                failed(store, id, "no sender delivers its channel", None).await?;
                continue;
            }
        };
        claimed.push(Claimed {
            id,
            channel,
            destination,
            media_type,
            payload: SecretString::from(payload.expose().to_owned()),
            attempts: u32::try_from(attempts).unwrap_or(0),
            max_attempts: u32::try_from(max_attempts).unwrap_or(1),
            subscription,
            consumer,
            carrying: pseudonyms.map(|domain| Carrying {
                domain,
                without: without.map(|text| SecretString::from(text.expose().to_owned())),
                decides,
            }),
        });
    }
    claimed.sort_by_key(|row| row.id);
    Ok(claimed)
}

/// What the sender does next.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Next {
    /// How long until the next row falls due, zero for an overdue row, and
    /// `None` when none waits.
    pub due: Option<Duration>,
    /// Whether pseudonyms that exist already are to be written for a
    /// subscription nothing else waits for ([`crate::feed::load`]).
    pub load: bool,
    /// Whether the sending to an ended subscription is over ([`crate::store::ending`]).
    pub over: bool,
}

/// The loads of pseudonyms the sender may go on with, as `FROM` and `WHERE`
/// over `l`: those of a subscription that is sent to and has nothing waiting.
pub(crate) const OPEN_LOADS: &str =
    "FROM pix.pseudonym_load l JOIN pix.subscription s ON s.id = l.subscription_id
     WHERE l.done_at IS NULL AND l.domain_id IS NOT NULL
       AND s.status IN ('active', 'error') AND s.deleted_at IS NULL
       AND NOT EXISTS (SELECT 1 FROM pix.outbox o
                       WHERE o.subscription_id = l.subscription_id
                         AND o.delivered_at IS NULL AND o.abandoned_at IS NULL)";

/// Returns when the next row falls due, whether a load is open and whether the
/// sending to an ended subscription is over, in one statement, since the sender
/// asks it on every pass.
///
/// # Errors
/// Returns [`StoreError::Query`] when the statement fails.
pub async fn next_due(store: &Store) -> Result<Next, StoreError> {
    // NOTE: PostgreSQL 18 §9.18.4: GREATEST skips a NULL argument, so the overdue clamp
    // stays in Rust and `min` over no waiting row stays NULL, which is `None` (#490).
    let (wait, load, over): (Option<f64>, bool, bool) =
        sqlx::query_as(sqlx::AssertSqlSafe(format!(
            "SELECT extract(epoch FROM min(p.next_at) - now())::double precision,
                EXISTS (SELECT 1 {OPEN_LOADS}) OR EXISTS (SELECT 1 {OPEN_DEATHS}),
                EXISTS (SELECT 1 {OVER})
         FROM {PENDING} p"
        )))
        .fetch_one(store.pool())
        .await?;
    Ok(Next {
        due: wait.map(|seconds| Duration::from_secs_f64(seconds.clamp(0.0, 86_400.0))),
        load,
        over,
    })
}

/// Returns how long the most overdue claimable row has waited past its due
/// time, `None` when none is due.
///
/// # Errors
/// Returns [`StoreError::Query`] when the statement fails.
pub async fn overdue(store: &Store) -> Result<Option<Duration>, StoreError> {
    let late: Option<f64> = sqlx::query_scalar(sqlx::AssertSqlSafe(format!(
        "SELECT extract(epoch FROM now() - min(p.next_at))::double precision
         FROM {PENDING} p WHERE p.next_at <= now()"
    )))
    .fetch_one(store.pool())
    .await?;
    Ok(late.map(|seconds| Duration::from_secs_f64(seconds.clamp(0.0, 31_536_000.0))))
}

/// Deletes up to `batch` rows settled longer ago than `keep`.
///
/// A row is settled when it was delivered or abandoned. The delete runs
/// through the `pix.prune_outbox` function, which the server's role may call
/// in place of a `DELETE` grant, and returns how many rows it deleted.
///
/// # Errors
/// Returns [`StoreError::Query`] when the statement fails.
pub async fn prune(store: &Store, keep: Duration, batch: u32) -> Result<u64, StoreError> {
    let deleted: i32 = sqlx::query_scalar(
        "SELECT pix.prune_outbox(make_interval(secs => $1::double precision), $2)",
    )
    .bind(keep.as_secs_f64())
    .bind(i32::try_from(batch).unwrap_or(i32::MAX))
    .fetch_one(store.pool())
    .await?;
    Ok(u64::try_from(deleted).unwrap_or(0))
}

/// Records the row `id` as delivered, and its subscription as `active` when it
/// was in `error`.
///
/// A row an operator passed over while it was under way was taken all the same,
/// so it is recorded as delivered.
///
/// # Errors
/// Returns [`StoreError::Query`] when the statement fails.
pub async fn delivered(store: &Store, id: Uuid) -> Result<(), StoreError> {
    // NOTE: FHIR R4 Subscription, managing subscriptions and errors: "If the notification succeeds, the
    // server should update the status to 'active' again."
    sqlx::query(
        "WITH taken AS (
             UPDATE pix.outbox
             SET delivered_at = now(), abandoned_at = NULL, attempts = attempts + 1
             WHERE id = $1 RETURNING subscription_id)
         UPDATE pix.subscription s SET status = 'active', error = NULL
         FROM taken WHERE s.id = taken.subscription_id AND s.status = 'error'",
    )
    .bind(id)
    .execute(store.pool())
    .await?;
    Ok(())
}

/// Settles the row `id` unsent: it told of a pseudonym alone, to a subscriber
/// that may not read its domain any more.
///
/// # Errors
/// Returns [`StoreError::Query`] when the statement fails.
pub async fn withdrawn(store: &Store, id: Uuid) -> Result<(), StoreError> {
    sqlx::query("UPDATE pix.outbox SET abandoned_at = now() WHERE id = $1")
        .bind(id)
        .execute(store.pool())
        .await?;
    Ok(())
}

/// Records a failed attempt of the row `id` with `failure`, a text that names
/// no patient: the row falls due again after `retry`, or is abandoned when
/// `retry` is `None`.
///
/// # Errors
/// Returns [`StoreError::Query`] when the statement fails.
pub async fn failed(
    store: &Store,
    id: Uuid,
    failure: &str,
    retry: Option<Duration>,
) -> Result<(), StoreError> {
    match retry {
        Some(wait) => {
            let wait_ms = i64::try_from(wait.as_millis()).unwrap_or(i64::MAX);
            sqlx::query(
                "UPDATE pix.outbox
                 SET attempts = attempts + 1, last_failure = $2,
                     next_at = now() + make_interval(secs => $3::double precision / 1000)
                 WHERE id = $1",
            )
            .bind(id)
            .bind(failure)
            .bind(wait_ms)
            .execute(store.pool())
            .await?;
        }
        None => {
            sqlx::query(
                "UPDATE pix.outbox
                 SET attempts = attempts + 1, last_failure = $2, abandoned_at = now()
                 WHERE id = $1",
            )
            .bind(id)
            .bind(failure)
            .execute(store.pool())
            .await?;
        }
    }
    Ok(())
}

/// Records that the recipient of the row `id` refuses it as it is, with `failure`, a
/// text that names no patient.
///
/// The row waits and is never due by itself: [`decide`] or an enable of its
/// subscription has it tried again.
///
/// # Errors
/// Returns [`StoreError::Query`] when the statement fails.
pub async fn refused(store: &Store, id: Uuid, failure: &str) -> Result<(), StoreError> {
    sqlx::query(
        "UPDATE pix.outbox
         SET attempts = attempts + 1, last_failure = $2, next_at = 'infinity'
         WHERE id = $1",
    )
    .bind(id)
    .bind(failure)
    .execute(store.pool())
    .await?;
    Ok(())
}

/// One recipient that did not take the first message waiting for it.
#[derive(Debug, Clone, PartialEq, Eq, sqlx::FromRow)]
pub struct Behind {
    /// The message it did not take.
    pub message: Uuid,
    /// Its channel, as the store spells it.
    pub channel: String,
    /// Where it goes: the subscription's endpoint, or the consumer's name.
    pub destination: String,
    /// The subscription, `None` for an HL7 v2 consumer.
    pub subscription: Option<Uuid>,
    /// How many messages wait, that one included.
    pub waiting: i64,
    /// When the change that message tells of was made, RFC 3339 UTC.
    pub since: String,
    /// The attempts made.
    pub attempts: i32,
    /// Why the last attempt failed.
    pub failure: String,
    /// When the next attempt falls due, RFC 3339 UTC; `None` for a message the
    /// recipient refused for good ([`refused`]).
    pub next_attempt_at: Option<String>,
    /// Whether that message says whose a pseudonym in question is ([`Carrying::decides`]).
    pub decides: bool,
}

/// Returns the recipients of ITI-93 messages and ITI-10 notifications that are
/// behind, the longest first: those whose first waiting message failed.
///
/// # Errors
/// Returns [`StoreError::Query`] when the statement fails.
pub async fn behind<'c, E>(executor: E) -> Result<Vec<Behind>, StoreError>
where
    E: PgExecutor<'c>,
{
    Ok(sqlx::query_as(sqlx::AssertSqlSafe(format!(
        "SELECT o.id AS message, o.channel, o.destination, o.subscription_id AS subscription,
                (SELECT count(*) FROM pix.outbox w
                 WHERE (w.subscription_id = o.subscription_id OR w.consumer = o.consumer)
                   AND w.delivered_at IS NULL AND w.abandoned_at IS NULL) AS waiting,
                to_char(o.created_at AT TIME ZONE 'UTC', 'YYYY-MM-DD\"T\"HH24:MI:SS\"Z\"') AS since,
                o.attempts, o.last_failure AS failure,
                CASE WHEN isfinite(o.next_at)
                     THEN to_char(o.next_at AT TIME ZONE 'UTC', 'YYYY-MM-DD\"T\"HH24:MI:SS\"Z\"')
                END AS next_attempt_at, o.decides
         FROM {PENDING} p JOIN pix.outbox o ON o.id = p.id
         WHERE o.channel <> 'xcpd' AND o.last_failure IS NOT NULL
         ORDER BY o.created_at, o.id"
    )))
    .fetch_all(executor)
    .await?)
}

/// What an operator decides on the message that holds a recipient back.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Decision {
    /// It falls due now.
    TryNow,
    /// It is passed over: the recipient never receives it, and the next one
    /// falls due.
    PassOver,
}

/// A message an operator decided on.
#[derive(Debug, Clone, Copy, PartialEq, Eq, sqlx::FromRow)]
pub struct Decided {
    /// The subscription it is for, `None` on the HL7 v2 channel.
    pub subscription: Option<Uuid>,
    /// Whether it says whose a pseudonym in question is ([`Carrying::decides`]).
    pub decides: bool,
}

/// Writes `decision` on the message `id`, and returns what it was, `None` when it does not
/// hold its recipient back ([`behind`]).
///
/// # Errors
/// Returns [`StoreError::Query`] when the statement fails.
pub async fn decide(
    connection: &mut PgConnection,
    id: Uuid,
    decision: Decision,
) -> Result<Option<Decided>, StoreError> {
    let change = match decision {
        Decision::TryNow => "next_at = now()",
        Decision::PassOver => "abandoned_at = now()",
    };
    Ok(sqlx::query_as(sqlx::AssertSqlSafe(format!(
        "UPDATE pix.outbox SET {change}
         WHERE id = $1 AND id IN (SELECT p.id FROM {PENDING} p)
           AND channel <> 'xcpd' AND last_failure IS NOT NULL
           AND delivered_at IS NULL AND abandoned_at IS NULL
         RETURNING subscription_id AS subscription, decides"
    )))
    .bind(id)
    .fetch_optional(&mut *connection)
    .await?)
}

/// The latest attempted ITI-10 notification to one consumer, as the
/// dependency report names it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LastNotification {
    /// Whether it was delivered, with its last failure when it was not.
    pub last: Result<(), String>,
    /// When it was delivered, RFC 3339 UTC.
    pub at: Option<String>,
}

/// Returns the latest attempted notification to the consumer `consumer`,
/// `None` before the first attempt.
///
/// # Errors
/// Returns [`StoreError::Query`] when the statement fails.
pub async fn last_notification(
    store: &Store,
    consumer: &str,
) -> Result<Option<LastNotification>, StoreError> {
    let row: Option<(bool, Option<String>, Option<String>)> = sqlx::query_as(
        "SELECT delivered_at IS NOT NULL, last_failure,
                to_char(delivered_at AT TIME ZONE 'UTC', 'YYYY-MM-DD\"T\"HH24:MI:SS\"Z\"')
         FROM pix.outbox WHERE consumer = $1 AND attempts > 0
         ORDER BY created_at DESC, id DESC LIMIT 1",
    )
    .bind(consumer)
    .fetch_optional(store.pool())
    .await?;
    Ok(row.map(|(delivered, failure, at)| LastNotification {
        last: if delivered {
            Ok(())
        } else {
            Err(failure.unwrap_or_default())
        },
        at,
    }))
}
