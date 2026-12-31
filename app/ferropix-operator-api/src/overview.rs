// SPDX-FileCopyrightText: Cadasto B.V.
// SPDX-License-Identifier: BUSL-1.1

//! The dashboard document, `GET {base}/operator/overview`.
//!
//! It holds the review queue, the records fed and linked, the sources fed
//! and the HL7 v2 messages refused today, the sources behind, the merges of
//! the week, the subscriptions in error, the notification backlog per destination, the
//! listeners, the queue depth over 30 days, the feeds per hour by channel
//! over 24 hours and the oldest candidates, each with its two records'
//! sources and persons as the review queue lists them, so reading it is a
//! read of those persons.

use serde::{Deserialize, Serialize};

use crate::candidate::CandidateRow;

/// The days the queue depth series covers, today included.
pub const QUEUE_DAYS: usize = 30;

/// The hours the feed series covers, the current one included.
pub const FEED_HOURS: usize = 24;

/// The most candidates [`Overview::oldest`] lists.
pub const OLDEST: usize = 5;

/// The days [`Overview::merges`] covers, today included.
pub const MERGE_DAYS: u32 = 7;

/// What `GET {base}/operator/overview` answers with.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Overview {
    /// The review queue now.
    pub queue: Queue,
    /// The messages about another person that wait for a steward.
    pub questions: Asked,
    /// The source records created in the last 24 hours.
    pub records_created_24h: u64,
    /// Of those, the records the scorer linked alone, with `auto_link` on:
    /// a `probabilistic` link opened in the same 24 hours.
    pub records_linked_24h: u64,
    /// The record versions received since midnight UTC, on every channel.
    pub versions_fed_today: u64,
    /// The sources that fed a record or sent an HL7 v2 message since
    /// midnight UTC.
    pub sources_fed_today: u64,
    /// The sources the configuration admits: the FHIR clients of every
    /// issuer and the HL7 v2 senders.
    pub sources: u64,
    /// The HL7 v2 messages received since midnight UTC that FerroPIX
    /// acknowledged with an error or a rejection (`AE`, `AR`, `CE` or `CR`).
    pub v2_refused_today: u64,
    /// The HL7 v2 senders whose last message lagged more than
    /// [`SLOW_LAG_SECONDS`](crate::source::SLOW_LAG_SECONDS) behind the time it was sent, ordered by name.
    pub sources_behind: Vec<Behind>,
    /// The sources silent for longer than they usually are
    /// ([`is_quiet`](crate::source::is_quiet)) and those the store holds no
    /// message of, ordered by name.
    pub sources_quiet: Vec<Quiet>,
    /// The merges of the last [`MERGE_DAYS`] days.
    pub merges: Merges,
    /// The PMIR subscriptions in the `error` state.
    pub subscriptions_in_error: u64,
    /// The notifications not yet delivered, per destination, ordered by
    /// channel and destination.
    pub notifications: Vec<Backlog>,
    /// The listeners.
    pub listeners: Listeners,
    /// The open candidates at the end of each of the last
    /// [`QUEUE_DAYS`] days (UTC), the oldest day first.
    pub queue_depth: Vec<DayCount>,
    /// The versions received in each of the last [`FEED_HOURS`] hours, the
    /// oldest hour first.
    pub feeds_per_hour: Vec<HourFeeds>,
    /// The candidates in the queue waiting longest, at most [`OLDEST`], as the
    /// review queue lists them.
    pub oldest: Vec<CandidateRow>,
}

/// A source behind: its last message lagged more than [`SLOW_LAG_SECONDS`](crate::source::SLOW_LAG_SECONDS).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Behind {
    /// The source's id in the operator API.
    pub source: String,
    /// The name it is shown by.
    pub name: String,
    /// The lag of its last message, in seconds.
    pub lag_seconds: u64,
}

/// A source silent for longer than it usually is, or never heard.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Quiet {
    /// The source's id in the operator API.
    pub source: String,
    /// The name it is shown by.
    pub name: String,
    /// The whole days since the last day it sent on; `None` when the store
    /// holds no message of it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub silent_days: Option<u32>,
}

/// The review queue's counts.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Queue {
    /// The candidates in the review queue: the open ones, and the deferred
    /// ones whose day has come.
    pub open: u64,
    /// Of those, the candidates waiting more than seven days.
    pub waiting_over_week: u64,
    /// The candidates a steward deferred to a day that has not come.
    pub deferred: u64,
}

/// The open questions of [`crate::question`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Asked {
    /// How many wait for a steward.
    pub open: u64,
    /// Of those, the questions whose messages report a death.
    pub deaths: u64,
    /// Of those, the questions about a pseudonym that a patient has meanwhile, whose record
    /// can show results of another.
    pub current_pseudonyms: u64,
    /// How long the oldest has waited, in seconds; zero when there is none.
    pub oldest_seconds: u64,
}

/// One day of the queue depth series.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DayCount {
    /// The day, `YYYY-MM-DD` in UTC.
    pub day: String,
    /// The candidates open at the end of the day.
    pub open: u64,
}

/// One hour of the feed series.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct HourFeeds {
    /// The start of the hour, RFC 3339 UTC.
    pub hour: String,
    /// The versions received on the FHIR face.
    pub fhir: u64,
    /// The versions received on the HL7 v2 face.
    pub v2: u64,
    /// The versions received through PMIR.
    pub pmir: u64,
}

/// The merges of the last [`MERGE_DAYS`] days.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Merges {
    /// The merges made, by a steward or by a rule.
    pub made: u64,
    /// The stewards who made one of them.
    pub stewards: u64,
    /// The merges undone.
    pub undone: u64,
}

/// Who delivers a notification.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum NotificationChannel {
    /// An XCPD asynchronous answer, posted to its reply endpoint.
    Xcpd,
    /// An ITI-93 message to a PMIR subscriber.
    Pmir,
    /// An ITI-10 notification to an HL7 v2 consumer.
    Hl7v2,
}

/// The notifications not yet delivered to one destination.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Backlog {
    /// Who delivers them.
    pub channel: NotificationChannel,
    /// Where they go: the host of an HTTP endpoint, or the name the
    /// configuration gives an HL7 v2 consumer.
    pub destination: String,
    /// The notifications waiting for delivery.
    pub waiting: u64,
    /// Of those, the notifications whose last attempt failed.
    pub failing: u64,
    /// The notifications abandoned in the last 24 hours, their attempts
    /// spent.
    pub abandoned_24h: u64,
    /// When the oldest waiting notification was written, RFC 3339 UTC.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub oldest: Option<String>,
}

/// The server's listeners.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Listeners {
    /// The HTTP API.
    pub http: HttpListener,
    /// The HL7 v2 MLLP listener, `None` when the face is off.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mllp: Option<MllpListener>,
}

/// The HTTP API's listener.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct HttpListener {
    /// The port it binds.
    pub port: u16,
    /// The requests it finished in the last whole minute.
    pub requests_last_minute: u64,
}

/// The HL7 v2 MLLP listener.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MllpListener {
    /// The port it binds.
    pub port: u16,
    /// When the last message arrived, RFC 3339 UTC, `None` before the
    /// first.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_message: Option<String>,
    /// The admitted senders that sent a message since midnight UTC.
    pub senders_seen_today: u64,
    /// The senders the configuration admits.
    pub senders: u64,
}
