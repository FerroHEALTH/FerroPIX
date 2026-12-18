// SPDX-FileCopyrightText: Cadasto B.V.
// SPDX-License-Identifier: BUSL-1.1

//! Merge and undo on the person page.
//!
//! A preview answers JSON the page's
//! sheet or dialog draws, so reading the effect writes nothing and redraws
//! no person; the merge and the undo post the reason and the versions the
//! preview read, and go on to the surviving person.

use axum::extract::Extension;
use ferrohealth_session::record::Held;
use ferropix_operator_api::merge::{NewMerge, Outcome, Preview, Revert};
use http::Method;
use laravel::prelude::*;
use uuid::Uuid;

use crate::http::handlers::{person_id, refused};
use crate::pix::Pix;
use crate::views::operator::token;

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
    /// The other person's id.
    pub other: String,
    /// Which person survives: `this` or `other`.
    pub keep: String,
    /// The survivor's version the preview read.
    pub survivor_version: String,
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

/// Reads `text` as an id FerroPIX minted, refusing anything else with
/// `422`.
fn minted(text: &str) -> laravel::Result<String> {
    // NOTE: text that is no UUID names nothing FerroPIX holds, so it is refused.
    Uuid::try_parse(text.trim())
        .map(|id| id.to_string())
        .map_err(|_not_an_id| laravel::abort(422))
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
    Extension(held): Extension<Held>,
    request: Request,
) -> laravel::Result<Response> {
    let token = token(&held).or_abort(401)?;
    let form: Pair = request.parse()?;
    let (survivor, merged) = parties(person_id(&request)?, &form.other, &form.keep)?;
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

/// `POST /persons/{person}/merge`: merges this person with the other and
/// goes on to the survivor.
///
/// # Errors
/// Fails with `404` for a path that is no person id, `422` for another person
/// that is no person id or this one, and with the status of a refused merge.
pub async fn merge(
    pix: Inject<Pix>,
    Extension(held): Extension<Held>,
    request: Request,
) -> laravel::Result<Response> {
    let token = token(&held).or_abort(401)?;
    let form: MergeForm = request.parse()?;
    let (survivor, merged) = parties(person_id(&request)?, &form.other, &form.keep)?;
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
    Ok(Redirect::to(format!("/persons/{}", outcome.survivor))
        .status(303)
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
    Extension(held): Extension<Held>,
    request: Request,
) -> laravel::Result<Response> {
    let token = token(&held).or_abort(401)?;
    person_id(&request)?;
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

/// `POST /persons/{person}/undo`: undoes the posted merge and goes back to
/// this person.
///
/// # Errors
/// Fails with `404` for a path that is no person id, `422` for a merge that
/// is no id, and with the status of a refused undo.
pub async fn undo(
    pix: Inject<Pix>,
    Extension(held): Extension<Held>,
    request: Request,
) -> laravel::Result<Response> {
    let token = token(&held).or_abort(401)?;
    let person = person_id(&request)?;
    let form: UndoForm = request.parse()?;
    let merge = minted(&form.merge)?;
    let body = Revert {
        survivor_version: form.survivor_version,
        reason: form.reason,
    };
    pix.send::<_, Outcome>(
        Method::POST,
        &token,
        &["operator", "merges", &merge, "revert"],
        &body,
    )
    .await
    .map_err(|error| refused(&error))?;
    Ok(Redirect::to(format!("/persons/{person}"))
        .status(303)
        .into_response())
}
