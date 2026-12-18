// SPDX-FileCopyrightText: Cadasto B.V.
// SPDX-License-Identifier: BUSL-1.1

//! The pages around the sign-in: sign in, signed out and session expired.
//! None of them reads the server, and none has a prop beyond the shared
//! ones and whether a provider is configured.

use ferrohealth_session::record::Held;
use laravel::inertia::{self, props};
use laravel::prelude::*;

/// `GET /sign-in`: the sign-in page; a steward who is signed in goes home.
///
/// # Errors
/// Fails when the page cannot be rendered.
pub async fn sign_in(request: Request) -> laravel::Result<Response> {
    if matches!(request.extension::<Held>(), Some(Held::SignedIn(_))) {
        return Ok(Redirect::to("/").into_response());
    }
    Ok(page("Auth/SignIn"))
}

/// `GET /signed-out`: the page a sign-out lands on. It clears the
/// encrypted history, so the back button shows no page of the session.
///
/// # Errors
/// Fails when the page cannot be rendered.
pub async fn signed_out() -> laravel::Result<Response> {
    Ok(page("Auth/SignedOut"))
}

/// `GET /session-expired`: the page a request whose session ended lands
/// on, clearing the history as a sign-out does.
///
/// # Errors
/// Fails when the page cannot be rendered.
pub async fn expired() -> laravel::Result<Response> {
    Ok(page("Auth/SessionExpired"))
}

fn page(component: &str) -> Response {
    // NOTE: laravel-rust 0.4 inertia.md, "History encryption": clearing the history
    // rotates its key, so no page of the ended session decrypts again.
    inertia::render(component, props! {})
        .clear_history()
        .into_response()
}
