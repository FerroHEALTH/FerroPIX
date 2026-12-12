// SPDX-FileCopyrightText: Cadasto B.V.
// SPDX-License-Identifier: MIT OR Apache-2.0

//! The integration tests of `ihe-iti`, one binary with a module per profile.
//!
//! The modules carry `#[cfg(test)]`, which an integration test always has, so
//! the test-scoped relaxations of `clippy.toml` reach their helpers too.

#[cfg(test)]
#[cfg(all(
    feature = "balp",
    any(feature = "pixm", feature = "pdqm", feature = "mcsd", feature = "pmir")
))]
mod audit;
#[cfg(test)]
#[cfg(all(
    feature = "balp",
    feature = "pixm-server",
    feature = "pixm-source",
    feature = "pdqm-server",
    feature = "pmir"
))]
mod conformance;
#[cfg(test)]
#[cfg(any(feature = "pixm-server", feature = "pdqm-server"))]
mod display;
#[cfg(test)]
mod features;
#[cfg(test)]
#[cfg(feature = "mcsd")]
mod mcsd;
#[cfg(test)]
#[cfg(any(
    feature = "pixm",
    feature = "pdqm",
    feature = "mcsd",
    feature = "pmir",
    feature = "xcpd"
))]
mod outbound;
#[cfg(test)]
#[cfg(feature = "pdqm")]
mod pdqm;
#[cfg(test)]
#[cfg(feature = "pixm")]
mod pixm;
#[cfg(test)]
#[cfg(feature = "pmir")]
mod pmir;
#[cfg(test)]
#[cfg(any(feature = "mcsd", feature = "pdqm", feature = "pixm", feature = "xcpd"))]
mod timing;
#[cfg(test)]
#[cfg(feature = "xcpd")]
mod xcpd;
