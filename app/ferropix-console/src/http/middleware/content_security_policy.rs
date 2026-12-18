// SPDX-FileCopyrightText: Cadasto B.V.
// SPDX-License-Identifier: BUSL-1.1

//! The Content-Security-Policy, with a nonce made for each request.

use laravel::http::{Middleware, Next, Request, Response};
use laravel::view;

/// The policy header, enforced or, in debug mode, report-only so Vite's
/// development server runs.
#[derive(Debug, Clone, Copy)]
pub struct ContentSecurityPolicy {
    header: &'static str,
}

impl ContentSecurityPolicy {
    /// The enforced policy, or the report-only one in `debug` mode.
    #[must_use]
    pub const fn for_debug(debug: bool) -> Self {
        Self {
            header: if debug {
                "content-security-policy-report-only"
            } else {
                "content-security-policy"
            },
        }
    }
}

impl Middleware for ContentSecurityPolicy {
    async fn handle(&self, request: Request, next: Next) -> laravel::Result<Response> {
        let nonce = laravel::str::random(32);
        view::use_csp_nonce(&nonce);
        let response = next.run(request).await;
        if response.headers().contains_key(self.header) {
            return Ok(response);
        }
        // NOTE: CSP Level 3 §6.1.1 and §8.2: scripts only by this request's nonce, and what a
        // nonced script loads; styles stay inline-capable (owner decision, FerroUI#776).
        let policy = format!(
            "default-src 'self'; script-src 'nonce-{nonce}' 'strict-dynamic'; \
             style-src 'self' 'unsafe-inline'; img-src 'self' data:; connect-src 'self'; \
             object-src 'none'; base-uri 'none'; form-action 'self'; frame-ancestors 'none'"
        );
        Ok(response.with_header(self.header, policy))
    }
}
