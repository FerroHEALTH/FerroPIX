// SPDX-FileCopyrightText: Cadasto B.V.
// SPDX-License-Identifier: BUSL-1.1

//! `GET /`: the overview. Its document holds no identity: the queue's
//! counts, the series and the oldest pairs by id, score and age.

use axum::extract::Extension;
use ferrohealth_session::record::Held;
use ferropix_operator_api::overview::Overview;
use laravel::inertia::{self, props};
use laravel::prelude::*;

use crate::http::handlers::refused;
use crate::pix::Pix;
use crate::views::operator::token;

/// The overview page.
///
/// # Errors
/// Fails with the status of a refused read, `503` for a server that cannot
/// be reached.
pub async fn show(pix: Inject<Pix>, Extension(held): Extension<Held>) -> laravel::Result<Response> {
    let token = token(&held).or_abort(401)?;
    let overview = pix
        .read::<Overview>(&token, &["operator", "overview"], &[])
        .await
        .map_err(|error| refused(&error))?;
    Ok(inertia::render("Overview", props! { overview => overview }).into_response())
}
