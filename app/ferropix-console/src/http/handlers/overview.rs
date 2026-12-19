// SPDX-FileCopyrightText: Cadasto B.V.
// SPDX-License-Identifier: BUSL-1.1

//! `GET /`: the overview: the queue's counts, the series, and the oldest
//! pairs with their persons and sources, which the server records as a
//! read of those persons.

use ferropix_operator_api::overview::Overview;
use laravel::inertia::{self, props};
use laravel::prelude::*;

use crate::http::handlers::refused;
use crate::pix::Pix;
use crate::views::operator::Steward;

/// The overview page.
///
/// # Errors
/// Fails with the status of a refused read, `503` for a server that cannot
/// be reached.
pub async fn show(pix: Inject<Pix>, Steward(token): Steward) -> laravel::Result<Response> {
    let overview = pix
        .read::<Overview>(&token, &["operator", "overview"], &[])
        .await
        .map_err(|error| refused(&error))?;
    Ok(inertia::render("Overview", props! { overview => overview }).into_response())
}
