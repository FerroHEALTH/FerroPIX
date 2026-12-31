// SPDX-FileCopyrightText: Cadasto B.V.
// SPDX-License-Identifier: BUSL-1.1

//! The recipients that did not take a message about who a person is, and what
//! an operator does about it.
//!
//! `GET {base}/operator/deliveries` lists the PMIR subscribers and HL7 v2
//! consumers that are behind, `POST {base}/operator/deliveries/{id}/retry`
//! tries the message that holds one back now, and
//! `POST {base}/operator/deliveries/{id}/skip` passes over it for good.

use serde::{Deserialize, Serialize};

use crate::overview::NotificationChannel;

/// One recipient that is behind.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Delivery {
    /// The id of the first message it did not take, which the others wait
    /// behind.
    pub id: String,
    /// How it is sent to.
    pub channel: NotificationChannel,
    /// Who it is: the host of a subscriber's endpoint, or the name the
    /// configuration gives an HL7 v2 consumer.
    pub recipient: String,
    /// The id of its PMIR subscription; absent for an HL7 v2 consumer.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub subscription: Option<String>,
    /// How many messages wait, the first included.
    pub waiting: u64,
    /// When the change the first message tells of was made, RFC 3339 UTC.
    pub since: String,
    /// The attempts made to deliver the first message.
    pub attempts: u64,
    /// Why the last attempt failed.
    pub failure: String,
    /// When it is tried again, RFC 3339 UTC; absent when the recipient refused the
    /// message for good, which then waits for an operator to try it or to pass
    /// over it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub next_attempt_at: Option<String>,
    /// Whether the first message says whose a pseudonym in question is, which no later
    /// message repeats: a recipient who never receives it can keep a record open or closed
    /// wrongly.
    pub decides: bool,
}

/// What `GET {base}/operator/deliveries` answers with.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Deliveries {
    /// The recipients that are behind, the longest first; empty when every
    /// message was taken.
    pub behind: Vec<Delivery>,
}

/// The body of `POST {base}/operator/deliveries/{id}/skip`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Skip {
    /// Why the recipient never receives the message.
    pub reason: String,
    /// Whether the last word on every pseudonym that was in question is sent to the
    /// subscriber afterwards. It has to be said for a message that [`Delivery::decides`].
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub load: Option<bool>,
}
