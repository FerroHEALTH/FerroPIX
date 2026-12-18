// SPDX-FileCopyrightText: Cadasto B.V.
// SPDX-License-Identifier: BUSL-1.1

//! The console's handlers, one module per resource.

pub mod auth;
pub mod errors;
pub mod language;
pub mod merges;
pub mod overview;
pub mod persons;
pub mod search;

use laravel::prelude::*;
use uuid::Uuid;

use ferropix_operator_api::domain::Domains;

use crate::pix::{AccessToken, Pix, PixError};

/// The person id the matched route's `{person}` names, as FerroPIX mints
/// it; anything else answers `404` before the server is asked.
///
/// # Errors
/// Fails with `404` for a parameter that is no UUID.
pub fn person_id(request: &Request) -> laravel::Result<String> {
    request
        .route("person")
        // NOTE: a parameter that is no UUID names no person, so it answers 404.
        .and_then(|id| Uuid::try_parse(id).ok())
        .map(|id| id.to_string())
        .or_abort(404)
}

/// The identifier domains, at most a hundred, that a filter or a search
/// form offers.
///
/// # Errors
/// Fails with the status of a refused read.
pub async fn domains(pix: &Pix, token: &AccessToken) -> laravel::Result<Domains> {
    pix.read::<Domains>(
        token,
        &["operator", "domains"],
        &[("limit", String::from("100"))],
    )
    .await
    .map_err(|error| refused(&error))
}

/// The error a handler answers for a refused or failed call to the server:
/// the server's own 4xx, or `503`, rendered as the `Error` page. The
/// refusal's body never reaches the browser or a log line.
pub fn refused(error: &PixError) -> laravel::Error {
    tracing::warn!(status = %error.status(), kind = error_kind(error), "a call to the FerroPIX server failed");
    laravel::abort(error.status())
}

fn error_kind(error: &PixError) -> &'static str {
    match error {
        PixError::Refused { .. } => "refused",
        PixError::Unreachable { timeout: true, .. } => "timeout",
        PixError::Unreachable { .. } => "unreachable",
        PixError::Decode(_) => "decode",
    }
}
