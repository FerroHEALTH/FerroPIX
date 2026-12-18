// SPDX-FileCopyrightText: Cadasto B.V.
// SPDX-License-Identifier: BUSL-1.1

//! The person pages.
//!
//! `GET /persons` lists every person, the latest change
//! first, `POST /persons` lists those a typed name or id prefix finds, and
//! `GET /persons/{person}` shows one person with its identifiers, records
//! and history. `POST /persons/{person}/reveal` answers one unmasked value
//! as JSON, which the page holds in React state only. What a steward typed
//! travels in a body, never in an address.

use axum::extract::Extension;
use ferrohealth_session::record::Held;
use ferropix_operator_api::person::Person;
use ferropix_operator_api::persons::{PersonFilter, PersonState, Persons};
use ferropix_operator_api::reveal::{Reveal, Revealed, Target};
use http::Method;
use laravel::inertia::{self, props};
use laravel::prelude::*;
use serde::Serialize;

use crate::http::handlers::{domains, person_id, refused};
use crate::pix::Pix;
use crate::views::operator::token;

/// The rows a page of the list holds.
const PAGE: u32 = 25;

/// The filters of the list that identify no one, from the address.
#[laravel::query]
#[derive(Debug)]
pub struct ListQuery {
    /// The state: `active`, `inactive` or `merged`.
    pub state: Option<String>,
    /// The system of a domain the person holds a record in.
    pub domain: Option<String>,
    /// The page, from 1.
    #[default = 1]
    pub page: u32,
}

/// The list's filters as a form posts them, with the typed text.
#[laravel::input]
#[derive(Debug)]
pub struct ListForm {
    /// A name or the start of a person id.
    pub text: String,
    /// The state.
    pub state: Option<String>,
    /// The system of a domain.
    pub domain: Option<String>,
    /// The page, from 1.
    pub page: Option<u32>,
}

/// The filters the page draws back into its controls; the text is never
/// among them.
#[derive(Debug, Serialize)]
struct Filters {
    state: Option<PersonState>,
    domain: Option<String>,
    page: u32,
}

/// Reads `state` as the list's state filter, refusing a word it does not
/// know with `422`.
fn state_of(state: Option<&str>) -> laravel::Result<Option<PersonState>> {
    match state.filter(|state| !state.is_empty()) {
        None => Ok(None),
        Some("active") => Ok(Some(PersonState::Active)),
        Some("inactive") => Ok(Some(PersonState::Inactive)),
        Some("merged") => Ok(Some(PersonState::Merged)),
        Some(_) => Err(laravel::abort(422)),
    }
}

/// The offset of `page` at [`PAGE`] rows a page.
fn offset_of(page: u32) -> u32 {
    page.saturating_sub(1).saturating_mul(PAGE)
}

/// `GET /persons`: one page of every person, the latest change first.
///
/// # Errors
/// Fails with `422` for an unknown state, and with the status of a refused
/// read.
pub async fn index(
    pix: Inject<Pix>,
    Extension(held): Extension<Held>,
    request: Request,
) -> laravel::Result<Response> {
    let token = token(&held).or_abort(401)?;
    let query: ListQuery = request.query().await?;
    let state = state_of(query.state.as_deref())?;
    let page = query.page.max(1);
    let domain = query.domain.filter(|domain| !domain.is_empty());
    let mut asked: Vec<(&str, String)> = vec![
        ("offset", offset_of(page).to_string()),
        ("limit", PAGE.to_string()),
    ];
    if let Some(state) = query.state.as_deref().filter(|state| !state.is_empty()) {
        asked.push(("state", state.to_owned()));
    }
    if let Some(domain) = &domain {
        asked.push(("domain", domain.clone()));
    }
    let persons = pix
        .read::<Persons>(&token, &["operator", "persons"], &asked)
        .await
        .map_err(|error| refused(&error))?;
    let domains = domains(&pix, &token).await?;
    let filters = Filters {
        state,
        domain,
        page,
    };
    Ok(inertia::render(
        "Persons/Index",
        props! { persons => persons, filters => filters, filtered => false, domains => domains },
    )
    .into_response())
}

/// `POST /persons`: the persons a typed name or id prefix finds.
///
/// # Errors
/// Fails with `422` for an unknown state or a blank text, and with the
/// status of a refused read.
pub async fn filter(
    pix: Inject<Pix>,
    Extension(held): Extension<Held>,
    request: Request,
) -> laravel::Result<Response> {
    let token = token(&held).or_abort(401)?;
    let form: ListForm = request.parse()?;
    let text = form.text.trim().to_owned();
    if text.is_empty() {
        return Ok(Redirect::to("/persons").status(303).into_response());
    }
    let state = state_of(form.state.as_deref())?;
    let page = form.page.unwrap_or(1).max(1);
    let domain = form.domain.filter(|domain| !domain.is_empty());
    let body = PersonFilter {
        text,
        domain: domain.clone(),
        state,
        offset: offset_of(page),
        limit: Some(PAGE),
    };
    let persons = pix
        .send::<_, Persons>(
            Method::POST,
            &token,
            &["operator", "persons", "filter"],
            &body,
        )
        .await
        .map_err(|error| refused(&error))?;
    let domains = domains(&pix, &token).await?;
    let filters = Filters {
        state,
        domain,
        page,
    };
    Ok(inertia::render(
        "Persons/Index",
        props! { persons => persons, filters => filters, filtered => true, domains => domains },
    )
    .into_response())
}

/// The tab a person page opens on.
#[laravel::query]
#[derive(Debug)]
pub struct ShowQuery {
    /// `identifiers`, `records` or `history`.
    #[default]
    pub tab: String,
}

/// `GET /persons/{person}`: one person. The server records the view.
///
/// # Errors
/// Fails with `404` for a path that is no person id, and with the status
/// of a refused read.
pub async fn show(
    pix: Inject<Pix>,
    Extension(held): Extension<Held>,
    request: Request,
) -> laravel::Result<Response> {
    let token = token(&held).or_abort(401)?;
    let id = person_id(&request)?;
    let query: ShowQuery = request.query().await?;
    let tab = match query.tab.as_str() {
        "records" | "history" => query.tab,
        _ => String::from("identifiers"),
    };
    let person = pix
        .read::<Person>(&token, &["operator", "persons", &id], &[])
        .await
        .map_err(|error| refused(&error))?;
    Ok(inertia::render("Persons/Show", props! { person => person, tab => tab }).into_response())
}

/// What a reveal posts: the handle the page holds and the steward's reason.
#[laravel::input]
#[derive(Debug)]
pub struct RevealForm {
    /// `record`, `carried` or `pseudonym`.
    pub kind: String,
    /// The handle's id.
    pub id: String,
    /// Why the steward reveals it.
    pub reason: String,
}

/// `POST /persons/{person}/reveal`: one unmasked value, as JSON with no
/// store, never as a page prop.
///
/// # Errors
/// Fails with `404` for a path that is no person id, `422` for an unknown
/// handle kind, and with the status of a refused reveal.
pub async fn reveal(
    pix: Inject<Pix>,
    Extension(held): Extension<Held>,
    request: Request,
) -> laravel::Result<Response> {
    let token = token(&held).or_abort(401)?;
    let id = person_id(&request)?;
    let form: RevealForm = request.parse()?;
    let target = match form.kind.as_str() {
        "record" => Target::Record(form.id),
        "carried" => Target::Carried(form.id),
        "pseudonym" => Target::Pseudonym(form.id),
        _ => return Err(laravel::abort(422)),
    };
    let body = Reveal {
        target,
        reason: form.reason,
        seconds: None,
    };
    let revealed = pix
        .send::<_, Revealed>(
            Method::POST,
            &token,
            &["operator", "persons", &id, "reveal"],
            &body,
        )
        .await
        .map_err(|error| refused(&error))?;
    Ok(Json(revealed)
        .with_header("cache-control", "no-store")
        .into_response())
}
