// SPDX-FileCopyrightText: Cadasto B.V.
// SPDX-License-Identifier: BUSL-1.1

//! The list of every person, the latest change first.
//!
//! `GET {base}/operator/persons` filters by values that identify no one, and
//! `POST {base}/operator/persons/filter` adds text that may name someone,
//! which never sits in a URL.

use std::fmt;

use serde::{Deserialize, Serialize};

use crate::patient::{DomainRef, Masked, Summary};

/// The rows a page of a list holds when the request names no limit.
pub const DEFAULT_LIMIT: u32 = 50;

/// The most rows a page of a list holds, whatever the request asks.
pub const MAX_LIMIT: u32 = 100;

/// Where a person stands in the list.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PersonState {
    /// Active, with at least one live record: an active, unremoved record in
    /// an unretired domain.
    Active,
    /// Active with no live record left.
    Inactive,
    /// Merged into a survivor.
    Merged,
}

/// The filters of the list that identify no one, the query string of
/// `GET {base}/operator/persons`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PersonQuery {
    /// Only persons with a live record in the domain of this system.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub domain: Option<String>,
    /// Only persons in this state.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub state: Option<PersonState>,
    /// Only persons that hold two different numbers in a domain that gives a
    /// person one.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub two_numbers: bool,
    /// Only persons that hold the number of this id, one that many persons
    /// hold.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub shared_number: Option<String>,
    /// The persons skipped before this page.
    #[serde(default)]
    pub offset: u32,
    /// The persons a page holds, at most [`MAX_LIMIT`].
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub limit: Option<u32>,
}

/// The body of `POST {base}/operator/persons/filter`: the filters of
/// [`PersonQuery`] and the text.
#[derive(Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PersonFilter {
    /// A person id's first characters, or words each of which starts a
    /// family or a given name of the person.
    pub text: String,
    /// Only persons with a live record in the domain of this system.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub domain: Option<String>,
    /// Only persons in this state.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub state: Option<PersonState>,
    /// Only persons that hold two different numbers in a domain that gives a
    /// person one.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub two_numbers: bool,
    /// Only persons that hold the number of this id, one that many persons
    /// hold.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub shared_number: Option<String>,
    /// The persons skipped before this page.
    #[serde(default)]
    pub offset: u32,
    /// The persons a page holds, at most [`MAX_LIMIT`].
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub limit: Option<u32>,
}

impl fmt::Debug for PersonFilter {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("PersonFilter")
            .field("text", &"***")
            .field("domain", &self.domain)
            .field("state", &self.state)
            .field("two_numbers", &self.two_numbers)
            .field("shared_number", &self.shared_number)
            .field("offset", &self.offset)
            .field("limit", &self.limit)
            .finish()
    }
}

/// One person of the list.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PersonRow {
    /// The person's id.
    pub id: String,
    /// Where the person stands.
    pub state: PersonState,
    /// The name, birth date and sex the PDQm Supplier serves for the person.
    pub summary: Summary,
    /// How many live records the person holds.
    pub records: u64,
    /// The domains of those records, by system, each once.
    pub domains: Vec<DomainRef>,
    /// When the person last changed, RFC 3339 UTC.
    pub changed_at: String,
}

/// What `GET {base}/operator/persons` and `POST {base}/operator/persons/filter`
/// answer with: one page, the latest change first.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Persons {
    /// How many persons the filter admits.
    pub total: u64,
    /// The persons skipped before this page.
    pub offset: u32,
    /// The offset of the next page, when persons follow this one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub next: Option<u32>,
    /// The persons of this page.
    pub rows: Vec<PersonRow>,
}

/// What `GET {base}/operator/persons/two-numbers` answers with.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TwoNumbers {
    /// How many persons hold two different numbers in a domain that gives a
    /// person one.
    pub persons: u64,
}

/// The page `GET {base}/operator/persons/shared-numbers` asks for.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SharedNumberQuery {
    /// The numbers skipped before this page.
    #[serde(default)]
    pub offset: u32,
    /// The numbers a page holds, at most [`MAX_LIMIT`].
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub limit: Option<u32>,
}

/// One number of an authoritative domain that more persons hold than one
/// number can belong to, so it joins nobody.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SharedNumber {
    /// Its id, which the persons list filters on.
    pub id: String,
    /// The domain it is a number of.
    pub domain: DomainRef,
    /// The number, masked.
    pub last: Masked,
    /// How many persons hold it.
    pub persons: u64,
    /// When a feed found it, RFC 3339 UTC.
    pub noted_at: String,
}

/// What `GET {base}/operator/persons/shared-numbers` answers with: one page,
/// the number the most persons hold first.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SharedNumbers {
    /// How many such numbers there are.
    pub total: u64,
    /// The numbers skipped before this page.
    pub offset: u32,
    /// The offset of the next page, when numbers follow this one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub next: Option<u32>,
    /// The numbers of this page.
    pub rows: Vec<SharedNumber>,
}

#[cfg(test)]
mod tests {
    use super::{PersonFilter, PersonQuery, PersonState};

    #[test]
    fn a_filter_s_debug_shows_no_text_and_the_query_reads_a_state() {
        let filter = PersonFilter {
            text: String::from("Proefsma"),
            ..PersonFilter::default()
        };
        assert!(!format!("{filter:?}").contains("Proefsma"));
        let query: PersonQuery =
            serde_json::from_str(r#"{"state":"inactive","offset":50}"#).expect("a query");
        assert_eq!(Some(PersonState::Inactive), query.state);
        assert!(serde_json::from_str::<PersonQuery>(r#"{"text":"a"}"#).is_err());
    }
}
