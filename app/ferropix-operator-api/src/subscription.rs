// SPDX-FileCopyrightText: Cadasto B.V.
// SPDX-License-Identifier: BUSL-1.1

//! The PMIR subscriptions and the client each belongs to.
//!
//! `GET {base}/operator/subscriptions` lists them,
//! `POST {base}/operator/subscriptions/{id}/client` gives one to a client, and
//! `POST {base}/operator/subscriptions/{id}/end` ends one. The client a
//! subscription belongs to is the only one that reads and changes it over ITI-94.

use std::collections::BTreeSet;

use serde::{Deserialize, Serialize};

/// One live subscription.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Subscription {
    /// Its id.
    pub id: String,
    /// The client it belongs to; absent for one made before the client was on
    /// record and not claimed since.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub client_id: Option<String>,
    /// Whether its subscriber can claim one that belongs to nobody, by stating its
    /// endpoint and its headers as they are on record; `false` when no header has a
    /// value, so an administrator gives it to a client, and for one that belongs to
    /// a client.
    pub claimable: bool,
    /// The address its messages go to, without a user, a password or a query.
    pub endpoint: String,
    /// `active`, `off`, or `error` when it does not take its messages.
    pub status: String,
    /// The names of the headers each message carries, never their values.
    pub headers: Vec<String>,
    /// When it was made, RFC 3339 UTC.
    pub made_at: String,
    /// The namespace of the pseudonym domain whose pseudonyms its messages carry;
    /// absent when they carry none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pseudonyms_of: Option<String>,
    /// The namespaces of the pseudonym domains its client may read and whose
    /// pseudonyms its messages do not carry.
    pub pseudonyms_left_out: Vec<String>,
}

/// What `GET {base}/operator/subscriptions` answers with.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Subscriptions {
    /// The live subscriptions, those that belong to no client first, then the
    /// oldest first.
    pub subscriptions: Vec<Subscription>,
}

/// The body of `POST {base}/operator/subscriptions/{id}/client`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Assign {
    /// The client it belongs to from now on, by the id its access token names.
    pub client_id: String,
    /// Why it is that client's.
    pub reason: String,
}

/// The body of `POST {base}/operator/subscriptions/{id}/end`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct End {
    /// Why it ends.
    pub reason: String,
}

/// What `POST {base}/operator/subscriptions/{id}/end` answers with when a message of an
/// erasure waited for the subscriber (GDPR Art. 19).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Ended {
    /// The act of each erasure whose deletion is still sent, until `sent_until`.
    pub erasures: BTreeSet<String>,
    /// Until when it is sent, RFC 3339 UTC; absent without one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sent_until: Option<String>,
    /// The act of each erasure the subscriber is not told of, so that you tell it yourself.
    pub not_told: BTreeSet<String>,
}
