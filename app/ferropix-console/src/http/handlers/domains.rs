// SPDX-FileCopyrightText: Cadasto B.V.
// SPDX-License-Identifier: BUSL-1.1

//! The identifier domains.
//!
//! `GET /domains` lists them and `GET /domains/{domain}` is one with its
//! feeds and the sources that feed it: its Source and the HL7 v2 senders
//! whose configuration names it. `GET /domains/new` and `GET /domains/{domain}/edit` draw the
//! form, and `POST /domains` and `POST /domains/{domain}` send it; the
//! server takes a write from an administrator alone. A feed row names its
//! person by the id FerroPIX minted, never by a value.

use ferropix_operator_api::domain::{Domain, DomainChange, DomainPage, NewDomain};
use ferropix_operator_api::patient::{DomainKind, IdentifierType};
use ferropix_operator_api::source::{Source, Sources};
use http::Method;
use laravel::inertia::{self, props};
use laravel::prelude::*;

use crate::http::handlers::{domains, refused, refused_form, route_id, stated, system, yes};
use crate::pix::{AccessToken, Pix};
use crate::views::operator::{Steward, administrator};

/// A new domain as the form posts it.
#[laravel::input]
#[derive(Debug)]
pub struct DomainForm {
    /// The name.
    pub name: String,
    /// The system: an OID, written as digits and dots, or an absolute URI.
    pub system: String,
    /// The client id of its Source.
    pub source: String,
    /// `local` or `national`.
    pub kind: String,
    /// The type of its identifiers, by its code such as `MR`.
    pub identifier_type: String,
    /// Whether a reveal asks for a reason: `true` or `false`.
    pub sensitive: String,
    /// Why; empty for none.
    pub reason: Option<String>,
}

/// A change of a domain as the form posts it.
#[laravel::input]
#[derive(Debug)]
pub struct ChangeForm {
    /// The new name.
    pub name: String,
    /// The client id of its Source.
    pub source: String,
    /// Whether the domain is retired: `true` or `false`.
    pub retire: String,
    /// Why.
    pub reason: String,
}

/// `GET /domains`: every identifier domain.
///
/// # Errors
/// Fails with the status of a refused read.
pub async fn index(pix: Inject<Pix>, Steward(token): Steward) -> laravel::Result<Response> {
    let domains = domains(&pix, &token).await?;
    Ok(inertia::render("Domains/Index", props! { domains => domains.domains }).into_response())
}

/// `GET /domains/{domain}`: one domain with its feeds.
///
/// # Errors
/// Fails with `404` for a path that is no domain id, and with the status of
/// a refused read.
pub async fn show(
    pix: Inject<Pix>,
    Steward(token): Steward,
    request: Request,
) -> laravel::Result<Response> {
    let id = route_id(&request, "domain")?;
    let page = pix
        .read::<DomainPage>(&token, &["operator", "domains", &id], &[])
        .await
        .map_err(|error| refused(&error))?;
    let sources = sources(&pix, &token).await?;
    let feeding: Vec<Source> = sources
        .sources
        .into_iter()
        .filter(|source| {
            source.id == page.domain.source_client_id
                || source.domains.contains(&page.domain.system)
        })
        .collect();
    Ok(
        inertia::render("Domains/Show", props! { page => page, sources => feeding })
            .into_response(),
    )
}

/// `GET /domains/new`: the form of a new domain, for an administrator.
///
/// # Errors
/// Fails with `403` for a steward without the admin role, and with the status
/// of a refused read.
pub async fn create(
    pix: Inject<Pix>,
    Steward(token): Steward,
    request: Request,
) -> laravel::Result<Response> {
    administrator(&request, pix.admin_scope())?;
    let sources = sources(&pix, &token).await?;
    let none: Option<Domain> = None;
    Ok(inertia::render(
        "Domains/Edit",
        props! { domain => none, sources => sources.sources },
    )
    .into_response())
}

/// `GET /domains/{domain}/edit`: the form of a change of one domain, for an
/// administrator.
///
/// # Errors
/// Fails with `403` for a steward without the admin role, `404` for a path that is no domain id, and with the status of
/// a refused read.
pub async fn edit(
    pix: Inject<Pix>,
    Steward(token): Steward,
    request: Request,
) -> laravel::Result<Response> {
    administrator(&request, pix.admin_scope())?;
    let id = route_id(&request, "domain")?;
    let page = pix
        .read::<DomainPage>(&token, &["operator", "domains", &id], &[])
        .await
        .map_err(|error| refused(&error))?;
    let sources = sources(&pix, &token).await?;
    Ok(inertia::render(
        "Domains/Edit",
        props! { domain => Some(page.domain), sources => sources.sources },
    )
    .into_response())
}

/// `POST /domains`: adds a domain and goes on to it.
///
/// # Errors
/// Fails with `422` for a kind, an identifier type or a sensitivity the form
/// does not offer, and with the status of a refused write.
pub async fn store(
    pix: Inject<Pix>,
    Steward(token): Steward,
    request: Request,
) -> laravel::Result<Response> {
    let form: DomainForm = request.parse()?;
    let kind = match form.kind.as_str() {
        "local" => DomainKind::Local,
        "national" => DomainKind::Authoritative,
        _ => return Err(laravel::abort(422)),
    };
    let identifier_type = IdentifierType::from_code(&form.identifier_type).or_abort(422)?;
    let body = NewDomain {
        system: system(&form.system),
        name: form.name.trim().to_owned(),
        kind,
        identifier_type,
        source_client_id: form.source.trim().to_owned(),
        sensitive: Some(yes(&form.sensitive)?),
        reason: stated(form.reason),
    };
    let answer = pix
        .send::<_, Domain>(Method::POST, &token, &["operator", "domains"], &body)
        .await;
    match answer {
        Ok(domain) => Ok(Redirect::to(format!("/domains/{}", domain.id))
            .status(303)
            .into_response()),
        Err(error) => refused_form(&error, Some("system")),
    }
}

/// `POST /domains/{domain}`: changes one domain and goes back to it.
///
/// # Errors
/// Fails with `404` for a path that is no domain id, `422` for a retirement
/// the form does not offer, and with the status of a refused write.
pub async fn update(
    pix: Inject<Pix>,
    Steward(token): Steward,
    request: Request,
) -> laravel::Result<Response> {
    let id = route_id(&request, "domain")?;
    let form: ChangeForm = request.parse()?;
    let body = DomainChange {
        name: Some(form.name.trim().to_owned()),
        source_client_id: Some(form.source.trim().to_owned()),
        retire: yes(&form.retire)?,
        reason: form.reason.trim().to_owned(),
    };
    let answer = pix
        .send::<_, Domain>(Method::PATCH, &token, &["operator", "domains", &id], &body)
        .await;
    match answer {
        Ok(_changed) => Ok(Redirect::to(format!("/domains/{id}"))
            .status(303)
            .into_response()),
        Err(error) => refused_form(&error, None),
    }
}

/// The sources the configuration admits, which the form offers.
async fn sources(pix: &Pix, token: &AccessToken) -> laravel::Result<Sources> {
    pix.read::<Sources>(token, &["operator", "sources"], &[])
        .await
        .map_err(|error| refused(&error))
}
