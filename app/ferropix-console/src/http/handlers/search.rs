// SPDX-FileCopyrightText: Cadasto B.V.
// SPDX-License-Identifier: BUSL-1.1

//! Find a person.
//!
//! `GET /search` draws the two forms, and
//! `POST /search/demographics` and `POST /search/identifier` draw them
//! again with the persons the server found. The fields travel in the body
//! only, and the server records the search and every person it shows.

use ferropix_operator_api::search::{DemographicsSearch, IdentifierSearch, Results};
use http::Method;
use laravel::inertia::{self, props};
use laravel::prelude::*;

use crate::http::handlers::{Page, domains, refused};
use crate::pix::Pix;
use crate::views::operator::Steward;

/// The demographic fields, as the form posts them.
#[laravel::input]
#[derive(Debug)]
pub struct DemographicsForm {
    /// The family name.
    pub family: Option<String>,
    /// A given name.
    pub given: Option<String>,
    /// The birth date, `YYYY-MM-DD`.
    pub birth_date: Option<String>,
    /// The administrative gender.
    pub gender: Option<String>,
    /// The postal code.
    pub postal_code: Option<String>,
    /// The page, from 1.
    pub page: Option<u32>,
    /// The persons a page holds: 25, 50 or 100.
    pub size: Option<u32>,
}

/// The identifier fields, as the form posts them.
#[laravel::input]
#[derive(Debug)]
pub struct IdentifierForm {
    /// The domain's system.
    pub system: String,
    /// The identifier value.
    pub value: String,
    /// The page, from 1.
    pub page: Option<u32>,
    /// The persons a page holds: 25, 50 or 100.
    pub size: Option<u32>,
}

/// `GET /search`: the two forms.
///
/// # Errors
/// Fails with the status of a refused read of the domains.
pub async fn show(pix: Inject<Pix>, Steward(token): Steward) -> laravel::Result<Response> {
    let domains = domains(&pix, &token).await?;
    Ok(inertia::render(
        "Search",
        props! { domains => domains, tab => "demographics" },
    )
    .into_response())
}

/// `POST /search/demographics`: one page of the persons the demographic
/// fields find.
///
/// # Errors
/// Fails with `422` for a page size the pager does not offer, and with the status of a refused search.
pub async fn demographics(
    pix: Inject<Pix>,
    Steward(token): Steward,
    request: Request,
) -> laravel::Result<Response> {
    let form: DemographicsForm = request.parse()?;
    let page = Page::of(form.page, form.size)?;
    let filled = |field: Option<String>| {
        field
            .map(|text| text.trim().to_owned())
            .filter(|text| !text.is_empty())
    };
    let body = DemographicsSearch {
        family: filled(form.family),
        given: filled(form.given),
        birth_date: filled(form.birth_date),
        gender: filled(form.gender),
        postal_code: filled(form.postal_code),
        offset: Some(page.offset()),
        limit: Some(page.size),
    };
    let results = pix
        .send::<_, Results>(
            Method::POST,
            &token,
            &["operator", "search", "demographics"],
            &body,
        )
        .await
        .map_err(|error| refused(&error))?;
    let domains = domains(&pix, &token).await?;
    Ok(inertia::render(
        "Search",
        props! { domains => domains, tab => "demographics", results => results, size => page.size },
    )
    .into_response())
}

/// `POST /search/identifier`: one page of the persons an identifier finds.
///
/// # Errors
/// Fails with `422` for a page size the pager does not offer, and with the status of a refused search.
pub async fn identifier(
    pix: Inject<Pix>,
    Steward(token): Steward,
    request: Request,
) -> laravel::Result<Response> {
    let form: IdentifierForm = request.parse()?;
    let page = Page::of(form.page, form.size)?;
    let body = IdentifierSearch {
        system: form.system,
        value: form.value.trim().to_owned(),
        offset: Some(page.offset()),
        limit: Some(page.size),
    };
    let results = pix
        .send::<_, Results>(
            Method::POST,
            &token,
            &["operator", "search", "identifier"],
            &body,
        )
        .await
        .map_err(|error| refused(&error))?;
    let domains = domains(&pix, &token).await?;
    Ok(inertia::render(
        "Search",
        props! { domains => domains, tab => "identifier", results => results, size => page.size },
    )
    .into_response())
}
