// SPDX-FileCopyrightText: Cadasto B.V.
// SPDX-License-Identifier: BUSL-1.1

//! The console's handlers, one module per resource.

pub mod audit;
pub mod auth;
pub mod commands;
pub mod console;
pub mod domains;
pub mod errors;
pub mod language;
pub mod merges;
pub mod overview;
pub mod pairs;
pub mod persons;
pub mod preferences;
pub mod pseudonyms;
pub mod questions;
pub mod queue;
pub mod search;
pub mod sources;

use http::StatusCode;
use laravel::prelude::*;
use laravel::validation::InvalidInput;
use serde::Serialize;
use serde::de::DeserializeOwned;
use serde::de::IntoDeserializer as _;
use uuid::Uuid;

use ferropix_operator_api::domain::{Domains, MAX_LIMIT};

use crate::pix::{AccessToken, Pix, PixError};

/// The id the matched route's parameter `name` holds (a person, a pair or
/// a merge), as FerroPIX mints it; anything else answers `404` before the
/// server is asked.
///
/// # Errors
/// Fails with `404` for a parameter that is no UUID.
pub fn route_id(request: &Request, name: &str) -> laravel::Result<String> {
    request
        .route(name)
        // NOTE: a parameter that is no UUID names nothing FerroPIX holds, so it answers 404.
        .and_then(|id| Uuid::try_parse(id).ok())
        .map(|id| id.to_string())
        .or_abort(404)
}

/// The id a form posted, as FerroPIX mints it.
///
/// # Errors
/// Fails with `422` for text that is no UUID.
pub fn minted(text: &str) -> laravel::Result<String> {
    // NOTE: text that is no UUID names nothing FerroPIX holds, so it is refused.
    Uuid::try_parse(text.trim())
        .map(|id| id.to_string())
        .map_err(|_not_an_id| laravel::abort(422))
}

/// The filter value `word` from an address or a form, read as the operator
/// API spells it; no value, or an empty one, filters nothing.
///
/// # Errors
/// Fails with `422` for a word the filter does not know.
pub fn filter_word<T: DeserializeOwned>(word: Option<&str>) -> laravel::Result<Option<T>> {
    match word.filter(|word| !word.is_empty()) {
        None => Ok(None),
        Some(word) => T::deserialize(word.into_deserializer())
            .map(Some)
            .map_err(|_unknown: serde::de::value::Error| laravel::abort(422)),
    }
}

/// The checkbox word `text`: `true` or `false`.
///
/// # Errors
/// Fails with `422` for any other word.
pub fn yes(text: &str) -> laravel::Result<bool> {
    match text {
        "true" => Ok(true),
        "false" => Ok(false),
        _ => Err(laravel::abort(422)),
    }
}

/// The text of an optional field a form posted, none when it is blank.
#[must_use]
pub fn stated(text: Option<String>) -> Option<String> {
    text.map(|text| text.trim().to_owned())
        .filter(|text| !text.is_empty())
}

/// The page sizes a reader picks from, as the library's pager offers them.
const SIZES: [u32; 3] = [25, 50, 100];

/// The page of a list a reader asks for.
#[derive(Debug, Clone, Copy)]
pub struct Page {
    /// The page, from 1.
    pub number: u32,
    /// The rows it holds.
    pub size: u32,
}

impl Page {
    /// Reads the page `number`, the first when there is none, at `size` rows,
    /// the smallest size when there is none.
    ///
    /// # Errors
    /// Fails with `422` for a size the pager does not offer.
    pub fn of(number: Option<u32>, size: Option<u32>) -> laravel::Result<Self> {
        let [smallest, ..] = SIZES;
        let size = size.unwrap_or(smallest);
        Ok(Self {
            number: number.unwrap_or(1).max(1),
            size: SIZES
                .into_iter()
                .find(|offered| *offered == size)
                .or_abort(422)?,
        })
    }

    /// The last page of `total` rows at this page's size.
    #[must_use]
    pub fn last(self, total: u64) -> Self {
        let pages = total.div_ceil(u64::from(self.size)).max(1);
        Self {
            // More pages than a number counts leave the largest number, which is past no end.
            number: u32::try_from(pages).unwrap_or(u32::MAX),
            size: self.size,
        }
    }

    /// The rows before this page.
    #[must_use]
    pub fn offset(self) -> u32 {
        self.number.saturating_sub(1).saturating_mul(self.size)
    }

    /// The query a list of the operator API reads this page from, to which a
    /// handler adds its filters.
    #[must_use]
    pub fn asked(self) -> Vec<(&'static str, String)> {
        vec![
            ("offset", self.offset().to_string()),
            ("limit", self.size.to_string()),
        ]
    }
}

/// The system or namespace `text` names: an OID written as digits and dots
/// becomes its `urn:oid:` URI, and anything else goes to the server as
/// written, which holds it to an absolute URI.
#[must_use]
pub fn system(text: &str) -> String {
    let text = text.trim();
    let oid = !text.is_empty()
        && text
            .split('.')
            .all(|arc| !arc.is_empty() && arc.bytes().all(|byte| byte.is_ascii_digit()));
    if oid {
        format!("urn:oid:{text}")
    } else {
        text.to_owned()
    }
}

/// Every identifier domain, which a list, a filter and a search form offer.
///
/// # Errors
/// Fails with the status of a refused read, and `503` for pages that do not
/// go on.
pub async fn domains(pix: &Pix, token: &AccessToken) -> laravel::Result<Domains> {
    let mut read = Domains {
        domains: Vec::new(),
        next: None,
    };
    loop {
        let mut asked = vec![("limit", MAX_LIMIT.to_string())];
        if let Some(after) = &read.next {
            asked.push(("after", after.clone()));
        }
        let page = pix
            .read::<Domains>(token, &["operator", "domains"], &asked)
            .await
            .map_err(|error| refused(&error))?;
        read.domains.extend(page.domains);
        if page.next.is_none() {
            return Ok(Domains { next: None, ..read });
        }
        if page.next == read.next {
            tracing::error!("a page of domains names itself as the page after it");
            return Err(laravel::abort(503));
        }
        read.next = page.next;
    }
}

/// The error a handler answers for a refused or failed call to the server:
/// the server's own 4xx, or `503`, rendered as the `Error` page. The
/// refusal's body never reaches the browser or a log line.
pub fn refused(error: &PixError) -> laravel::Error {
    tracing::warn!(status = %error.status(), kind = error_kind(error), "a call to the FerroPIX server failed");
    laravel::abort(error.status())
}

/// The server's words for a refusal a page explains in a sentence of its own,
/// beside its status.
const EXPLAINED: [&str; 6] = [
    "later-merge",
    "identifier-conflict",
    "message-refused",
    "still-one-person",
    "whose-pseudonym",
    "retired",
];

/// What a page reads of a refusal it explains.
#[derive(Debug, Serialize)]
struct Explained {
    /// The server's word for the refusal.
    refusal: &'static str,
}

/// The JSON answer to a page's decision, merge or undo: what the server made,
/// or its word for a refusal the page explains, kept by no cache.
///
/// # Errors
/// Fails with the status of any other refusal.
pub fn answered<T: Serialize>(answer: Result<T, PixError>) -> laravel::Result<Response> {
    let error = match answer {
        Ok(made) => {
            return Ok(Json(made)
                .with_header("cache-control", "no-store")
                .into_response());
        }
        Err(error) => error,
    };
    let word = EXPLAINED
        .into_iter()
        .find(|word| error.code() == Some(*word));
    match word {
        Some(refusal) => {
            let refusal = Json(Explained { refusal }).with_header("cache-control", "no-store");
            Ok((StatusCode::CONFLICT, refusal).into_response())
        }
        None => Err(refused(&error)),
    }
}

/// The answer to a form's write: on to the page `answer` names, or why not.
///
/// A refusal that is about what the form holds goes back to the form with a
/// word on the field it is about, which the page turns into its sentence;
/// `key` is the field that names a new domain. Any other refusal is
/// [`refused`].
///
/// # Errors
/// Fails with the status of a refusal that is about no field.
pub fn written(answer: Result<String, PixError>, key: Option<&str>) -> laravel::Result<Response> {
    let error = match answer {
        Ok(page) => return Ok(Redirect::to(page).status(303).into_response()),
        Err(error) => error,
    };
    let (field, word) = match (error.code(), key) {
        (Some("already-held"), Some(key)) => (key, "held"),
        (Some("invalid-request"), Some(key)) => (key, "unread"),
        (Some("source-not-admitted"), _) => ("source", "not-admitted"),
        (Some("reason-required"), _) => ("reason", "required"),
        (Some("retired"), _) => ("form", "retired"),
        _ => return Err(refused(&error)),
    };
    Ok(Redirect::back()
        .status(303)
        .with_errors(InvalidInput::new().with(field, word))
        .into_response())
}

fn error_kind(error: &PixError) -> &'static str {
    match error {
        PixError::Refused { .. } => "refused",
        PixError::Unreachable { timeout: true, .. } => "timeout",
        PixError::Unreachable { .. } => "unreachable",
        PixError::Decode(_) => "decode",
    }
}

#[cfg(test)]
mod tests {
    use super::system;

    #[test]
    fn an_oid_becomes_its_urn_and_a_uri_stays_as_written() {
        assert_eq!("urn:oid:2.999.10.3", system(" 2.999.10.3 "));
        assert_eq!("https://example.org/ids", system("https://example.org/ids"));
        assert_eq!("2..3", system("2..3"));
    }
}
