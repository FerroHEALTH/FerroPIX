// SPDX-FileCopyrightText: Cadasto B.V.
// SPDX-License-Identifier: BUSL-1.1

//! The one client of the FerroPIX server.
//!
//! Every call carries the steward's own access token and an `X-Request-Id`
//! the console mints, and every failure is a typed [`PixError`] that keeps
//! the status and the RFC 9457 problem type, never a body.
//!
//! A path is built from fixed segments and ids a handler checked before,
//! never from text a person typed: a search posts its fields in a body.
//! No specification governs the client: our own design.

use std::fmt;
use std::time::Duration;

use ferrohealth_secret::secret::Secret;
use ferropix_operator_api::actions::{ActionFilter, EXPORT_NEXT};
use ferropix_operator_api::problem::Problem;
use http::{Method, StatusCode};
use serde::Serialize;
use serde::de::DeserializeOwned;
use url::Url;

use crate::config::PixSettings;
use crate::config::error::Error;

/// The header that carries the request id to the server.
pub const REQUEST_ID: &str = "x-request-id";

/// The steward's access token, as the session holds it; never rendered.
#[derive(Clone)]
pub struct AccessToken(Secret);

impl AccessToken {
    /// The token `secret`.
    #[must_use]
    pub const fn new(secret: Secret) -> Self {
        Self(secret)
    }
}

impl fmt::Debug for AccessToken {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("AccessToken(..)")
    }
}

/// Why a call to the server did not give its document.
#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum PixError {
    /// The server answered with a refusal: its status and, when it sent one
    /// of its own problem types, the type's code.
    #[error("the FerroPIX server refused the call with {status}")]
    Refused {
        /// The status.
        status: StatusCode,
        /// The code of the problem's `type`, such as `already-held`.
        code: Option<String>,
    },
    /// The server could not be reached, or did not answer in time.
    #[error("the FerroPIX server could not be reached")]
    Unreachable {
        /// Whether the call ran out of time.
        timeout: bool,
        /// The transport's refusal.
        #[source]
        source: reqwest::Error,
    },
    /// The server answered with a document the console cannot read.
    #[error("the FerroPIX server answered with a document the console cannot read")]
    Decode(#[source] reqwest::Error),
}

impl PixError {
    /// The status the console answers the browser with for this failure:
    /// the server's own refusal status for a 4xx, and `503` for a server
    /// that failed, could not be reached or sent what cannot be read.
    #[must_use]
    pub fn status(&self) -> StatusCode {
        match self {
            Self::Refused { status, .. } if status.is_client_error() => *status,
            Self::Refused { .. } | Self::Unreachable { .. } | Self::Decode(_) => {
                StatusCode::SERVICE_UNAVAILABLE
            }
        }
    }

    /// The code of the refusal's problem type, when the server named one.
    #[must_use]
    pub fn code(&self) -> Option<&str> {
        match self {
            Self::Refused { code, .. } => code.as_deref(),
            Self::Unreachable { .. } | Self::Decode(_) => None,
        }
    }
}

/// One part of the audit trail's export.
#[derive(Debug)]
pub struct ExportPart {
    /// The part as CSV, with its header row.
    pub csv: String,
    /// The action the rest are older than, when actions follow this part.
    pub next: Option<String>,
}

/// The client of the FerroPIX server.
#[derive(Debug, Clone)]
pub struct Pix {
    base: Url,
    http: reqwest::Client,
    admin_scope: String,
}

impl Pix {
    /// The client of the server `settings` names.
    ///
    /// # Errors
    /// Returns [`Error::Client`] when the HTTP client cannot be built.
    pub fn new(settings: &PixSettings) -> Result<Self, Error> {
        let http = reqwest::Client::builder()
            .timeout(settings.timeout)
            .connect_timeout(settings.timeout.min(Duration::from_secs(5)))
            .redirect(reqwest::redirect::Policy::none())
            .build()
            .map_err(Error::Client)?;
        Ok(Self {
            base: settings.base.clone(),
            http,
            admin_scope: settings.admin_scope.clone(),
        })
    }

    /// The scope that makes a steward an administrator.
    #[must_use]
    pub fn admin_scope(&self) -> &str {
        &self.admin_scope
    }

    /// Reads the document at `segments` under the server's root.
    ///
    /// # Errors
    /// Returns the [`PixError`] of the call.
    pub async fn read<T: DeserializeOwned>(
        &self,
        token: &AccessToken,
        segments: &[&str],
        query: &[(&str, String)],
    ) -> Result<T, PixError> {
        let mut url = self.url(segments);
        if !query.is_empty() {
            url.query_pairs_mut().extend_pairs(query);
        }
        Self::answer(token, self.http.get(url)).await
    }

    /// Sends `body` with `method` to `segments` and reads the answer.
    ///
    /// # Errors
    /// Returns the [`PixError`] of the call.
    pub async fn send<B: Serialize + Sync, T: DeserializeOwned>(
        &self,
        method: Method,
        token: &AccessToken,
        segments: &[&str],
        body: &B,
    ) -> Result<T, PixError> {
        let request = self.http.request(method, self.url(segments)).json(body);
        Self::answer(token, request).await
    }

    /// The address of `segments` under the server's root.
    fn url(&self, segments: &[&str]) -> Url {
        let mut url = self.base.clone();
        if let Ok(mut path) = url.path_segments_mut() {
            path.pop_if_empty().extend(segments);
        }
        url
    }

    /// Reads one part of the audit trail's CSV export.
    ///
    /// # Errors
    /// Returns the [`PixError`] of the call.
    pub async fn export(
        &self,
        token: &AccessToken,
        filter: &ActionFilter,
    ) -> Result<ExportPart, PixError> {
        let request = self
            .http
            .post(self.url(&["operator", "actions", "export"]))
            .json(filter);
        let answer = Self::succeeded(token, request).await?;
        let next = answer
            .headers()
            .get(EXPORT_NEXT)
            .and_then(|id| id.to_str().ok())
            .map(str::to_owned);
        let csv = answer.text().await.map_err(PixError::Decode)?;
        Ok(ExportPart { csv, next })
    }

    /// Sends `request` and reads the answer as `T` or as the refusal it is.
    async fn answer<T: DeserializeOwned>(
        token: &AccessToken,
        request: reqwest::RequestBuilder,
    ) -> Result<T, PixError> {
        Self::succeeded(token, request)
            .await?
            .json::<T>()
            .await
            .map_err(PixError::Decode)
    }

    /// Sends `request` with the steward's token and a fresh request id, and
    /// gives the answer when it succeeded, else the refusal it is.
    async fn succeeded(
        token: &AccessToken,
        request: reqwest::RequestBuilder,
    ) -> Result<reqwest::Response, PixError> {
        let response = request
            .bearer_auth(token.0.expose())
            .header(REQUEST_ID, uuid::Uuid::now_v7().to_string())
            .send()
            .await
            .map_err(|source| PixError::Unreachable {
                timeout: source.is_timeout(),
                source,
            })?;
        let status = response.status();
        if status.is_success() {
            return Ok(response);
        }
        // NOTE: RFC 9457 §3.1.1: only the problem's type is kept, never its detail or
        // the body, which may quote what the request named.
        let code = response
            .json::<Problem>()
            .await
            .ok()
            .and_then(|problem| problem.slug().map(str::to_owned));
        Err(PixError::Refused { status, code })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_client_refusal_keeps_its_status_and_a_failing_server_is_unavailable() {
        let refused = PixError::Refused {
            status: StatusCode::FORBIDDEN,
            code: None,
        };
        assert_eq!(StatusCode::FORBIDDEN, refused.status());
        let failed = PixError::Refused {
            status: StatusCode::INTERNAL_SERVER_ERROR,
            code: None,
        };
        assert_eq!(StatusCode::SERVICE_UNAVAILABLE, failed.status());
    }

    #[test]
    fn a_token_is_never_rendered() {
        let token = AccessToken::new(Secret::new("synthetic-access"));
        assert_eq!("AccessToken(..)", format!("{token:?}"));
    }
}
