// SPDX-FileCopyrightText: Cadasto B.V.
// SPDX-License-Identifier: BUSL-1.1

//! The merges: the list, one merge, and merge and undo on a person.
//!
//! `GET /merges` lists every merge, newest
//! first, `POST /merges` lists those a typed text finds, and
//! `GET /merges/{merge}` shows one. A preview answers JSON the page's sheet
//! or dialog draws, so reading the effect writes nothing; the merge and the
//! undo post the reason and the persons and versions the preview read, and
//! answer JSON too, so a refusal shows in place.

use ferropix_operator_api::merge::{
    MergeFilter, MergeKind, MergeRecord, MergeState, Merges, NewMerge, Outcome, Preview, Revert,
};
use http::{Method, StatusCode};
use laravel::inertia::{self, props};
use laravel::prelude::*;
use serde::Serialize;

use crate::http::handlers::{Page, filter_word, minted, refused, route_id};
use crate::pix::Pix;
use crate::views::operator::Steward;

/// The person a merge keeps, as the merge sheet posts it.
#[laravel::input]
#[derive(Debug)]
pub struct Pair {
    /// The other person's id.
    pub other: String,
    /// Which person survives: `this` or `other`.
    pub keep: String,
}

/// The merge the undo dialog names.
#[laravel::input]
#[derive(Debug)]
pub struct Latest {
    /// The merge's id.
    pub merge: String,
}

/// A merge as the sheet confirms it.
#[laravel::input]
#[derive(Debug)]
pub struct MergeForm {
    /// The person the preview showed as the survivor.
    pub survivor: String,
    /// The survivor's version the preview read.
    pub survivor_version: String,
    /// The person the preview showed as merged into it.
    pub merged: String,
    /// The merged person's version the preview read.
    pub merged_version: String,
    /// Why.
    pub reason: String,
}

/// An undo as the dialog confirms it.
#[laravel::input]
#[derive(Debug)]
pub struct UndoForm {
    /// The merge's id.
    pub merge: String,
    /// The survivor's version the preview read.
    pub survivor_version: String,
    /// Why.
    pub reason: String,
}

/// The survivor and the merged person of a merge of `this` with `other`,
/// as `keep` names the one that survives.
fn parties(this: String, other: &str, keep: &str) -> laravel::Result<(String, String)> {
    let other = minted(other)?;
    if other == this {
        return Err(laravel::abort(422));
    }
    match keep {
        "this" => Ok((this, other)),
        "other" => Ok((other, this)),
        _ => Err(laravel::abort(422)),
    }
}

/// `POST /persons/{person}/merge/preview`: what merging this person with
/// the posted other person would do, as JSON.
///
/// # Errors
/// Fails with `404` for a path that is no person id, `422` for another person
/// that is no person id or this one, and with the status of a refused preview.
pub async fn preview(
    pix: Inject<Pix>,
    Steward(token): Steward,
    request: Request,
) -> laravel::Result<Response> {
    let form: Pair = request.parse()?;
    let (survivor, merged) = parties(route_id(&request, "person")?, &form.other, &form.keep)?;
    let preview = pix
        .read::<Preview>(
            &token,
            &["operator", "merges", "preview"],
            &[("survivor", survivor), ("merged", merged)],
        )
        .await
        .map_err(|error| refused(&error))?;
    Ok(Json(preview)
        .with_header("cache-control", "no-store")
        .into_response())
}

/// `POST /persons/{person}/merge`: merges the two persons the preview showed,
/// and answers the outcome as JSON.
///
/// # Errors
/// Fails with `404` for a path that is no person id, `422` for two persons
/// that are not this one and another, and with the status of a refused merge.
pub async fn merge(
    pix: Inject<Pix>,
    Steward(token): Steward,
    request: Request,
) -> laravel::Result<Response> {
    let person = route_id(&request, "person")?;
    let form: MergeForm = request.parse()?;
    let (survivor, merged) = (minted(&form.survivor)?, minted(&form.merged)?);
    if survivor == merged || ![&survivor, &merged].contains(&&person) {
        return Err(laravel::abort(422));
    }
    let body = NewMerge {
        survivor,
        survivor_version: form.survivor_version,
        merged,
        merged_version: form.merged_version,
        reason: form.reason,
    };
    let outcome = pix
        .send::<_, Outcome>(Method::POST, &token, &["operator", "merges"], &body)
        .await
        .map_err(|error| refused(&error))?;
    Ok(Json(outcome)
        .with_header("cache-control", "no-store")
        .into_response())
}

/// `POST /persons/{person}/undo/preview`: what undoing the posted merge
/// would restore, as JSON.
///
/// # Errors
/// Fails with `404` for a path that is no person id, `422` for a merge that
/// is no id, and with the status of a refused preview.
pub async fn undo_preview(
    pix: Inject<Pix>,
    Steward(token): Steward,
    request: Request,
) -> laravel::Result<Response> {
    route_id(&request, "person")?;
    let form: Latest = request.parse()?;
    let preview = pix
        .read::<Preview>(
            &token,
            &["operator", "merges", "preview"],
            &[("revert", minted(&form.merge)?)],
        )
        .await
        .map_err(|error| refused(&error))?;
    Ok(Json(preview)
        .with_header("cache-control", "no-store")
        .into_response())
}

/// `POST /persons/{person}/undo`: undoes the posted merge and answers the
/// outcome as JSON.
///
/// # Errors
/// Fails with `404` for a path that is no person id, `422` for a merge that
/// is no id, and with the status of a refused undo.
pub async fn undo(
    pix: Inject<Pix>,
    Steward(token): Steward,
    request: Request,
) -> laravel::Result<Response> {
    route_id(&request, "person")?;
    let form: UndoForm = request.parse()?;
    let merge = minted(&form.merge)?;
    let body = Revert {
        survivor_version: form.survivor_version,
        reason: form.reason,
    };
    let answer = pix
        .send::<_, Outcome>(
            Method::POST,
            &token,
            &["operator", "merges", &merge, "revert"],
            &body,
        )
        .await;
    match answer {
        Ok(outcome) => Ok(Json(outcome)
            .with_header("cache-control", "no-store")
            .into_response()),
        Err(error) if error.code() == Some(LATER_MERGE) => {
            let refusal = Json(RefusedUndo {
                refusal: LATER_MERGE,
            });
            Ok((
                StatusCode::CONFLICT,
                refusal.with_header("cache-control", "no-store"),
            )
                .into_response())
        }
        Err(error) => Err(refused(&error)),
    }
}

/// The server's word for an undo that a later merge stands in the way of.
const LATER_MERGE: &str = "later-merge";

/// What the dialog reads of a refused undo.
#[derive(Debug, Serialize)]
struct RefusedUndo {
    /// The server's word for the refusal.
    refusal: &'static str,
}

/// The filters of the merges list that identify no one, from the address.
#[laravel::query]
#[derive(Debug)]
pub struct MergesQuery {
    /// The kind: `steward`, `source`, `deterministic` or `probabilistic`.
    pub kind: Option<String>,
    /// Who made the merge.
    pub actor: Option<String>,
    /// The state: `active` or `undone`.
    pub state: Option<String>,
    /// The page, from 1.
    pub page: Option<u32>,
    /// The merges a page holds: 25, 50 or 100.
    pub size: Option<u32>,
}

/// The list's filters as a form posts them, with the typed text.
#[laravel::input]
#[derive(Debug)]
pub struct MergesForm {
    /// A merge id, a name or the start of a person id.
    pub text: String,
    /// The kind.
    pub kind: Option<String>,
    /// Who made the merge.
    pub actor: Option<String>,
    /// The state.
    pub state: Option<String>,
    /// The page, from 1.
    pub page: Option<u32>,
    /// The merges a page holds.
    pub size: Option<u32>,
}

/// The filters the page draws back into its controls; the text is never
/// among them.
#[derive(Debug, Serialize)]
struct Filters {
    kind: Option<MergeKind>,
    actor: Option<String>,
    state: Option<MergeState>,
    page: u32,
    size: u32,
}

/// `GET /merges`: one page of every merge, the newest first.
///
/// # Errors
/// Fails with `422` for an unknown kind, state or page size, and with the status of a
/// refused read.
pub async fn index(
    pix: Inject<Pix>,
    Steward(token): Steward,
    request: Request,
) -> laravel::Result<Response> {
    let query: MergesQuery = request.query().await?;
    let page = Page::of(query.page, query.size)?;
    let filters = Filters {
        kind: filter_word(query.kind.as_deref())?,
        actor: query.actor.clone().filter(|actor| !actor.is_empty()),
        state: filter_word(query.state.as_deref())?,
        page: page.number,
        size: page.size,
    };
    let mut asked: Vec<(&str, String)> = vec![
        ("offset", page.offset().to_string()),
        ("limit", page.size.to_string()),
    ];
    for (key, value) in [
        ("kind", query.kind),
        ("actor", query.actor),
        ("state", query.state),
    ] {
        if let Some(value) = value.filter(|value| !value.is_empty()) {
            asked.push((key, value));
        }
    }
    let merges = pix
        .read::<Merges>(&token, &["operator", "merges"], &asked)
        .await
        .map_err(|error| refused(&error))?;
    Ok(inertia::render(
        "Merges/Index",
        props! { merges => merges, filters => filters, filtered => false },
    )
    .into_response())
}

/// `POST /merges`: the merges a typed merge id, name or person id prefix
/// finds.
///
/// # Errors
/// Fails with `422` for an unknown kind, state or page size, and with the status of a
/// refused read; a blank text goes back to the list.
pub async fn filter(
    pix: Inject<Pix>,
    Steward(token): Steward,
    request: Request,
) -> laravel::Result<Response> {
    let form: MergesForm = request.parse()?;
    let text = form.text.trim().to_owned();
    if text.is_empty() {
        return Ok(Redirect::to("/merges").status(303).into_response());
    }
    let page = Page::of(form.page, form.size)?;
    let filters = Filters {
        kind: filter_word(form.kind.as_deref())?,
        actor: form.actor.filter(|actor| !actor.is_empty()),
        state: filter_word(form.state.as_deref())?,
        page: page.number,
        size: page.size,
    };
    let body = MergeFilter {
        text,
        kind: filters.kind,
        actor: filters.actor.clone(),
        state: filters.state,
        offset: page.offset(),
        limit: Some(page.size),
    };
    let merges = pix
        .send::<_, Merges>(
            Method::POST,
            &token,
            &["operator", "merges", "filter"],
            &body,
        )
        .await
        .map_err(|error| refused(&error))?;
    Ok(inertia::render(
        "Merges/Index",
        props! { merges => merges, filters => filters, filtered => true },
    )
    .into_response())
}

/// `GET /merges/{merge}`: one merge, what it moved and whom it told.
///
/// # Errors
/// Fails with `404` for a path that is no merge id, and with the status of
/// a refused read.
pub async fn show(
    pix: Inject<Pix>,
    Steward(token): Steward,
    request: Request,
) -> laravel::Result<Response> {
    let id = route_id(&request, "merge")?;
    let merge = pix
        .read::<MergeRecord>(&token, &["operator", "merges", &id], &[])
        .await
        .map_err(|error| refused(&error))?;
    Ok(inertia::render("Merges/Show", props! { merge => merge }).into_response())
}
