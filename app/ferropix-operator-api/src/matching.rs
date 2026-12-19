// SPDX-FileCopyrightText: Cadasto B.V.
// SPDX-License-Identifier: BUSL-1.1

//! The matching configuration in effect, `GET {base}/operator/matching`.
//!
//! The thresholds, automatic linking, the blocking keys with the pairs each
//! found, and every field the scorer compares with its comparator, its
//! weights and where each value came from. No specification governs this
//! document: our own design.

use serde::{Deserialize, Serialize};

use crate::configuration::Origin;

/// The days a blocking key's pairs are counted over.
pub const PAIRS_DAYS: u32 = 30;

/// What `GET {base}/operator/matching` answers with.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Matching {
    /// The score at or above which a pair grades certain.
    pub link_at: f64,
    /// The score at or above which a pair grades probable and is queued.
    pub review_at: f64,
    /// The score at or above which a pair grades possible.
    pub possible_at: f64,
    /// Whether a certain pair is linked without a steward.
    pub auto_link: bool,
    /// Where each threshold, automatic linking and the blocking keys came
    /// from.
    pub origins: Origins,
    /// The blocking keys, in the configured order.
    pub blocking_keys: Vec<BlockingKey>,
    /// Every field the scorer compares, in its order.
    pub fields: Vec<FieldWeights>,
}

/// Where the section's single values came from.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Origins {
    /// `link_at`.
    pub link_at: Origin,
    /// `review_at`.
    pub review_at: Origin,
    /// `possible_at`.
    pub possible_at: Origin,
    /// `auto_link`.
    pub auto_link: Origin,
    /// `blocking_keys`.
    pub blocking_keys: Origin,
}

/// One blocking key and what it found.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct BlockingKey {
    /// The key, as `[matching] blocking_keys` names it.
    pub key: String,
    /// The pairs it produced in the last [`PAIRS_DAYS`] days that were
    /// queued for review.
    pub pairs: u64,
}

/// The comparator and the weights of one field.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FieldWeights {
    /// The field, as `[matching.fields]` names it.
    pub field: String,
    /// The comparator the field is read with, as a candidate's evidence
    /// names it.
    pub comparator: String,
    /// The probability the field agrees on a true match.
    pub m: f64,
    /// The probability the field agrees on a non-match.
    pub u: f64,
    /// What the field adds to a score when it agrees, `log2(m / u)`.
    pub agree: f64,
    /// What the field adds to a score when it differs,
    /// `log2((1 - m) / (1 - u))`.
    pub disagree: f64,
    /// What agrees in part, adding half the agreement weight; `None` when
    /// the field agrees whole or not at all.
    pub partial: Option<Partial>,
    /// Where the weights came from: [`Origin::Default`] for the built-in
    /// ones.
    pub origin: Origin,
}

/// What makes a field agree in part.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "kebab-case", deny_unknown_fields)]
pub enum Partial {
    /// A similarity at or above `from` and below `to`.
    Similarity {
        /// The lowest similarity that agrees in part.
        from: f64,
        /// The similarity at which the field agrees whole.
        to: f64,
    },
    /// A similarity as for [`Partial::Similarity`], or agreeing initials.
    SimilarityOrInitials {
        /// The lowest similarity that agrees in part.
        from: f64,
        /// The similarity at which the field agrees whole.
        to: f64,
    },
    /// The day and the month swapped, or one digit off.
    Transposed,
    /// The first `characters` characters equal.
    Prefix {
        /// The characters compared.
        characters: usize,
    },
}

#[cfg(test)]
mod tests {
    use super::Partial;

    #[test]
    fn a_partial_names_its_kind() {
        let text = serde_json::to_string(&Partial::Prefix { characters: 4 }).expect("writes");
        assert_eq!(r#"{"kind":"prefix","characters":4}"#, text);
        let read: Partial = serde_json::from_str(r#"{"kind":"transposed"}"#).expect("reads");
        assert_eq!(Partial::Transposed, read);
    }
}
