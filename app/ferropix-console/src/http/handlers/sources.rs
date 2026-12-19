// SPDX-FileCopyrightText: Cadasto B.V.
// SPDX-License-Identifier: BUSL-1.1

//! The sources.
//!
//! `GET /sources` lists the systems allowed to feed, problems first, and
//! `GET /sources/{source}` is one with its day, its admission, its last
//! messages and the identifier domains it feeds. A source's id is a client id or an HL7 v2
//! sender's facility and application, which the configuration names, so
//! it identifies no one; a message row names the person by the id
//! FerroPIX minted, never by a value.

use ferropix_operator_api::domain::Domain;
use ferropix_operator_api::source::{SourcePage, Sources};
use laravel::inertia::{self, props};
use laravel::prelude::*;

use crate::http::handlers::{domains, refused};
use crate::pix::Pix;
use crate::views::operator::Steward;

/// The longest source id the console asks the server for.
const LONGEST_ID: usize = 200;

/// `GET /sources`: every source.
///
/// # Errors
/// Fails with the status of a refused read.
pub async fn index(pix: Inject<Pix>, Steward(token): Steward) -> laravel::Result<Response> {
    let sources = pix
        .read::<Sources>(&token, &["operator", "sources"], &[])
        .await
        .map_err(|error| refused(&error))?;
    Ok(inertia::render("Sources/Index", props! { sources => sources }).into_response())
}

/// `GET /sources/{source}`: one source.
///
/// # Errors
/// Fails with `404` for an id no configuration could name, and with the
/// status of a refused read.
pub async fn show(
    pix: Inject<Pix>,
    Steward(token): Steward,
    request: Request,
) -> laravel::Result<Response> {
    let id = request
        .route("source")
        .filter(|id| named(id))
        .map(str::to_owned)
        .or_abort(404)?;
    let page = pix
        .read::<SourcePage>(&token, &["operator", "sources", &id], &[])
        .await
        .map_err(|error| refused(&error))?;
    let fed: Vec<Domain> = domains(&pix, &token)
        .await?
        .domains
        .into_iter()
        .filter(|domain| page.source.domains.contains(&domain.system))
        .collect();
    Ok(inertia::render("Sources/Show", props! { page => page, domains => fed }).into_response())
}

/// Whether `id` is one a configuration could name: printable ASCII with no
/// slash, at most [`LONGEST_ID`] long.
fn named(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= LONGEST_ID
        && id
            .bytes()
            .all(|byte| byte.is_ascii_graphic() && byte != b'/')
}

#[cfg(test)]
mod tests {
    use super::named;

    #[test]
    fn a_source_id_is_printable_ascii_without_a_slash() {
        assert!(named("GPNET.ADT"));
        assert!(named("hospital-ehr"));
        assert!(!named(""));
        assert!(!named("a/b"));
        assert!(!named("naïve"));
        assert!(!named(&"x".repeat(201)));
    }
}
