// SPDX-FileCopyrightText: Cadasto B.V.
// SPDX-License-Identifier: MIT OR Apache-2.0

//! The IHE IT Infrastructure (ITI) identity profiles a patient index, a
//! gateway or any other client binds, one feature per profile:
//!
//! - `pixm`: Patient Identifier Cross-reference for Mobile, ITI-83.
//! - `pdqm`: Patient Demographics Query for Mobile, ITI-78 and ITI-119.
//! - `mcsd`: Mobile Care Services Discovery, ITI-90 and ITI-91.
//! - `pmir`: Patient Master Identity Registry, ITI-93 and ITI-94.
//! - `xcpd`: Cross-Community Patient Discovery, ITI-55, the one profile on
//!   SOAP 1.2 with HL7 v3 and SAML XUA.
//! - `soap`: the SOAP 1.2 envelope reader of ITI TF-2 Appendix V and the HTTP
//!   post it travels on, which XCPD sends and reads through and any other
//!   Appendix V transaction can, with no profile.
//! - `rest`: the FHIR R4 search value escaping and the JSON media types every
//!   FHIR client shares, with no FHIR model.
//! - `outbound`: the send every HTTP client goes through, over
//!   `ferrohealth-smart`'s outbound client, with no FHIR model.
//! - `balp`: the BALP `AuditEvent` of ITI-83, ITI-104, ITI-78, ITI-119,
//!   ITI-90, ITI-91, ITI-93 and ITI-94 with `pixm`, `pixm-source`, `pdqm`,
//!   `mcsd` or `pmir`.
//! - `atna`: the DICOM audit message of ITI-55 with `xcpd`, with no FHIR
//!   model.
//! - `pixm-source`: the Patient Identity Source side of ITI-104, the HTTP
//!   client of the Patient Identity Feed FHIR.
//! - `pixm-server`: the Patient Identifier Cross-reference Manager side of
//!   ITI-83 and ITI-104, typed and with no store and no HTTP server.
//! - `pdqm-server`: the Patient Demographics Supplier side of ITI-78 and
//!   ITI-119, typed and with no store and no HTTP server.
//! - `pmir-server`: the Patient Identity Registry side of ITI-93 and ITI-94,
//!   typed and with no store and no HTTP server.
//!
//! The audit trail the records go to (ATNA ITI-20 and its FHIR Feed) is the
//! `ihe-atna` crate.
//!
//! Every client (PIXm, PDQm, mCSD, PMIR and XCPD) is built from
//! `ferrohealth-smart`'s `OutboundClient`, which the caller's endpoint table
//! builds: the TLS, the timeouts, no redirect, the retry table and the
//! credential each request carries, HTTP Basic or a client credentials token
//! renewed once on a `401` (module `outbound`, IUA ITI-72).
//!
//! A PIXm, PDQm or XCPD exchange names whom it is made for, a user or the
//! client's own system (`ihe_atna::user`), and its audit record names that
//! user.
//!
//! The profiles are published at <https://profiles.ihe.net/ITI/>. The crate
//! depends on no application: it is the profiles' transactions as Rust, for
//! any caller. Its home is FerroHEALTH/FerroPIX, the FerroHEALTH Master
//! Patient Index, which adds the server sides as features: the readers of a
//! request and the writers of an answer, which a server puts on its own HTTP
//! stack and its own store (module `server`).
#![doc(test(attr(deny(warnings))))]

#[cfg(all(feature = "balp", any(feature = "pixm", feature = "pdqm")))]
mod audited;
#[cfg(any(feature = "pdqm", feature = "mcsd", feature = "pmir"))]
mod bundle;
#[cfg(feature = "outbound")]
pub mod exchange;
#[cfg(feature = "mcsd")]
pub mod mcsd;
#[cfg(feature = "outbound")]
pub mod outbound;
#[cfg(any(feature = "pixm", feature = "pdqm", feature = "mcsd", feature = "pmir"))]
pub mod outcome;
#[cfg(feature = "pdqm")]
pub mod pdqm;
#[cfg(feature = "pixm")]
pub mod pixm;
#[cfg(feature = "pmir")]
pub mod pmir;
#[cfg(all(feature = "balp", any(feature = "pixm", feature = "pdqm")))]
pub mod received;
#[cfg(feature = "rest")]
pub mod rest;
#[cfg(any(
    feature = "pixm-server",
    feature = "pdqm-server",
    feature = "pmir-server"
))]
pub mod server;
#[cfg(feature = "soap")]
pub mod soap;
#[cfg(feature = "xcpd")]
pub mod xcpd;
