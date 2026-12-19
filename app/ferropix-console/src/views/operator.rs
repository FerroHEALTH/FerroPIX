// SPDX-FileCopyrightText: Cadasto B.V.
// SPDX-License-Identifier: BUSL-1.1

//! The signed-in steward as every page shows them: a name and a role,
//! never a token or a scope list.

use std::future::ready;

use axum::extract::FromRequestParts;
use ferrohealth_session::record::{Credential, Held, Session};
use http::request::Parts;
use laravel::prelude::*;
use serde::Serialize;

use crate::pix::AccessToken;

/// The steward's role, as the console's actions read it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Role {
    /// A data steward.
    Steward,
    /// An administrator, whom the provider granted the admin scope.
    Admin,
}

/// The signed-in steward.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Operator {
    /// The name the provider gave.
    pub name: Option<String>,
    /// The role.
    pub role: Role,
}

impl Operator {
    /// The steward of a live session, `None` for any other.
    #[must_use]
    pub fn of(held: &Held, admin_scope: &str) -> Option<Self> {
        let Held::SignedIn(session) = held else {
            return None;
        };
        Some(Self::from_session(session, admin_scope))
    }

    /// The steward of `session`, an administrator when it holds
    /// `admin_scope`.
    #[must_use]
    pub fn from_session(session: &Session, admin_scope: &str) -> Self {
        let admin = session
            .scopes()
            .iter()
            .any(|granted| granted == admin_scope);
        Self {
            name: session.operator().map(str::to_owned),
            role: if admin { Role::Admin } else { Role::Steward },
        }
    }
}

/// The access token of a live session; `None` for any other, and for a
/// Basic sign-in, which carries no token for the server.
#[must_use]
pub fn token(held: &Held) -> Option<AccessToken> {
    match held {
        Held::SignedIn(session) => match session.credential() {
            Credential::Bearer(token) => Some(AccessToken::new(token.clone())),
            Credential::Basic { .. } => None,
        },
        Held::TokenExpired | Held::Ended | Held::Absent => None,
    }
}

/// The signed-in steward's access token, which every handler that calls the
/// server takes as an extractor; a request without one answers `401`.
#[derive(Debug)]
pub struct Steward(pub AccessToken);

impl<S: Send + Sync> FromRequestParts<S> for Steward {
    type Rejection = laravel::Error;

    fn from_request_parts(
        parts: &mut Parts,
        _state: &S,
    ) -> impl Future<Output = laravel::Result<Self>> + Send {
        ready(
            parts
                .extensions
                .get::<Held>()
                .and_then(token)
                .map(Self)
                .or_abort(401),
        )
    }
}

/// Holds a page that only an administrator may use: a request whose session
/// lacks `admin_scope` answers `403`, the page that names the role.
///
/// # Errors
/// Fails with `403` for a steward without the admin scope.
pub fn administrator(request: &Request, admin_scope: &str) -> laravel::Result<()> {
    request
        .extension::<Held>()
        .and_then(|held| Operator::of(held, admin_scope))
        .filter(|operator| operator.role == Role::Admin)
        .map(|_admin| ())
        .or_abort(403)
}
