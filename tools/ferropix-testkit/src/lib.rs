// SPDX-FileCopyrightText: Cadasto B.V.
// SPDX-License-Identifier: BUSL-1.1

//! Test support for the FerroPIX suites, consumed as a path-only
//! dev-dependency so it never ships.
//!
//! [`containers`] starts PostgreSQL (19, or 18 when chosen) and the stub OpenID Provider behind
//! the `FERROPIX_E2E` gate, each image pinned by digest; [`synthetic`] holds
//! the synthetic BSN range with its eleven-proof, the synthetic identifier
//! domains and the synthetic names; [`oidc`] is the test OpenID Provider the
//! console's suites sign in at, a real browser included; [`fixtures`] loads the `Patient`,
//! `Parameters` and `Bundle` documents of each transaction and decodes them
//! into the FHIR R4 model; [`guard`] refuses a fixture that carries a BSN
//! outside the synthetic range or a name outside the synthetic set; and
//! [`pins`] reads the container image rows of `docs/VERSIONS.md`; [`otlp`]
//! is the in-process OTLP collector the span export is tested against;
//! [`mllp`] is the MLLP sender the HL7 v2 face is driven with, and
//! [`consumer`] the stub HL7 v2 consumer the ITI-10 notifications go to;
//! [`book`] reads the book's fenced blocks, so a suite holds each
//! configuration sample to its loader; [`spool`] reads the records an audit
//! spool holds on disk; [`problem`] answers a stub's refusals as the server
//! writes them; [`served`] holds the routes the console may ask for;
//! [`tls`] is the TLS peer that shows the key exchange group a client
//! agrees on.
//!
//! No specification governs the test topology: our own design, after
//! FerroFED's and FerroBRIDGE's testkits.
#![doc(test(attr(deny(warnings))))]

pub mod book;
pub mod consumer;
pub mod containers;
pub mod duplicates;
pub mod fixtures;
pub mod guard;
pub mod mllp;
pub mod oidc;
pub mod otlp;
pub mod pins;
pub mod problem;
pub mod retired;
pub mod served;
pub mod spool;
pub mod synthetic;
pub mod terminology;
pub mod tls;
