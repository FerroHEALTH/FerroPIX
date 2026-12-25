// SPDX-FileCopyrightText: Cadasto B.V.
// SPDX-License-Identifier: BUSL-1.1

//! The authorization servers that did not answer when FerroPIX started.
//!
//! Two services that start together, after a power cut or a restored backup,
//! come up in any order. So an issuer that does not answer is asked again, and
//! readiness is down until it is read; its tokens answer `503` meanwhile
//! (`ferrohealth-smart`'s `LazyResourceServer`). An issuer that answers and
//! breaks a rule is a fault: it refuses the start, and one found out later is
//! logged as an error. No specification governs the start of a server: our own
//! design.

use std::error::Error;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use ferrohealth_health::registry::{Check, HealthIndicator, Outcome};
use ferrohealth_smart::metadata::DiscoveryError;
use ferrohealth_smart::resource::{LazyResourceServer, ResourceError, ResourceServer};
use http::StatusCode;
use tokio::task::{JoinHandle, JoinSet};

use crate::auth::Smart;

/// The name the indicator answers under in the readiness document.
pub const NAME: &str = "authorization_server";

/// The wait after the first failed read.
const FIRST_WAIT: Duration = Duration::from_secs(1);

/// The longest wait between two reads.
const LONGEST_WAIT: Duration = Duration::from_mins(1);

/// An issuer that did not answer at the start.
#[derive(Debug)]
pub(super) struct Late {
    /// Its resource server, which holds the key set once it is read.
    server: Arc<LazyResourceServer>,
    /// Why the last read failed.
    failure: Mutex<ResourceError>,
}

impl Late {
    /// Returns the issuer of `server`, whose first read failed with `failure`.
    pub(super) fn new(server: Arc<LazyResourceServer>, failure: ResourceError) -> Self {
        log(&server.settings().issuer, &failure);
        Self {
            server,
            failure: Mutex::new(failure),
        }
    }

    /// The issuer identifier.
    fn issuer(&self) -> &str {
        &self.server.settings().issuer
    }

    /// Reads the issuer until a read succeeds, after a wait that doubles from
    /// [`FIRST_WAIT`] to [`LONGEST_WAIT`].
    async fn read(&self) {
        let mut wait = FIRST_WAIT;
        loop {
            tokio::time::sleep(wait).await;
            wait = wait.saturating_mul(2).min(LONGEST_WAIT);
            match ResourceServer::discover(self.server.settings().clone()).await {
                Ok(_) => return self.server.read_until_read().await,
                Err(failure) => {
                    log(self.issuer(), &failure);
                    *self.failure.lock().unwrap_or_else(PoisonError::into_inner) = failure;
                }
            }
        }
    }

    /// Says why the issuer is not read, none once it is.
    fn unread(&self) -> Option<String> {
        if self.server.is_read() {
            return None;
        }
        let failure = self.failure.lock().unwrap_or_else(PoisonError::into_inner);
        let state = if unanswered(&failure) {
            "does not answer yet"
        } else {
            "answers and cannot be used"
        };
        Some(format!(
            "the authorization server {} {state}: {}",
            self.issuer(),
            ferrohealth_server::run::chain(&*failure)
        ))
    }
}

/// Logs why `issuer` could not be read: a wait, or a fault for a person to
/// repair.
fn log(issuer: &str, failure: &ResourceError) {
    let error = ferrohealth_server::run::chain(failure);
    if unanswered(failure) {
        tracing::warn!(
            issuer,
            %error,
            "the authorization server does not answer yet, so its tokens are refused; it is asked again"
        );
    } else {
        tracing::error!(
            issuer,
            %error,
            "the authorization server answers and cannot be used, so its tokens are refused; it is asked again"
        );
    }
}

/// Reads each of `late` in the background until all are read, none when no
/// issuer is late.
pub(super) fn read_all(late: &[Arc<Late>]) -> Option<JoinHandle<()>> {
    if late.is_empty() {
        return None;
    }
    let mut reads = JoinSet::new();
    for one in late.iter().map(Arc::clone) {
        reads.spawn(async move { one.read().await });
    }
    Some(tokio::spawn(async move {
        while let Some(read) = reads.join_next().await {
            if let Err(error) = read {
                tracing::error!(%error, "the task that reads an authorization server failed");
            }
        }
    }))
}

/// Returns whether `failure` says that the issuer did not answer: no
/// connection, no answer in time, or a server that is not up yet behind its
/// proxy (`429` or a `5xx`).
///
/// A certificate that is not trusted is an answer.
pub(super) fn unanswered(failure: &ResourceError) -> bool {
    match failure {
        ResourceError::Discovery(DiscoveryError::Transport { source, .. }) => !untrusted(source),
        ResourceError::Discovery(DiscoveryError::Status { status, .. })
        | ResourceError::KeySetStatus { status, .. } => {
            status.is_server_error() || *status == StatusCode::TOO_MANY_REQUESTS
        }
        _ => false,
    }
}

/// Returns whether `error`, or a cause of it, refuses a certificate.
fn untrusted(error: &(dyn Error + 'static)) -> bool {
    if let Some(rustls::Error::InvalidCertificate(_)) = error.downcast_ref::<rustls::Error>() {
        return true;
    }
    // NOTE: std `io::Error::source` answers the cause of the error it wraps and never that error.
    let wrapped = error
        .downcast_ref::<std::io::Error>()
        .and_then(std::io::Error::get_ref);
    if let Some(wrapped) = wrapped {
        return untrusted(wrapped);
    }
    error.source().is_some_and(untrusted)
}

/// The readiness indicator of the authorization servers: down while one that
/// did not answer at the start is not read, or while the described one names no
/// token endpoint.
#[derive(Debug)]
pub struct AuthorizationServers(pub Arc<Smart>);

impl HealthIndicator for AuthorizationServers {
    fn name(&self) -> &'static str {
        NAME
    }

    fn check(&self) -> Check<'_> {
        let unread: Vec<String> = self
            .0
            .late
            .iter()
            .filter_map(|late| late.unread())
            .collect();
        let outcome = if !unread.is_empty() {
            Outcome::down(unread.join("; "))
        } else if self.0.is_undescribed() {
            Outcome::down(
                "the metadata of the described authorization server names no token_endpoint",
            )
        } else {
            Outcome::up()
        };
        Box::pin(std::future::ready(outcome))
    }
}
