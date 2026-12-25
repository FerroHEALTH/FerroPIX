// SPDX-FileCopyrightText: Cadasto B.V.
// SPDX-License-Identifier: BUSL-1.1

//! The pseudonymisation domains and the resolution of a pseudonym.
//!
//! `GET /pseudonym-domains` lists the domains and `GET
//! /pseudonym-domains/{domain}` is one with its month and its latest
//! resolutions. `POST /pseudonym-domains` adds one, which the server takes
//! from an administrator alone. `POST /pseudonyms/resolve` posts a
//! pseudonym with the steward's reason and goes on to the person it
//! resolves to: the pseudonym travels in the body alone, and no page, prop,
//! notice or log line carries it.

use ferropix_operator_api::pseudonym::{
    NewPseudonymDomain, PseudonymDomain, PseudonymDomainChange, PseudonymDomainPage,
    PseudonymDomains, Resolution, Resolve,
};
use http::{Method, StatusCode};
use laravel::inertia::{self, props};
use laravel::prelude::*;

use crate::http::handlers::{refused, route_id, stated, system, written, yes};
use crate::http::middleware::handle_inertia_requests::NOTICE;
use crate::pix::Pix;
use crate::views::operator::Steward;

/// A new pseudonymisation domain as the sheet posts it.
#[laravel::input]
#[derive(Debug)]
pub struct DomainForm {
    /// The name.
    pub name: String,
    /// The namespace: an OID, written as digits and dots, or an absolute URI.
    pub namespace: String,
    /// The client ids that read and mint its pseudonyms, one to a line; empty
    /// for none.
    pub recipients: Option<String>,
    /// The client ids that read and never mint, one to a line; empty for none.
    pub readers: Option<String>,
    /// The client ids whose subscriptions carry the pseudonyms, one to a line;
    /// empty for none.
    pub subscribers: Option<String>,
    /// Why; empty for none.
    pub reason: Option<String>,
}

/// A change of a pseudonymisation domain as the sheet posts it.
#[laravel::input]
#[derive(Debug)]
pub struct ChangeForm {
    /// The new name.
    pub name: String,
    /// The client ids that read and mint its pseudonyms, one to a line; empty
    /// for none.
    pub recipients: Option<String>,
    /// The client ids that read and never mint, one to a line; empty for none.
    pub readers: Option<String>,
    /// The client ids whose subscriptions carry the pseudonyms, one to a line;
    /// empty for none.
    pub subscribers: Option<String>,
    /// Whether the domain is retired: `true` or `false`.
    pub retire: String,
    /// Why.
    pub reason: String,
}

/// A resolution as the dialog posts it; no `Debug` shows the pseudonym.
#[laravel::input]
pub struct ResolveForm {
    /// The domain's namespace.
    pub namespace: String,
    /// The pseudonym.
    pub pseudonym: String,
    /// Why.
    pub reason: String,
}

impl std::fmt::Debug for ResolveForm {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ResolveForm")
            .field("namespace", &self.namespace)
            .finish_non_exhaustive()
    }
}

/// The lines of a posted field, trimmed, the blank ones left out.
fn lines(text: Option<&str>) -> Vec<String> {
    text.unwrap_or_default()
        .lines()
        .map(str::trim)
        .filter(|line| !line.is_empty())
        .map(str::to_owned)
        .collect()
}

/// `GET /pseudonym-domains`: every pseudonymisation domain.
///
/// # Errors
/// Fails with the status of a refused read.
pub async fn index(pix: Inject<Pix>, Steward(token): Steward) -> laravel::Result<Response> {
    let domains = pix
        .read::<PseudonymDomains>(&token, &["operator", "pseudonym-domains"], &[])
        .await
        .map_err(|error| refused(&error))?;
    Ok(inertia::render("Pseudonyms/Index", props! { domains => domains.domains }).into_response())
}

/// `GET /pseudonym-domains/{domain}`: one domain.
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
        .read::<PseudonymDomainPage>(&token, &["operator", "pseudonym-domains", &id], &[])
        .await
        .map_err(|error| refused(&error))?;
    Ok(inertia::render("Pseudonyms/Show", props! { page => page }).into_response())
}

/// `POST /pseudonym-domains`: adds a domain and goes on to it.
///
/// # Errors
/// Fails with the status of a refused write.
pub async fn store(
    pix: Inject<Pix>,
    Steward(token): Steward,
    request: Request,
) -> laravel::Result<Response> {
    let form: DomainForm = request.parse()?;
    let body = NewPseudonymDomain {
        namespace: system(&form.namespace),
        name: form.name.trim().to_owned(),
        consumer_client_ids: lines(form.recipients.as_deref()),
        reader_client_ids: lines(form.readers.as_deref()),
        subscriber_client_ids: lines(form.subscribers.as_deref()),
        reason: stated(form.reason),
    };
    let answer = pix
        .send::<_, PseudonymDomain>(
            Method::POST,
            &token,
            &["operator", "pseudonym-domains"],
            &body,
        )
        .await
        .map(|domain| format!("/pseudonym-domains/{}", domain.id));
    written(answer, Some("namespace"))
}

/// `POST /pseudonym-domains/{domain}`: changes or retires one domain and
/// goes back to it.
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
    let body = PseudonymDomainChange {
        name: Some(form.name.trim().to_owned()),
        consumer_client_ids: Some(lines(form.recipients.as_deref())),
        reader_client_ids: Some(lines(form.readers.as_deref())),
        subscriber_client_ids: Some(lines(form.subscribers.as_deref())),
        retire: yes(&form.retire)?,
        reason: form.reason.trim().to_owned(),
    };
    let answer = pix
        .send::<_, PseudonymDomain>(
            Method::PATCH,
            &token,
            &["operator", "pseudonym-domains", &id],
            &body,
        )
        .await
        .map(|_changed| format!("/pseudonym-domains/{id}"));
    written(answer, None)
}

/// `POST /pseudonyms/resolve`: resolves a pseudonym and goes on to its
/// person; a pseudonym that resolves to no one goes back with a notice.
///
/// # Errors
/// Fails with the status of a refused resolution other than `404`.
pub async fn resolve(
    pix: Inject<Pix>,
    Steward(token): Steward,
    request: Request,
) -> laravel::Result<Response> {
    let form: ResolveForm = request.parse()?;
    let body = Resolve {
        namespace: form.namespace.trim().to_owned(),
        pseudonym: form.pseudonym.trim().to_owned(),
        reason: form.reason.trim().to_owned(),
    };
    let answer = pix
        .send::<_, Resolution>(
            Method::POST,
            &token,
            &["operator", "pseudonyms", "resolve"],
            &body,
        )
        .await;
    match answer {
        Ok(resolution) => Ok(Redirect::to(format!("/persons/{}", resolution.person))
            .status(303)
            .into_response()),
        Err(error) if error.status() == StatusCode::NOT_FOUND => Ok(Redirect::back()
            .status(303)
            .with(NOTICE, "pseudonym-not-found")
            .into_response()),
        Err(error) => Err(refused(&error)),
    }
}
