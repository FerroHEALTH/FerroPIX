// SPDX-FileCopyrightText: Cadasto B.V.
// SPDX-License-Identifier: BUSL-1.1

//! The console's own pages: how the server runs and what helps.
//!
//! `GET /matching` draws the matching configuration in effect, `GET
//! /settings` the server's running settings, both read-only because the
//! server reads its file at start, and `GET /help` the book, the shortcuts
//! and About: the server's build and dependencies and its capability
//! statement. None of them reads a patient.

use ferropix_operator_api::configuration::Configuration;
use ferropix_operator_api::health::Dependencies;
use ferropix_operator_api::matching::Matching;
use laravel::inertia::{self, props};
use laravel::prelude::*;
use serde::Serialize;

use crate::http::handlers::refused;
use crate::pix::Pix;
use crate::views::operator::Steward;

/// `GET /matching`: the thresholds, the weights and the blocking keys.
///
/// # Errors
/// Fails with the status of a refused read.
pub async fn matching(pix: Inject<Pix>, Steward(token): Steward) -> laravel::Result<Response> {
    let matching = pix
        .read::<Matching>(&token, &["operator", "matching"], &[])
        .await
        .map_err(|error| refused(&error))?;
    Ok(inertia::render("Matching", props! { matching => matching }).into_response())
}

/// `GET /settings`: the server's running settings by table.
///
/// # Errors
/// Fails with the status of a refused read.
pub async fn settings(pix: Inject<Pix>, Steward(token): Steward) -> laravel::Result<Response> {
    let configuration = pix
        .read::<Configuration>(&token, &["operator", "configuration"], &[])
        .await
        .map_err(|error| refused(&error))?;
    Ok(inertia::render("Settings", props! { configuration => configuration }).into_response())
}

/// The capability statement as Help shows it: the document, or that the
/// server refused it.
#[derive(Debug, Serialize)]
#[serde(tag = "state", rename_all = "lowercase")]
#[expect(
    clippy::disallowed_types,
    reason = "the wire seam: Help shows the statement as the server wrote it, read by no code"
)]
enum Capability {
    /// The statement `GET /fhir/metadata` answered.
    Read {
        /// The statement as the server wrote it.
        statement: serde_json::Value,
    },
    /// The server did not answer with one.
    Failed {
        /// The status the console would answer with.
        status: u16,
    },
}

/// `GET /help`: the book, the shortcuts and About.
///
/// # Errors
/// Fails with the status of a refused read of the server's dependencies;
/// a refused capability statement shows as a failure on the page.
#[expect(
    clippy::disallowed_types,
    reason = "the wire seam: the statement is passed to the page as the server wrote it"
)]
pub async fn help(pix: Inject<Pix>, Steward(token): Steward) -> laravel::Result<Response> {
    let (dependencies, statement) = tokio::join!(
        pix.read::<Dependencies>(&token, &["operator", "dependencies"], &[]),
        pix.read::<serde_json::Value>(&token, &["fhir", "metadata"], &[]),
    );
    let dependencies = dependencies.map_err(|error| refused(&error))?;
    let capability = match statement {
        Ok(statement) => Capability::Read { statement },
        Err(error) => Capability::Failed {
            status: error.status().as_u16(),
        },
    };
    Ok(inertia::render(
        "Help",
        props! {
            dependencies => dependencies,
            capability => capability,
            console => env!("CARGO_PKG_VERSION"),
        },
    )
    .into_response())
}
