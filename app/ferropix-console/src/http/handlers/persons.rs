// SPDX-FileCopyrightText: Cadasto B.V.
// SPDX-License-Identifier: BUSL-1.1

//! The person pages.
//!
//! `GET /persons` lists every person, the latest change
//! first, `POST /persons` lists those a typed name or id prefix finds, and
//! `GET /persons/{person}` shows one person with its identifiers, records
//! and history. `POST /persons/two-numbers` counts those that
//! hold two different numbers, `POST /persons/shared-numbers` lists the numbers
//! too many persons hold, `POST /persons/{person}/separate` takes one record out
//! of a person, and `POST /persons/{person}/reveal` answers one unmasked value
//! as JSON, which the page holds in React state only. What a steward typed
//! travels in a body, never in an address.

use ferropix_operator_api::person::{Person, Separate, Separated, Whose};
use ferropix_operator_api::persons::{
    PersonFilter, PersonState, Persons, SharedNumbers, TwoNumbers,
};
use ferropix_operator_api::reveal::{Reveal, Revealed, Target};
use http::Method;
use laravel::inertia::{self, props};
use laravel::prelude::*;
use serde::Serialize;

use crate::http::handlers::{Page, answered, domains, filter_word, minted, refused, route_id, yes};
use crate::pix::{AccessToken, Pix};
use crate::preferences::Preferences;
use crate::views::operator::Steward;

/// The filters of the list that identify no one, from the address.
#[laravel::query]
#[derive(Debug)]
pub struct ListQuery {
    /// The state: `active`, `inactive` or `merged`.
    pub state: Option<String>,
    /// The system of a domain the person holds a record in.
    pub domain: Option<String>,
    /// `true` for the persons that hold two different numbers alone.
    pub two_numbers: Option<String>,
    /// The id of a number many persons hold, for its holders alone.
    pub shared_number: Option<String>,
    /// The page, from 1.
    pub page: Option<u32>,
    /// The persons a page holds: 25, 50 or 100.
    pub size: Option<u32>,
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
    /// `true` for the persons that hold two different numbers alone.
    pub two_numbers: Option<String>,
    /// The id of a number many persons hold, for its holders alone.
    pub shared_number: Option<String>,
    /// The page, from 1.
    pub page: Option<u32>,
    /// The persons a page holds.
    pub size: Option<u32>,
}

/// The filters the page draws back into its controls; the text is never
/// among them.
#[derive(Debug, Serialize)]
struct Filters {
    state: Option<PersonState>,
    domain: Option<String>,
    two_numbers: bool,
    shared_number: Option<String>,
    page: u32,
    size: u32,
}

/// `GET /persons`: one page of every person, the latest change first.
///
/// # Errors
/// Fails with `422` for an unknown state, checkbox word or page size, and with the status of a refused
/// read.
pub async fn index(
    pix: Inject<Pix>,
    Steward(token): Steward,
    request: Request,
) -> laravel::Result<Response> {
    let query: ListQuery = request.query().await?;
    let state = filter_word::<PersonState>(query.state.as_deref())?;
    let page = Page::of(query.page, query.size)?;
    let domain = query.domain.filter(|domain| !domain.is_empty());
    let two_numbers = query.two_numbers.as_deref().map_or(Ok(false), yes)?;
    let mut asked = page.asked();
    if let Some(state) = query.state.as_deref().filter(|state| !state.is_empty()) {
        asked.push(("state", state.to_owned()));
    }
    if let Some(domain) = &domain {
        asked.push(("domain", domain.clone()));
    }
    if two_numbers {
        asked.push(("two_numbers", String::from("true")));
    }
    let shared_number = query.shared_number.filter(|number| !number.is_empty());
    if let Some(number) = &shared_number {
        asked.push(("shared_number", number.clone()));
    }
    let persons = pix
        .read::<Persons>(&token, &["operator", "persons"], &asked)
        .await
        .map_err(|error| refused(&error))?;
    let filters = Filters {
        state,
        domain,
        two_numbers,
        shared_number,
        page: page.number,
        size: page.size,
    };
    listed(&pix, &token, persons, filters, false).await
}

/// `POST /persons`: the persons a typed name or id prefix finds.
///
/// # Errors
/// Fails with `422` for an unknown state, checkbox word or page size or a blank text, and with the
/// status of a refused read.
pub async fn filter(
    pix: Inject<Pix>,
    Steward(token): Steward,
    request: Request,
) -> laravel::Result<Response> {
    let form: ListForm = request.parse()?;
    let text = form.text.trim().to_owned();
    if text.is_empty() {
        return Ok(Redirect::to("/persons").status(303).into_response());
    }
    let state = filter_word::<PersonState>(form.state.as_deref())?;
    let page = Page::of(form.page, form.size)?;
    let domain = form.domain.filter(|domain| !domain.is_empty());
    let two_numbers = form.two_numbers.as_deref().map_or(Ok(false), yes)?;
    let shared_number = form.shared_number.filter(|number| !number.is_empty());
    let body = PersonFilter {
        text,
        domain: domain.clone(),
        state,
        two_numbers,
        shared_number: shared_number.clone(),
        offset: page.offset(),
        limit: Some(page.size),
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
    let filters = Filters {
        state,
        domain,
        two_numbers,
        shared_number,
        page: page.number,
        size: page.size,
    };
    listed(&pix, &token, persons, filters, true).await
}

/// Draws the page of `persons` that `filters` admit, `filtered` when a typed text
/// found them.
async fn listed(
    pix: &Pix,
    token: &AccessToken,
    persons: Persons,
    filters: Filters,
    filtered: bool,
) -> laravel::Result<Response> {
    let domains = domains(pix, token).await?;
    Ok(inertia::render(
        "Persons/Index",
        props! { persons => persons, filters => filters, filtered => filtered, domains => domains },
    )
    .into_response())
}

/// `POST /persons/two-numbers`: how many persons hold two different numbers.
///
/// The server reads every record for it, so the overview asks for it once it is
/// drawn and never waits for it.
///
/// # Errors
/// Fails with the status of a refused read.
pub async fn two_numbers(pix: Inject<Pix>, Steward(token): Steward) -> laravel::Result<Response> {
    let count = pix
        .read::<TwoNumbers>(&token, &["operator", "persons", "two-numbers"], &[])
        .await
        .map_err(|error| refused(&error))?;
    Ok(Json(count)
        .with_header("cache-control", "no-store")
        .into_response())
}

/// The numbers the overview names, the most held first.
const NAMED: &str = "10";

/// `POST /persons/shared-numbers`: the numbers too many persons hold to say who
/// a record is about, each masked.
///
/// # Errors
/// Fails with the status of a refused read.
pub async fn shared_numbers(
    pix: Inject<Pix>,
    Steward(token): Steward,
) -> laravel::Result<Response> {
    let numbers = pix
        .read::<SharedNumbers>(
            &token,
            &["operator", "persons", "shared-numbers"],
            &[("limit", String::from(NAMED))],
        )
        .await
        .map_err(|error| refused(&error))?;
    Ok(Json(numbers)
        .with_header("cache-control", "no-store")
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
    Steward(token): Steward,
    request: Request,
) -> laravel::Result<Response> {
    let id = route_id(&request, "person")?;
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

/// A record to take out of the person, as the dialog confirms it.
#[laravel::input]
#[derive(Debug)]
pub struct SeparateForm {
    /// The record's id.
    pub record: String,
    /// The record's version the page shows.
    pub version: u32,
    /// Whose a pseudonym of either patient is: `this-patient`, `other-patient` or `unknown`.
    pub pseudonyms: Option<String>,
    /// Why.
    pub reason: String,
}

/// `POST /persons/{person}/separate`: takes the posted record out of the
/// person, and answers the person it got as JSON.
///
/// # Errors
/// Fails with `404` for a path that is no person id, `422` for a record that is
/// no id, and with the status of a refused separation.
pub async fn separate(
    pix: Inject<Pix>,
    Steward(token): Steward,
    request: Request,
) -> laravel::Result<Response> {
    let id = route_id(&request, "person")?;
    let form: SeparateForm = request.parse()?;
    let body = Separate {
        record: minted(&form.record)?,
        version: form.version,
        pseudonyms: filter_word::<Whose>(form.pseudonyms.as_deref())?,
        reason: form.reason,
    };
    let answer = pix
        .send::<_, Separated>(
            Method::POST,
            &token,
            &["operator", "persons", &id, "separate"],
            &body,
        )
        .await;
    answered(answer)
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
    Steward(token): Steward,
    request: Request,
) -> laravel::Result<Response> {
    let id = route_id(&request, "person")?;
    let seconds = u32::from(u8::from(Preferences::of(&request).reveal_seconds));
    let form: RevealForm = request.parse()?;
    let target = match form.kind.as_str() {
        "record" => Target::Record(form.id),
        "carried" => Target::Carried(form.id),
        "pseudonym" => Target::Pseudonym(form.id),
        "question" => Target::Question(form.id),
        _ => return Err(laravel::abort(422)),
    };
    let body = Reveal {
        target,
        reason: form.reason,
        seconds: Some(seconds),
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
