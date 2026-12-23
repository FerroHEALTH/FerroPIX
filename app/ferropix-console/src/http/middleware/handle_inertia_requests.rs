// SPDX-FileCopyrightText: Cadasto B.V.
// SPDX-License-Identifier: BUSL-1.1

//! The props every page shares, and the Inertia settings that keep a page's
//! data out of the browser's history.

use ferrohealth_session::record::Held;
use laravel::inertia::{self, Props, props};
use laravel::prelude::*;

use crate::config::Site;
use crate::preferences::Preferences;
use crate::views::locale::Locale;
use crate::views::operator::Operator;

/// The session key of the notice a page shows once, such as an expired form.
pub const NOTICE: &str = "notice";

/// What the session has left, for the page's session watch.
#[derive(Debug, Clone, Copy, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SessionReport {
    /// The seconds before the idle or the absolute lifetime ends, whichever is first.
    pub seconds_left: u32,
}

/// The console's Inertia middleware.
#[derive(Debug, Clone)]
pub struct HandleInertiaRequests {
    /// What the frame names.
    pub site: Site,
    /// The scope that makes a steward an administrator.
    pub admin_scope: String,
}

impl inertia::Middleware for HandleInertiaRequests {
    fn share(&self, request: &Request) -> impl Future<Output = laravel::Result<Props>> + Send {
        let held = request.extension::<Held>();
        let operator = held.and_then(|held| Operator::of(held, &self.admin_scope));
        let left = match held {
            Some(Held::SignedIn(session)) => Some(session.left()),
            _ => None,
        };
        std::future::ready(Ok(props! {
            locale => Locale::of(request),
            site => self.site.clone(),
            operator => operator,
            session => left.map(|left| SessionReport { seconds_left: left.idle.min(left.absolute) }),
            notice => request.session().ok().and_then(|session| session.get::<String>(NOTICE)),
            requestId => request.id().map(str::to_owned),
            preferences => Preferences::of(request),
        }))
    }

    // NOTE: laravel-rust 0.5 inertia.md, "History encryption": a page's props reach the
    // browser's history encrypted, and the sign-out clears the key.
    fn configure(&self, config: inertia::Config) -> inertia::Config {
        config.encrypt_history(true)
    }

    fn error_page(&self) -> Option<&str> {
        Some("Error")
    }
}
