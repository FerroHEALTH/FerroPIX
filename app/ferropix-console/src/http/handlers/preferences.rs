// SPDX-FileCopyrightText: Cadasto B.V.
// SPDX-License-Identifier: BUSL-1.1

//! A steward's preferences page.
//!
//! `GET /preferences` draws the choices (`crate::preferences`) and `PUT
//! /preferences` keeps them: the display choices in their cookie and the
//! language in the session, as the user menu's switch keeps it.

use laravel::inertia::{self, props};
use laravel::prelude::*;

use crate::preferences::{DateFormat, Density, Preferences, RevealSeconds, TimeZoneName};
use crate::views::locale::{KEY, Locale};

/// Everything the Preferences page saves.
#[laravel::input]
#[derive(Debug)]
#[serde(rename_all = "camelCase")]
#[validate(anyone)]
pub struct PreferencesInput {
    /// One of the languages the console ships.
    #[validate(required.message("language"))]
    language: Locale,
    /// How dense lists are drawn.
    #[validate(required.message("density"))]
    density: Density,
    /// How dates are written.
    #[validate(required.message("dateFormat"))]
    date_format: DateFormat,
    /// A time zone of the IANA database, else the browser's.
    time_zone: Option<TimeZoneName>,
    /// Whether single keys act as shortcuts.
    #[validate(required.message("singleKeyShortcuts"))]
    single_key_shortcuts: bool,
    /// The seconds a revealed identifier stays shown.
    #[validate(required.message("revealSeconds"))]
    reveal_seconds: u8,
}

/// `GET /preferences`: the steward's choices, which every page shares.
pub async fn show() -> Response {
    inertia::render("Preferences", props! {}).into_response()
}

/// `PUT /preferences`: keeps the steward's choices and goes back.
///
/// # Errors
/// Fails validation for a choice the console does not offer, and with a
/// `500` when the session cannot be written or the choices do not encode.
pub async fn update(request: Request) -> laravel::Result<Response> {
    let input: PreferencesInput = request.validate().await?;
    let chosen = Preferences {
        density: input.density,
        date_format: input.date_format,
        time_zone: input.time_zone,
        single_key_shortcuts: input.single_key_shortcuts,
        reveal_seconds: RevealSeconds::try_from(input.reveal_seconds)
            .map_err(|_not_offered| laravel::abort(422))?,
    };
    request.session()?.put(KEY, input.language);
    Ok(Redirect::back()
        .status(303)
        .with_cookie(chosen.cookie()?)
        .into_response())
}
