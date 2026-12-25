// SPDX-FileCopyrightText: Cadasto B.V.
// SPDX-License-Identifier: BUSL-1.1

//! `POST /commands/persons`: the persons the command menu offers for what
//! the steward typed, as JSON with no store, never as a page prop. The
//! server records the read as it records the person list's.

use ferropix_operator_api::persons::{PersonFilter, PersonRow, Persons};
use http::Method;
use laravel::prelude::*;

use crate::http::handlers::refused;
use crate::pix::Pix;
use crate::views::operator::Steward;

/// The persons the menu shows at most.
const SHOWN: u32 = 5;

/// What the menu posts: the typed text.
#[laravel::input]
#[derive(Debug)]
pub struct Typed {
    /// A name or the start of a person id.
    pub text: String,
}

/// `POST /commands/persons`: at most five persons the text finds.
///
/// # Errors
/// Fails with `422` for blank text, and with the status of a refused
/// read.
pub async fn persons(
    pix: Inject<Pix>,
    Steward(token): Steward,
    request: Request,
) -> laravel::Result<Response> {
    let typed: Typed = request.parse()?;
    let text = typed.text.trim().to_owned();
    if text.is_empty() {
        return Err(laravel::abort(422));
    }
    let body = PersonFilter {
        text,
        domain: None,
        state: None,
        two_numbers: false,
        shared_number: None,
        offset: 0,
        limit: Some(SHOWN),
    };
    let rows: Vec<PersonRow> = pix
        .send::<_, Persons>(
            Method::POST,
            &token,
            &["operator", "persons", "filter"],
            &body,
        )
        .await
        .map_err(|error| refused(&error))?
        .rows;
    Ok(Json(rows)
        .with_header("cache-control", "no-store")
        .into_response())
}
