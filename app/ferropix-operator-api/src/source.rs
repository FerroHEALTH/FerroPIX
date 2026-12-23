// SPDX-FileCopyrightText: Cadasto B.V.
// SPDX-License-Identifier: BUSL-1.1

//! The sources: the systems allowed to feed records.
//!
//! `GET {base}/operator/sources` lists them with their health and
//! `GET {base}/operator/sources/{id}` is one with its day and its last
//! messages. A source is a FHIR client an issuer vouches for or an HL7 v2
//! sender; how each is admitted is configuration, read from the server's
//! file. A message row names its time, its channel, what it did, its
//! outcome and the person it moved, never a value. Every day is UTC.

use serde::{Deserialize, Serialize};

use crate::configuration::Setting;
use crate::patient::Channel;

/// The most messages [`SourcePage::messages`] lists.
pub const MESSAGES: usize = 20;

/// The lag past which a source is [`Health::Slow`], in seconds.
pub const SLOW_LAG_SECONDS: u64 = 60;

/// The days, today included, a source's usual silence is read from.
pub const USUAL_DAYS: u32 = 28;

/// The whole days a source may be silent while it sent on one day alone, so
/// nothing yet says what is usual for it.
pub const UNKNOWN_SILENCE_DAYS: u32 = 7;

/// How a source is admitted.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum Admission {
    /// A client the issuer `issuer` lists in its `clients`.
    IdentityProvider {
        /// The issuer.
        issuer: String,
    },
    /// An HL7 v2 sender `[[hl7v2.senders]]` names.
    RegisteredSender {
        /// The sending application, MSH-3.
        application: String,
        /// The sending facility, MSH-4.
        facility: String,
    },
}

/// How a source is doing.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Health {
    /// It sends as it usually does, and its last message arrived within
    /// [`SLOW_LAG_SECONDS`] of being sent, when that was measured.
    Healthy,
    /// Its last message arrived more than [`SLOW_LAG_SECONDS`] after it
    /// was sent.
    Slow,
    /// It has been silent for longer than it usually is ([`is_quiet`]).
    Quiet,
    /// The store holds no message of it.
    NoMessages,
}

impl Health {
    /// Returns the health of a source whose last message lagged
    /// `lag_seconds`, that `sent` a message at all, and that sent on the
    /// days `ages` ([`is_quiet`]).
    #[must_use]
    pub fn of(sent: bool, ages: &[u32], lag_seconds: Option<u64>) -> Self {
        if !sent {
            Self::NoMessages
        } else if is_quiet(ages) {
            Self::Quiet
        } else if lag_seconds.is_some_and(|lag| lag > SLOW_LAG_SECONDS) {
            Self::Slow
        } else {
            Self::Healthy
        }
    }
}

/// Returns whether a source has been silent for longer than it usually is.
///
/// It is, once more whole days have passed without a message than at any time
/// between two of its messages in the last [`USUAL_DAYS`] days.
///
/// `ages` holds each of those days it sent on, as the days since then, the
/// latest first: 0 is today, whose silence never counts, since the day is not
/// over. A source that sends every day is quiet after one whole day, and one
/// that rests at the weekend after three. No specification governs what is
/// usual: our own design.
#[must_use]
pub fn is_quiet(ages: &[u32]) -> bool {
    let Some(latest) = ages.first() else {
        return true;
    };
    let usual = ages
        .iter()
        .zip(ages.iter().skip(1))
        .map(|(later, earlier)| earlier.saturating_sub(*later).saturating_sub(1))
        .max()
        .unwrap_or(UNKNOWN_SILENCE_DAYS);
    latest.saturating_sub(1) > usual
}

/// One source.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Source {
    /// The source's id in the operator API: a client id, or an HL7 v2
    /// sender's facility and application joined by `.`.
    pub id: String,
    /// The name the source is shown by: a client id, or an HL7 v2 sender's
    /// facility and application joined by `|`.
    pub name: String,
    /// The channel it feeds on.
    pub channel: Channel,
    /// How it is admitted.
    pub admission: Admission,
    /// The systems of the identifier domains that name it as their Source.
    pub domains: Vec<String>,
    /// When it last fed a message, RFC 3339 UTC.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_activity: Option<String>,
    /// The messages it sent since midnight UTC.
    pub messages_today: u64,
    /// Of those, the HL7 v2 messages acknowledged with an error or a
    /// rejection; `None` for a FHIR client, whose refused requests are
    /// answered at once and leave no record.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rejected_today: Option<u64>,
    /// The seconds from the time its last message was sent (MSH-7) to its
    /// receipt; `None` for a FHIR client, or when no message named the time
    /// it was sent with its offset.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub lag_seconds: Option<u64>,
    /// How it is doing, read from the days it sent on and
    /// [`Source::lag_seconds`].
    pub health: Health,
}

/// What `GET {base}/operator/sources` answers with, ordered by id.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Sources {
    /// The sources.
    pub sources: Vec<Source>,
    /// The configuration file the sources are set in, by its name, when the
    /// server read one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub file: Option<String>,
}

/// One message a source sent.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Message {
    /// When it was received, RFC 3339 UTC.
    pub at: String,
    /// The channel it came on.
    pub channel: Channel,
    /// What it asked: `feed`, `resolve-duplicate` or `remove` for a FHIR
    /// feed, `message` for an HL7 v2 message.
    pub action: String,
    /// How it ended: `applied`, or the HL7 v2 acknowledgment code.
    pub outcome: String,
    /// The HL7 v2 message control id, MSH-10.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub control_id: Option<String>,
    /// The HL7 v2 trigger event, MSH-9.2.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub event: Option<String>,
    /// The id of the person the message's record is in afterwards.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub person: Option<String>,
    /// The HL7 table 0357 code of the first error of a refused HL7 v2
    /// message.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
    /// The seconds from the time it was sent (MSH-7) to its receipt.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub lag_seconds: Option<u64>,
}

/// The messages of one hour of a source's day.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct HourMessages {
    /// The start of the hour, RFC 3339 UTC.
    pub hour: String,
    /// The messages applied or acknowledged `AA` or `CA`.
    pub accepted: u64,
    /// The HL7 v2 messages refused; `None` for a FHIR client.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rejected: Option<u64>,
}

/// The messages of one trigger event of a source's day.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct EventCount {
    /// The trigger event, MSH-9.2.
    pub event: String,
    /// The messages that carried it.
    pub messages: u64,
}

/// A source's day, since midnight UTC.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Today {
    /// Each hour from midnight to the current one, the oldest first.
    pub hours: Vec<HourMessages>,
    /// The HL7 v2 messages per trigger event, the most frequent first.
    pub events: Vec<EventCount>,
    /// The median lag of the day's messages that named the time they were
    /// sent, in seconds.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub usual_lag_seconds: Option<u64>,
    /// When the last HL7 v2 message was refused today, RFC 3339 UTC.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_rejected: Option<String>,
    /// The HL7 v2 messages refused today for an identifier or a domain
    /// the store does not know (table 0357 code `204`); `None` for a FHIR
    /// client.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub unknown_identifiers: Option<u64>,
}

/// What `GET {base}/operator/sources/{id}` answers with.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SourcePage {
    /// The source.
    pub source: Source,
    /// Its day.
    pub today: Today,
    /// The settings that admit it and decide what its records do, each with
    /// where its value came from.
    pub admission: Vec<Setting>,
    /// Its last messages, newest first, at most [`MESSAGES`].
    pub messages: Vec<Message>,
}

#[cfg(test)]
mod tests {
    use super::{Health, SLOW_LAG_SECONDS, UNKNOWN_SILENCE_DAYS, is_quiet};

    #[test]
    fn a_source_is_slow_past_the_bound_alone() {
        let daily = [0, 1, 2];
        assert_eq!(Health::Healthy, Health::of(true, &daily, None));
        assert_eq!(
            Health::Healthy,
            Health::of(true, &daily, Some(SLOW_LAG_SECONDS))
        );
        assert_eq!(
            Health::Slow,
            Health::of(true, &daily, Some(SLOW_LAG_SECONDS + 1))
        );
    }

    #[test]
    fn a_source_with_no_message_is_never_healthy() {
        assert_eq!(Health::NoMessages, Health::of(false, &[], None));
        assert_eq!(
            Health::Quiet,
            Health::of(true, &[], Some(1)),
            "its last message is older than the days read"
        );
    }

    #[test]
    fn a_source_is_quiet_when_silent_for_longer_than_it_usually_is() {
        assert!(!is_quiet(&[1, 2, 3]), "today is not over");
        assert!(is_quiet(&[2, 3, 4]), "a daily source missed a whole day");
        let weekdays = [3, 4, 5, 6, 7, 10, 11];
        assert!(!is_quiet(&weekdays), "a weekend is usual for it");
        assert!(is_quiet(&weekdays.map(|age| age + 1)), "a Monday is not");
    }

    #[test]
    fn a_source_that_sent_on_one_day_alone_is_given_a_week() {
        assert!(!is_quiet(&[UNKNOWN_SILENCE_DAYS + 1]));
        assert!(is_quiet(&[UNKNOWN_SILENCE_DAYS + 2]));
    }
}
