// SPDX-FileCopyrightText: Cadasto B.V.
// SPDX-License-Identifier: BUSL-1.1

//! The console's integration suite: the sign-in at a test OpenID Provider,
//! the privacy guarantees every response keeps, and each page over a
//! `wiremock` FerroPIX server.
//!
//! The modules carry `#[cfg(test)]`, which an integration test always has, so
//! the test-scoped relaxations of `clippy.toml` reach their helpers too.

#[cfg(test)]
mod book;
#[cfg(test)]
mod boundary;
mod console_pages;
#[cfg(test)]
mod log;
#[cfg(test)]
mod overview;
#[cfg(test)]
mod persons;
#[cfg(test)]
mod post_quantum;
#[cfg(test)]
mod privacy;
#[cfg(test)]
mod questions;
#[cfg(test)]
mod registry;
#[cfg(test)]
mod sign_in;
#[cfg(test)]
mod sources;
#[cfg(test)]
mod steward;
#[cfg(test)]
mod support;
mod words;
