// SPDX-FileCopyrightText: Cadasto B.V.
// SPDX-License-Identifier: BUSL-1.1

//! The identifier domains.
//!
//! `GET {base}/operator/domains` is the listing and
//! `GET {base}/operator/domains/{id}` one domain with its last feeds and its
//! feeds per day. A feed row names its time, its channel, what it did and
//! the person its record is in, never a value.

use serde::{Deserialize, Serialize};

use crate::patient::{Channel, DomainKind, IdentifierType};

/// The domains a page holds when the request names no limit.
pub const DEFAULT_LIMIT: u32 = 50;

/// The most domains a page holds, whatever the request asks.
pub const MAX_LIMIT: u32 = 200;

/// The most feeds [`DomainPage::feeds`] lists.
pub const FEEDS: usize = 20;

/// The days [`DomainPage::fed_per_day`] covers, today included.
pub const FED_DAYS: usize = 30;

/// One identifier domain.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Domain {
    /// The domain's id.
    pub id: String,
    /// The domain's system, the FHIR `Identifier.system`.
    pub system: String,
    /// The domain's name.
    pub name: String,
    /// What the domain is.
    pub kind: DomainKind,
    /// The type of its identifiers.
    pub identifier_type: IdentifierType,
    /// Whether its identifier values are sealed at rest.
    pub sensitive: bool,
    /// The client id of its one Patient Identity Source.
    pub source_client_id: String,
    /// The IANA name of the time zone the dates of its numbers are days in; `None`
    /// when nobody named it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub time_zone: Option<String>,
    /// The body that answers for its records (GDPR Art. 4(7)), for which alone they are
    /// erased; `None` until an administrator names it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub answered_by: Option<String>,
    /// When the domain was made, RFC 3339 UTC.
    pub created_at: String,
    /// Who made it through the operator API; `None` for a domain the
    /// configuration file seeds.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub created_by: Option<String>,
    /// Whether one identifier of the domain links two records without a
    /// steward: true for an authoritative domain, whose identifier names one
    /// patient across sources.
    pub match_exactly: bool,
    /// When the domain was retired, RFC 3339 UTC; a retired domain answers
    /// as unknown.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub retired_at: Option<String>,
    /// The source records the domain holds.
    pub records: u64,
    /// When a record of the domain was last fed, RFC 3339 UTC.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_fed: Option<String>,
    /// In the answer to a change of its time zone alone: the numbers with a first or a
    /// last day to come whose moment was read before the change and stays.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub moments_kept: Option<u64>,
}

/// What `GET {base}/operator/domains` answers with: one page of domains,
/// ordered by system.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Domains {
    /// The domains of this page.
    pub domains: Vec<Domain>,
    /// The `after` of the next page, when domains follow this one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub next: Option<String>,
}

/// The query of `GET {base}/operator/domains`.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct DomainQuery {
    /// The system of the last domain of the page before.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub after: Option<String>,
    /// The domains a page holds, at most [`MAX_LIMIT`].
    #[serde(skip_serializing_if = "Option::is_none")]
    pub limit: Option<u32>,
}

/// What a feed did to a record.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FeedOutcome {
    /// The record was created.
    Created,
    /// The record was revised.
    Revised,
}

/// One feed the domain received.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Feed {
    /// When it was received, RFC 3339 UTC.
    pub at: String,
    /// The channel it arrived on.
    pub channel: Channel,
    /// What it did.
    pub outcome: FeedOutcome,
    /// The id of the person the record is in now; `None` for a record in
    /// no person.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub person: Option<String>,
}

/// The record versions a domain received on one day.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DayFeeds {
    /// The day, `YYYY-MM-DD` in UTC.
    pub day: String,
    /// The record versions received.
    pub versions: u64,
}

/// What `GET {base}/operator/domains/{id}` answers with.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DomainPage {
    /// The domain.
    pub domain: Domain,
    /// Its last feeds, the newest first, at most [`FEEDS`].
    pub feeds: Vec<Feed>,
    /// The versions received on each of the last [`FED_DAYS`] days, the
    /// oldest first.
    pub fed_per_day: Vec<DayFeeds>,
    /// The records whose Source states a value that is not read.
    pub unread: Unread,
}

/// How many current records of a domain hold a value their Source stated and the
/// server cannot read, by element.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Unread {
    /// Those with a birth order or multiple birth that is not read.
    pub births: u64,
    /// Those with an administrative gender that is not read.
    pub genders: u64,
}

/// The body of `POST {base}/operator/domains`, behind the administrator
/// scope.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct NewDomain {
    /// The domain's system, an absolute URI.
    pub system: String,
    /// The domain's name.
    pub name: String,
    /// What the domain is: `local` or `authoritative`.
    pub kind: DomainKind,
    /// The type of its identifiers.
    pub identifier_type: IdentifierType,
    /// The client id of its one Patient Identity Source.
    pub source_client_id: String,
    /// Whether its identifier values are sealed at rest; `true` when absent.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sensitive: Option<bool>,
    /// The IANA name of the time zone the dates of its numbers are days in.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub time_zone: Option<String>,
    /// The body that answers for its records (GDPR Art. 4(7)).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub answered_by: Option<String>,
    /// Why the domain is added.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
}

/// What a change of a domain does to its time zone.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(from = "Option<String>", into = "Option<String>")]
pub enum ZoneChange {
    /// It stays, since the change does not name it.
    #[default]
    Kept,
    /// The domain has none from now on: the change names it `null`.
    Cleared,
    /// It is the zone of this IANA name.
    Named(String),
}

impl ZoneChange {
    /// Returns whether the time zone stays.
    #[must_use]
    pub const fn kept(&self) -> bool {
        matches!(self, Self::Kept)
    }

    /// Returns the name of the new zone, `None` when none is named.
    #[must_use]
    pub fn name(&self) -> Option<&str> {
        match self {
            Self::Named(name) => Some(name),
            Self::Kept | Self::Cleared => None,
        }
    }
}

impl From<Option<String>> for ZoneChange {
    fn from(name: Option<String>) -> Self {
        name.map_or(Self::Cleared, Self::Named)
    }
}

impl From<ZoneChange> for Option<String> {
    fn from(change: ZoneChange) -> Self {
        match change {
            ZoneChange::Named(name) => Some(name),
            ZoneChange::Kept | ZoneChange::Cleared => None,
        }
    }
}

/// The body of `PATCH {base}/operator/domains/{id}`, behind the
/// administrator scope: the fields it names change, the others stay.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct DomainChange {
    /// The new name.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    /// The client id of the new Patient Identity Source.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub source_client_id: Option<String>,
    /// The time zone the dates of its numbers are days in, for the messages after the
    /// change.
    #[serde(skip_serializing_if = "ZoneChange::kept")]
    pub time_zone: ZoneChange,
    /// The body that answers for its records from now on (GDPR Art. 4(7)).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub answered_by: Option<String>,
    /// `true` retires the domain, which then answers as unknown; a retired
    /// domain stays retired.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub retire: bool,
    /// Why the domain changes: required.
    pub reason: String,
}
