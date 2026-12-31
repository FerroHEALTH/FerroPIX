// SPDX-FileCopyrightText: Cadasto B.V.
// SPDX-License-Identifier: BUSL-1.1

//! The integration tests of the FerroPIX server, one module per topic.
//!
//! The modules carry `#[cfg(test)]`, which an integration test always has, so
//! the test-scoped relaxations of `clippy.toml` reach their helpers too.

#[cfg(test)]
mod another_patient;
#[cfg(test)]
mod audit;
#[cfg(test)]
mod auth;
#[cfg(test)]
mod blocking_recall;
#[cfg(test)]
mod book;
#[cfg(test)]
mod canonicals;
#[cfg(test)]
mod capability;
#[cfg(test)]
mod cli;
#[cfg(test)]
mod config;
#[cfg(test)]
mod conformance;
#[cfg(test)]
mod console_routes;
#[cfg(test)]
mod described;
#[cfg(test)]
mod e2e;
#[cfg(test)]
mod ferrosmart;
#[cfg(test)]
mod health;
#[cfg(test)]
mod late_issuer;
#[cfg(test)]
mod matching;
#[cfg(test)]
mod operator;
#[cfg(test)]
mod outbound_ml_dsa;
#[cfg(test)]
mod post_quantum;
#[cfg(test)]
mod postgres_tls;
#[cfg(test)]
mod reference_pages;
#[cfg(test)]
mod resource_server;
#[cfg(test)]
mod secrets;
#[cfg(test)]
mod serve;
#[cfg(test)]
mod support;
#[cfg(test)]
mod traces;
#[cfg(test)]
mod usage_report;
