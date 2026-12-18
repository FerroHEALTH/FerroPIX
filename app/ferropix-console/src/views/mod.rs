// SPDX-FileCopyrightText: Cadasto B.V.
// SPDX-License-Identifier: BUSL-1.1

//! The typed view models every page's props are built from.
//!
//! A page's props reach the browser, so each view model names exactly what
//! its page shows and nothing the operator API sent beside it: an
//! identifier is only ever its masked form, a token never appears, and a
//! revealed value is never a prop (it travels over its own JSON route into
//! React state). No specification governs the shape: our own design
//! (`docs/architecture.md` section 12.1).

pub mod locale;
pub mod operator;
