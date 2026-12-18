// SPDX-FileCopyrightText: Cadasto B.V.
// SPDX-License-Identifier: BUSL-1.1

//! Compare and decide.
//!
//! `GET /pairs/{pair}` shows one pair with
//! its Compare, Identifiers and Other candidates tabs, and
//! `POST /pairs/{pair}/decide` posts a steward's link, not-a-match or
//! deferral with the reason and the record versions the page read. The
//! decision answers JSON, so a refusal such as `409` shows in place and the
//! page goes on to the next pair itself.

use ferropix_operator_api::candidate::{Candidate, Decided, Decision, Verdict};
use http::Method;
use laravel::inertia::{self, props};
use laravel::prelude::*;

use crate::http::handlers::{filter_word, refused, route_id};
use crate::pix::Pix;
use crate::views::operator::Steward;

/// The tab the address opens.
#[laravel::query]
#[derive(Debug)]
pub struct PairQuery {
    /// `compare`, `identifiers` or `others`.
    pub tab: Option<String>,
}

/// A decision as the page posts it.
#[laravel::input]
#[derive(Debug)]
pub struct DecisionForm {
    /// `link`, `not-a-match` or `defer`.
    pub verdict: String,
    /// For a deferral, the day the pair comes back, `YYYY-MM-DD`.
    pub until: Option<String>,
    /// The version of the first record the page read.
    pub a_version: i32,
    /// The version of the second record the page read.
    pub b_version: i32,
    /// Why.
    pub reason: String,
}

/// `GET /pairs/{pair}`: one pair, on the tab `?tab=` names.
///
/// # Errors
/// Fails with `404` for a path that is no pair id, and with the status of a
/// refused read.
pub async fn show(
    pix: Inject<Pix>,
    Steward(token): Steward,
    request: Request,
) -> laravel::Result<Response> {
    let id = route_id(&request, "pair")?;
    let query: PairQuery = request.query().await?;
    let tab = match query.tab.as_deref() {
        Some("identifiers") => "identifiers",
        Some("others") => "others",
        _ => "compare",
    };
    let pair = pix
        .read::<Candidate>(&token, &["operator", "candidates", &id], &[])
        .await
        .map_err(|error| refused(&error))?;
    Ok(inertia::render("Pairs/Show", props! { pair => pair, tab => tab }).into_response())
}

/// `POST /pairs/{pair}/decide`: decides the pair and answers the outcome,
/// with the next pair of the queue, as JSON.
///
/// # Errors
/// Fails with `404` for a path that is no pair id, `422` for an unknown
/// verdict, and with the status of a refused decision.
pub async fn decide(
    pix: Inject<Pix>,
    Steward(token): Steward,
    request: Request,
) -> laravel::Result<Response> {
    let id = route_id(&request, "pair")?;
    let form: DecisionForm = request.parse()?;
    let verdict = filter_word::<Verdict>(Some(&form.verdict))?.or_abort(422)?;
    let body = Decision {
        verdict,
        until: form.until.filter(|until| !until.is_empty()),
        a_version: form.a_version,
        b_version: form.b_version,
        reason: form.reason.trim().to_owned(),
    };
    let decided = pix
        .send::<_, Decided>(
            Method::POST,
            &token,
            &["operator", "candidates", &id, "decide"],
            &body,
        )
        .await
        .map_err(|error| refused(&error))?;
    Ok(Json(decided)
        .with_header("cache-control", "no-store")
        .into_response())
}
