// SPDX-FileCopyrightText: Cadasto B.V.
// SPDX-License-Identifier: BUSL-1.1

//! The refusals a stub FerroPIX server answers, as the server writes them.
//!
//! The status and the title come from the table of the book's page of
//! problem types, which the server's own `reference_pages` test holds to its
//! list, so a stub cannot answer a type the server does not have.
//!
//! The document is RFC 9457's; which types there are is our own design.

use ferropix_operator_api::problem::{BASE, Problem};
use wiremock::ResponseTemplate;

/// The page that lists every problem type.
const PAGE: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../../website/book/src/operate/problems.md"
);

/// Why there is no refusal to answer.
#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum ProblemError {
    /// The page could not be read.
    #[error("the page of problem types could not be read")]
    Page(#[from] std::io::Error),
    /// The document could not be written.
    #[error("the problem document could not be written")]
    Document(#[from] serde_json::Error),
    /// The server has no problem type of this code.
    #[error("the server has no problem type `{0}`")]
    Unknown(String),
}

/// The server's answer of the problem type `code`: its status and its
/// problem document.
///
/// # Errors
///
/// Returns [`ProblemError::Unknown`] for a code the server does not have,
/// [`ProblemError::Page`] when the page cannot be read, and
/// [`ProblemError::Document`] when the document cannot be written.
pub fn refusal(code: &str) -> Result<ResponseTemplate, ProblemError> {
    let page = std::fs::read_to_string(PAGE)?;
    let (status, title) =
        listed(&page, code).ok_or_else(|| ProblemError::Unknown(code.to_owned()))?;
    let document = serde_json::to_string(&Problem {
        kind: format!("{BASE}{code}"),
        title: Some(title.to_owned()),
        status: Some(status),
        ..Problem::default()
    })?;
    Ok(ResponseTemplate::new(status)
        .set_body_raw(document, "application/problem+json")
        .insert_header("cache-control", "no-store"))
}

/// The status and the title of `code` in the table of `page`.
fn listed<'a>(page: &'a str, code: &str) -> Option<(u16, &'a str)> {
    let cell = format!("[`{code}`](#{code})");
    page.lines().find_map(|line| {
        let mut cells = line.strip_prefix('|')?.split('|').map(str::trim);
        if cells.next()? != cell {
            return None;
        }
        let status = cells.next()?.trim_matches('`').parse().ok()?;
        Some((status, cells.next()?))
    })
}

#[cfg(test)]
mod tests {
    use super::{ProblemError, refusal};

    #[test]
    fn a_type_the_server_has_is_answered_and_an_invented_one_is_not() {
        for code in ["not-permitted", "already-held", "later-merge", "stale"] {
            assert!(refusal(code).is_ok(), "{code}");
        }
        assert!(matches!(
            refusal("forbidden"),
            Err(ProblemError::Unknown(_))
        ));
    }
}
