// SPDX-FileCopyrightText: Cadasto B.V.
// SPDX-License-Identifier: BUSL-1.1

//! The FerroPIX Console: the data steward's operator console, a Laravel for
//! Rust app whose pages are Inertia React pages over the FerroPIX server's
//! operator API.
//!
//! The console keeps no clinical record and no database. It holds the
//! steward's session and tokens in its own process (`ferrohealth-session`),
//! calls the server with the steward's own token ([`pix`]), and hands each
//! page only what a typed view model lets through ([`views`]).

pub mod config;
pub mod console;
pub mod healthcheck;
pub mod http;
pub mod log;
pub mod pix;
pub mod preferences;
pub mod routes;
pub mod sign_in;
pub mod testing;
pub mod views;
