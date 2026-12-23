// SPDX-FileCopyrightText: Cadasto B.V.
// SPDX-License-Identifier: BUSL-1.1

//! The audit trail.
//!
//! `GET /audit` is one page of the steward and system actions, the newest
//! first, filtered by actor, action and day. A filter by person is posted
//! to `POST /audit`, so the person id stays out of the address, and `POST
//! /audit/export` answers a filter as the server's CSV, which the server
//! records as an export. The person id is never drawn back into the page's
//! props: the form keeps what the steward typed.

use ferropix_operator_api::actions::{ActionFilter, Actions};
use http::{HeaderValue, StatusCode, header};
use jiff::civil::Date;
use jiff::tz::TimeZone;
use laravel::inertia::{self, props};
use laravel::prelude::*;
use serde::Serialize;

use crate::http::handlers::{Page, minted, refused};
use crate::pix::{AccessToken, Pix};
use crate::preferences::Preferences;
use crate::views::operator::Steward;

/// The trail's filters that identify no one, from the address.
#[laravel::query]
#[derive(Debug)]
pub struct TrailQuery {
    /// The steward or system that acted, as the server names it.
    pub actor: Option<String>,
    /// The action, as the server names it, such as `link` or `export`.
    pub kind: Option<String>,
    /// The first day, as `YYYY-MM-DD`.
    pub from: Option<String>,
    /// The last day, as `YYYY-MM-DD`.
    pub to: Option<String>,
    /// The time zone the page shows its times in.
    pub zone: Option<String>,
    /// The page, from 1.
    pub page: Option<u32>,
    /// The rows a page holds: 25, 50 or 100.
    pub size: Option<u32>,
}

/// The trail's filters as a form posts them, with the person's id.
#[laravel::input]
#[derive(Debug)]
pub struct TrailForm {
    /// The actor.
    pub actor: Option<String>,
    /// The action.
    pub kind: Option<String>,
    /// The person the action concerns, by the id FerroPIX minted.
    pub person: Option<String>,
    /// The first day.
    pub from: Option<String>,
    /// The last day.
    pub to: Option<String>,
    /// The time zone the page shows its times in.
    pub zone: Option<String>,
    /// The page, from 1.
    pub page: Option<u32>,
    /// The rows a page holds.
    pub size: Option<u32>,
}

impl From<TrailQuery> for TrailForm {
    fn from(query: TrailQuery) -> Self {
        Self {
            actor: query.actor,
            kind: query.kind,
            person: None,
            from: query.from,
            to: query.to,
            zone: query.zone,
            page: query.page,
            size: query.size,
        }
    }
}

/// The filters the page draws back into its controls; the person is never
/// among them.
#[derive(Debug, Serialize)]
struct Filters {
    actor: Option<String>,
    kind: Option<String>,
    from: Option<String>,
    to: Option<String>,
    /// The time zone the days were read in.
    zone: String,
    page: u32,
    size: u32,
}

/// What a filter asks the server for, and what the page draws back.
struct Read {
    filter: ActionFilter,
    shown: Filters,
}

/// A text filter as typed, `None` when blank.
fn given(text: Option<String>) -> Option<String> {
    text.map(|text| text.trim().to_owned())
        .filter(|text| !text.is_empty())
}

/// The time zone the days of a filter are read in, with its name.
///
/// It is the steward's own choice, else the zone the page named, in which
/// the browser shows the times, else UTC. A zone the IANA database does not
/// hold fails with `422`.
fn zone(request: &Request, named: Option<String>) -> laravel::Result<(String, TimeZone)> {
    let name = Preferences::of(request)
        .time_zone
        .map(String::from)
        .or_else(|| given(named))
        .unwrap_or_else(|| String::from("UTC"));
    let zone = TimeZone::get(&name).map_err(|_unknown: jiff::Error| laravel::abort(422))?;
    Ok((name, zone))
}

/// The instant the day `days` after `day` starts in `zone`; `422` for text
/// that is no calendar day.
fn day_start(day: &str, days: i64, zone: &TimeZone) -> laravel::Result<String> {
    let date: Date = day
        .parse()
        .map_err(|_not_a_day: jiff::Error| laravel::abort(422))?;
    let start = date
        .checked_add(jiff::Span::new().days(days))
        .map_err(|_out_of_range: jiff::Error| laravel::abort(422))?;
    start
        .to_zoned_datetime(zone.clone())
        .map(|midnight| midnight.timestamp().to_string())
        .map_err(|_out_of_range: jiff::Error| laravel::abort(422))
}

/// Reads `form`, which `request` posted or named in its address, into the
/// server's filter.
///
/// It answers `422` for a person that is no id, a zone that is none,
/// a day that is no date or a page size the pager does not offer.
fn read(request: &Request, form: TrailForm) -> laravel::Result<Read> {
    let (name, zone) = zone(request, form.zone)?;
    let page = Page::of(form.page, form.size)?;
    let person = given(form.person).map(|text| minted(&text)).transpose()?;
    let from = given(form.from);
    let to = given(form.to);
    let filter = ActionFilter {
        actor: given(form.actor),
        kind: given(form.kind),
        person,
        from: from
            .as_deref()
            .map(|day| day_start(day, 0, &zone))
            .transpose()?,
        to: to
            .as_deref()
            .map(|day| day_start(day, 1, &zone))
            .transpose()?,
        before: None,
        offset: Some(page.offset()),
        limit: Some(page.size),
    };
    let shown = Filters {
        actor: filter.actor.clone(),
        kind: filter.kind.clone(),
        from,
        to,
        zone: name,
        page: page.number,
        size: page.size,
    };
    Ok(Read { filter, shown })
}

/// The address query of `filter`, each field it sets.
fn pairs(filter: &ActionFilter) -> Vec<(&'static str, String)> {
    [
        ("actor", filter.actor.clone()),
        ("kind", filter.kind.clone()),
        ("person", filter.person.clone()),
        ("from", filter.from.clone()),
        ("to", filter.to.clone()),
        ("offset", filter.offset.map(|offset| offset.to_string())),
        ("limit", filter.limit.map(|limit| limit.to_string())),
    ]
    .into_iter()
    .filter_map(|(name, value)| value.map(|value| (name, value)))
    .collect()
}

/// Reads the page `form` asks for and draws it.
async fn page(
    pix: &Pix,
    token: &AccessToken,
    request: &Request,
    form: TrailForm,
) -> laravel::Result<Response> {
    let filtered = form
        .person
        .as_deref()
        .is_some_and(|person| !person.trim().is_empty());
    let Read { filter, shown } = read(request, form)?;
    let actions = pix
        .read::<Actions>(token, &["operator", "actions"], &pairs(&filter))
        .await
        .map_err(|error| refused(&error))?;
    Ok(inertia::render(
        "Audit",
        props! { actions => actions, filters => shown, filtered => filtered },
    )
    .into_response())
}

/// `GET /audit`: one page of the trail.
///
/// # Errors
/// Fails with `422` for a filter the trail cannot read, and with the
/// status of a refused read.
pub async fn index(
    pix: Inject<Pix>,
    Steward(token): Steward,
    request: Request,
) -> laravel::Result<Response> {
    let query: TrailQuery = request.query().await?;
    page(&pix, &token, &request, query.into()).await
}

/// `POST /audit`: one page of the actions that concern a posted person.
///
/// # Errors
/// Fails with `422` for a filter the trail cannot read, and with the
/// status of a refused read.
pub async fn filter(
    pix: Inject<Pix>,
    Steward(token): Steward,
    request: Request,
) -> laravel::Result<Response> {
    page(&pix, &token, &request, request.parse()?).await
}

/// `POST /audit/export`: every action the filter admits, as one CSV file.
///
/// The server answers a long trail in parts and records each part before it
/// answers it, so a part that fails fails the export and no file is short.
///
/// # Errors
/// Fails with `422` for a filter the trail cannot read, and with the
/// status of a refused export.
pub async fn export(
    pix: Inject<Pix>,
    Steward(token): Steward,
    request: Request,
) -> laravel::Result<Response> {
    let Read { mut filter, .. } = read(&request, request.parse()?)?;
    filter.offset = None;
    filter.limit = None;
    let mut csv = String::new();
    loop {
        let part = pix
            .export(&token, &filter)
            .await
            .map_err(|error| refused(&error))?;
        if csv.is_empty() {
            csv = part.csv;
        } else if let Some((_header, rows)) = part.csv.split_once('\n') {
            csv.push_str(rows);
        }
        if part.next.is_none() {
            break;
        }
        if part.next == filter.before {
            tracing::error!("an export part names itself as the part after it");
            return Err(laravel::abort(503));
        }
        filter.before = part.next;
    }
    let mut response = (StatusCode::OK, csv).into_response();
    let headers = response.headers_mut();
    headers.insert(
        header::CONTENT_TYPE,
        HeaderValue::from_static("text/csv; charset=utf-8"),
    );
    headers.insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    headers.insert(
        header::CONTENT_DISPOSITION,
        HeaderValue::from_static("attachment; filename=\"ferropix-actions.csv\""),
    );
    Ok(response)
}
