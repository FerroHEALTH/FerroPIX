// SPDX-FileCopyrightText: Cadasto B.V.
// SPDX-License-Identifier: BUSL-1.1

//! What the person list and the merge list share: their routes, the page a
//! request asks for, and the text filter read as an id prefix or as names.
//!
//! The routes of the deliveries, of the subscriptions and of a separation are
//! served here too.
//!
//! An id prefix is read through the primary key as the range of uuids that
//! start with it, and each name word as the prefix of a family or a given
//! name, through the folded keys the PDQm search reads
//! (`pix.person_search_key`). No specification governs the lists: our own
//! design (`docs/architecture.md` §12.4).

use std::sync::Arc;

use axum::extract::Request;
use axum::routing::{MethodFilter, MethodRouter, on};
use ferropix_operator_api::persons::{DEFAULT_LIMIT, MAX_LIMIT};
use http::Method;
use sqlx::{Postgres, QueryBuilder};
use uuid::Uuid;

use crate::auth::table::Route;
use crate::operator::{
    Operator, deliveries, erased_numbers, erasures, merged, persons, questions, separate,
    shared_numbers, subscriptions, two_numbers,
};

/// The most name words a text filter reads; the rest are left out.
const WORDS: usize = 4;

/// The fewest characters an id prefix holds, so a short word is a name.
const ID_PREFIX: usize = 4;

/// Returns the handler of `route` when it is a route of the two lists or of
/// the deliveries, under `filter`.
#[must_use]
pub fn handler(
    route: &Route,
    filter: MethodFilter,
    operator: &Arc<Operator>,
) -> Option<MethodRouter> {
    let operator = Arc::clone(operator);
    let handler = match (route.method.clone(), route.path) {
        (Method::GET, "/operator/persons") => on(filter, move |request: Request| {
            let operator = Arc::clone(&operator);
            async move { persons::list(&operator, request).await }
        }),
        (Method::POST, "/operator/persons/filter") => on(filter, move |request: Request| {
            let operator = Arc::clone(&operator);
            async move { persons::filter(&operator, request).await }
        }),
        (Method::GET, "/operator/persons/two-numbers") => on(filter, move || {
            let operator = Arc::clone(&operator);
            async move { two_numbers::count(&operator).await }
        }),
        (Method::POST, "/operator/erasures/preview") => on(filter, move |request: Request| {
            let operator = Arc::clone(&operator);
            async move { erasures::preview(&operator, request).await }
        }),
        (Method::POST, "/operator/erasures") => on(filter, move |request: Request| {
            let operator = Arc::clone(&operator);
            async move { erasures::create(&operator, request).await }
        }),
        (Method::POST, "/operator/persons/{id}/separate") => on(filter, move |request: Request| {
            let operator = Arc::clone(&operator);
            async move { separate::answer(&operator, request).await }
        }),
        (Method::GET, "/operator/persons/shared-numbers") => on(filter, move |request: Request| {
            let operator = Arc::clone(&operator);
            async move { shared_numbers::list(&operator, request).await }
        }),
        (Method::GET, "/operator/merges") => on(filter, move |request: Request| {
            let operator = Arc::clone(&operator);
            async move { merged::list(&operator, request).await }
        }),
        (Method::POST, "/operator/merges/filter") => on(filter, move |request: Request| {
            let operator = Arc::clone(&operator);
            async move { merged::filter(&operator, request).await }
        }),
        (Method::GET, "/operator/merges/{id}") => on(filter, move |request: Request| {
            let operator = Arc::clone(&operator);
            async move { merged::one(&operator, request).await }
        }),
        (Method::POST, "/operator/erased-numbers/accept") => on(filter, move |request: Request| {
            let operator = Arc::clone(&operator);
            async move { erased_numbers::accept(&operator, request).await }
        }),
        (Method::GET, "/operator/questions") => on(filter, move |request: Request| {
            let operator = Arc::clone(&operator);
            async move { questions::list(&operator, request).await }
        }),
        (Method::GET, "/operator/questions/{id}") => on(filter, move |request: Request| {
            let operator = Arc::clone(&operator);
            async move { questions::one(&operator, request).await }
        }),
        (Method::POST, "/operator/questions/{id}/answer") => on(filter, move |request: Request| {
            let operator = Arc::clone(&operator);
            async move { questions::answer(&operator, request).await }
        }),
        (Method::POST, "/operator/questions/{id}/undo") => on(filter, move |request: Request| {
            let operator = Arc::clone(&operator);
            async move { questions::undo(&operator, request).await }
        }),
        (Method::GET, "/operator/deliveries") => on(filter, move || {
            let operator = Arc::clone(&operator);
            async move { deliveries::list(&operator).await }
        }),
        (Method::POST, "/operator/deliveries/{id}/retry") => on(filter, move |request: Request| {
            let operator = Arc::clone(&operator);
            async move { deliveries::retry(&operator, request).await }
        }),
        (Method::POST, "/operator/deliveries/{id}/skip") => on(filter, move |request: Request| {
            let operator = Arc::clone(&operator);
            async move { deliveries::skip(&operator, request).await }
        }),
        (Method::GET, "/operator/subscriptions") => on(filter, move || {
            let operator = Arc::clone(&operator);
            async move { subscriptions::list(&operator).await }
        }),
        (Method::POST, "/operator/subscriptions/{id}/client") => {
            on(filter, move |request: Request| {
                let operator = Arc::clone(&operator);
                async move { subscriptions::assign(&operator, request).await }
            })
        }
        (Method::POST, "/operator/subscriptions/{id}/end") => {
            on(filter, move |request: Request| {
                let operator = Arc::clone(&operator);
                async move { subscriptions::end(&operator, request).await }
            })
        }
        _ => return None,
    };
    Some(handler)
}

/// The page a list request asks for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Page {
    /// The rows skipped before the page.
    pub offset: u32,
    /// The rows the page holds, bounded by [`MAX_LIMIT`].
    pub limit: u32,
}

impl Page {
    /// Returns the page of `offset` and `limit`, the limit bounded.
    #[must_use]
    pub fn of(offset: u32, limit: Option<u32>) -> Self {
        Self {
            offset,
            limit: limit.unwrap_or(DEFAULT_LIMIT).clamp(1, MAX_LIMIT),
        }
    }

    /// Returns the offset of the page after this one, which showed `shown`
    /// of `total` rows, when rows follow it.
    #[must_use]
    pub fn next(self, shown: usize, total: u64) -> Option<u32> {
        let shown = u32::try_from(shown).unwrap_or(u32::MAX);
        let end = self.offset.saturating_add(shown);
        (shown > 0 && u64::from(end) < total).then_some(end)
    }
}

/// A text filter, read as an id prefix and as name words.
#[derive(Clone, PartialEq, Eq, Default)]
pub struct Text {
    /// The uuids a prefix of hex digits and hyphens spans, lowest and
    /// highest.
    pub ids: Option<(Uuid, Uuid)>,
    /// The words, each to start a family or a given name.
    pub words: Vec<String>,
}

impl std::fmt::Debug for Text {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Text")
            .field("ids", &self.ids.is_some())
            .field("words", &self.words.len())
            .finish()
    }
}

impl Text {
    /// Reads `text`: the id prefix it spells, when it is one, and its words.
    /// A blank text filters nothing and reads as `None`.
    #[must_use]
    pub fn read(text: &str) -> Option<Self> {
        let words: Vec<String> = text
            .split_whitespace()
            .take(WORDS)
            .map(str::to_owned)
            .collect();
        if words.is_empty() {
            return None;
        }
        let ids = match words.as_slice() {
            [only] => id_range(only),
            _ => None,
        };
        Some(Self { ids, words })
    }

    /// Pushes the condition that `column`, a person id, passes this filter.
    pub fn push_person(&self, query: &mut QueryBuilder<Postgres>, column: &str) {
        query.push("(");
        self.push_ids(query, column);
        query.push(" OR (true");
        self.push_names(query, column);
        query.push("))");
    }

    /// Pushes the condition that `column`, an id, lies in the prefix's range,
    /// or `false` when the text spells no prefix.
    pub fn push_ids(&self, query: &mut QueryBuilder<Postgres>, column: &str) {
        match self.ids {
            Some((low, high)) => {
                query.push(format_args!("{column} BETWEEN "));
                query.push_bind(low);
                query.push(" AND ");
                query.push_bind(high);
            }
            None => {
                query.push("false");
            }
        }
    }

    /// Pushes ` AND` one condition per word that `column`, a person id,
    /// holds a family or a given name the word starts.
    pub fn push_names(&self, query: &mut QueryBuilder<Postgres>, column: &str) {
        for word in &self.words {
            query.push(format_args!(
                " AND {column} IN (SELECT k.person_id FROM pix.person_search_key k WHERE k.folded ^@ pix.folded_key('f', "
            ));
            query.push_bind(word.clone());
            query.push(") OR k.folded ^@ pix.folded_key('g', ");
            query.push_bind(word.clone());
            query.push("))");
        }
    }
}

/// Returns the lowest and highest uuid that start with `prefix`, when it is
/// at least [`ID_PREFIX`] hex digits, hyphens placed as a uuid places them.
fn id_range(prefix: &str) -> Option<(Uuid, Uuid)> {
    const HYPHENS: [usize; 4] = [8, 13, 18, 23];
    let mut digits = String::with_capacity(32);
    for (position, character) in prefix.chars().enumerate() {
        if character == '-' {
            if !HYPHENS.contains(&position) {
                return None;
            }
        } else if character.is_ascii_hexdigit() && digits.len() < 32 {
            digits.push(character.to_ascii_lowercase());
        } else {
            return None;
        }
    }
    if digits.len() < ID_PREFIX {
        return None;
    }
    let pad = |fill: char| {
        let mut full = digits.clone();
        full.extend(std::iter::repeat_n(fill, 32 - digits.len()));
        Uuid::try_parse(&full).ok()
    };
    Some((pad('0')?, pad('f')?))
}

#[cfg(test)]
mod tests {
    use super::{Page, Text};

    #[test]
    fn a_page_bounds_its_limit_and_names_the_next_offset_while_rows_follow() {
        assert_eq!(100, Page::of(0, Some(1_000)).limit);
        assert_eq!(1, Page::of(0, Some(0)).limit);
        assert_eq!(50, Page::of(0, None).limit);
        let page = Page::of(50, Some(50));
        assert_eq!(Some(100), page.next(50, 120));
        assert_eq!(None, page.next(50, 100));
        assert_eq!(None, page.next(0, 120));
    }

    #[test]
    fn a_hex_prefix_spans_its_uuids_and_a_name_spans_none() {
        let text = Text::read(" 0193F2a4-7c ").expect("a text");
        let (low, high) = text.ids.expect("an id prefix");
        assert_eq!("0193f2a4-7c00-0000-0000-000000000000", low.to_string());
        assert_eq!("0193f2a4-7cff-ffff-ffff-ffffffffffff", high.to_string());
        assert_eq!(vec![String::from("0193F2a4-7c")], text.words);
        assert!(Text::read("abe").expect("a word").ids.is_none());
        assert!(Text::read("0193f-2a4").expect("a word").ids.is_none());
        assert!(Text::read("Proefsma").expect("a word").ids.is_none());
        assert!(Text::read("0193 f2a4").expect("two words").ids.is_none());
        assert!(Text::read("   ").is_none());
        assert_eq!(4, Text::read("a b c d e f").expect("words").words.len());
    }

    #[test]
    fn a_text_s_debug_shows_no_word() {
        let text = Text::read("Proefsma").expect("a word");
        assert!(!format!("{text:?}").contains("Proefsma"));
    }
}
