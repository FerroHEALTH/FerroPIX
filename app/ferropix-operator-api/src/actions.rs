// SPDX-FileCopyrightText: Cadasto B.V.
// SPDX-License-Identifier: BUSL-1.1

//! The audit trail: `GET {base}/operator/actions`, one page of steward and
//! system actions filtered by actor, kind, person and time, and
//! `POST {base}/operator/actions/export`, the same filter answered as CSV.

use serde::{Deserialize, Serialize};

/// The actions a page holds when the request names no limit.
pub const DEFAULT_LIMIT: u32 = 50;

/// The most actions a page holds, whatever the request asks.
pub const MAX_LIMIT: u32 = 200;

/// The most actions one export answers.
pub const EXPORT_LIMIT: u32 = 10_000;

/// The header an export that was cut at its limit names its last action's id
/// with: the rest are the actions before it ([`ActionFilter::before`]).
pub const EXPORT_NEXT: &str = "x-ferropix-next";

/// Every kind of action the server records.
pub const KINDS: [&str; 36] = [
    "another-patient",
    "another-patient-undo",
    "auto-link",
    "candidate",
    "correct-number",
    "defer",
    "domain-create",
    "domain-update",
    "erase",
    "erased-number-accept",
    "export",
    "feed",
    "link",
    "merge",
    "neither-patient",
    "not-a-match",
    "one-patient",
    "one-patient-undo",
    "pseudonym-domain-create",
    "pseudonym-domain-update",
    "pseudonym-domain-send",
    "pseudonym-mint",
    "pseudonym-place",
    "pseudonym-resolve",
    "pseudonym-return",
    "remove",
    "resolve-duplicate",
    "retry-delivery",
    "reveal",
    "separate",
    "skip-delivery",
    "subscription-assign",
    "subscription-end",
    "unmerge",
    "view",
    "withdraw-pair",
];

/// Whose doing an action is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum By {
    /// Someone at the operator API: a steward, an administrator or a client.
    Person,
    /// FerroPIX itself, on a Source's feed: the actor is that Source.
    System,
}

/// One action of the trail.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Action {
    /// The action's id.
    pub id: String,
    /// The action's kind, one of [`KINDS`].
    pub kind: String,
    /// Who acted: a steward, or the Source whose feed made FerroPIX act.
    pub actor: String,
    /// Whose doing it is: a `link` and a `merge` can be either's.
    pub by: By,
    /// When, RFC 3339 UTC.
    pub at: String,
    /// The person the action concerns.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub person: Option<String>,
    /// The other person of a decision that keeps the two persons of a pair
    /// apart, `not-a-match` or `defer`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub second_person: Option<String>,
    /// The record the action concerns.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub record: Option<String>,
    /// The candidate the action recorded.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub candidate: Option<String>,
    /// The merge the action made.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub merge: Option<String>,
    /// The identifier domain the action wrote or whose identifier it
    /// revealed.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub domain: Option<String>,
    /// The pseudonymisation domain whose pseudonym the action revealed.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pseudonym_domain: Option<String>,
    /// The reason given.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
    /// The request the action was made in.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub request_id: Option<String>,
}

/// What `GET {base}/operator/actions` answers with: one page, the newest
/// first.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Actions {
    /// The actions of this page.
    pub actions: Vec<Action>,
    /// The actions the filter matches, on every page.
    pub total: u64,
}

/// The filter of the trail: the query of `GET {base}/operator/actions` and
/// the body of `POST {base}/operator/actions/export`.
///
/// Every field narrows the trail; none names a patient identifier, and the
/// person is the id FerroPIX minted.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct ActionFilter {
    /// Only this actor's actions.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub actor: Option<String>,
    /// Only actions of this kind.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub kind: Option<String>,
    /// Only actions on this person.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub person: Option<String>,
    /// Only actions at or after this instant, RFC 3339.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub from: Option<String>,
    /// Only actions before this instant, RFC 3339.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub to: Option<String>,
    /// Only actions older than the action with this id. New actions never move
    /// what it admits, as they move an `offset`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub before: Option<String>,
    /// The matching actions to skip, the newest first.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub offset: Option<u32>,
    /// The actions a page holds, at most [`MAX_LIMIT`], or
    /// [`EXPORT_LIMIT`] for an export.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub limit: Option<u32>,
}
