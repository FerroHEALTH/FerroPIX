// SPDX-FileCopyrightText: Cadasto B.V.
// SPDX-License-Identifier: BUSL-1.1

//! The console's handlers, one module per resource.

pub mod auth;
pub mod errors;
pub mod language;
pub mod overview;

use crate::pix::PixError;

/// The error a handler answers for a refused or failed call to the server:
/// the server's own 4xx, or `503`, rendered as the `Error` page. The
/// refusal's body never reaches the browser or a log line.
pub fn refused(error: &PixError) -> laravel::Error {
    tracing::warn!(status = %error.status(), kind = error_kind(error), "a call to the FerroPIX server failed");
    laravel::abort(error.status())
}

fn error_kind(error: &PixError) -> &'static str {
    match error {
        PixError::Refused { .. } => "refused",
        PixError::Unreachable { timeout: true, .. } => "timeout",
        PixError::Unreachable { .. } => "unreachable",
        PixError::Decode(_) => "decode",
    }
}
