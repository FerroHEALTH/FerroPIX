// SPDX-FileCopyrightText: Cadasto B.V.
// SPDX-License-Identifier: BUSL-1.1

//! The review queue.
//!
//! `GET /queue` lists the open pairs,
//! likeliest and oldest first, by filters that identify no one (grade,
//! domain, days waited, page), and `?pair=` opens one pair beside the list.
//! A pair id is minted by FerroPIX, so it identifies no one either.

use ferropix_operator_api::candidate::{Candidate, Candidates, PAGE};
use ferropix_operator_api::patient::Grade;
use laravel::inertia::{self, props};
use laravel::prelude::*;
use serde::Serialize;
use uuid::Uuid;

use crate::http::handlers::{Page, domains, filter_word, refused};
use crate::pix::Pix;
use crate::views::operator::Steward;

/// The queue's filters, from the address.
#[laravel::query]
#[derive(Debug)]
pub struct QueueQuery {
    /// The grade: `certain`, `probable`, `possible` or `certainly-not`.
    pub grade: Option<String>,
    /// The system of a domain one of the records is in.
    pub domain: Option<String>,
    /// Only pairs waiting at least this many days.
    pub days: Option<u32>,
    /// The deferred pairs whose day has not come, in place of the queue.
    #[default = false]
    pub deferred: bool,
    /// The page, from 1.
    pub page: Option<u32>,
    /// The pairs a page holds: 25, 50 or 100.
    pub size: Option<u32>,
    /// The pair open beside the list.
    pub pair: Option<String>,
}

/// The filters the page draws back into its controls.
#[derive(Debug, Serialize)]
struct Filters {
    grade: Option<Grade>,
    domain: Option<String>,
    days: Option<u32>,
    deferred: bool,
    page: u32,
    size: u32,
}

/// `GET /queue`: one page of the open pairs, and the pair `?pair=` opens.
///
/// # Errors
/// Fails with `422` for an unknown grade or a page size the pager does not
/// offer, and with the status of a refused
/// read; a `?pair=` that is no id opens nothing.
pub async fn index(
    pix: Inject<Pix>,
    Steward(token): Steward,
    request: Request,
) -> laravel::Result<Response> {
    let query: QueueQuery = request.query().await?;
    let grade = filter_word::<Grade>(query.grade.as_deref())?;
    let page = Page::of(query.page, query.size.or(Some(PAGE)))?;
    let domain = query.domain.filter(|domain| !domain.is_empty());
    let mut asked: Vec<(&str, String)> = vec![
        ("offset", page.offset().to_string()),
        ("limit", page.size.to_string()),
    ];
    if let Some(grade) = query.grade.as_deref().filter(|grade| !grade.is_empty()) {
        asked.push(("grade", grade.to_owned()));
    }
    if let Some(domain) = &domain {
        asked.push(("domain", domain.clone()));
    }
    if let Some(days) = query.days {
        asked.push(("older_than_days", days.to_string()));
    }
    if query.deferred {
        asked.push(("deferred", String::from("true")));
    }
    let candidates = pix
        .read::<Candidates>(&token, &["operator", "candidates"], &asked)
        .await
        .map_err(|error| refused(&error))?;
    // NOTE: a `?pair=` that is no UUID names no pair, so the list opens alone.
    let opened = query
        .pair
        .as_deref()
        .and_then(|id| Uuid::try_parse(id).ok());
    let pair = match opened {
        Some(id) => Some(
            pix.read::<Candidate>(&token, &["operator", "candidates", &id.to_string()], &[])
                .await
                .map_err(|error| refused(&error))?,
        ),
        None => None,
    };
    let domains = domains(&pix, &token).await?;
    let filters = Filters {
        grade,
        domain,
        days: query.days,
        deferred: query.deferred,
        page: page.number,
        size: page.size,
    };
    Ok(inertia::render(
        "Queue",
        props! { candidates => candidates, filters => filters, domains => domains, pair => pair },
    )
    .into_response())
}
