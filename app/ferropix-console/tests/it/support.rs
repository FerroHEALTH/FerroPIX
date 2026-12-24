// SPDX-FileCopyrightText: Cadasto B.V.
// SPDX-License-Identifier: BUSL-1.1

//! The console a test drives: signed in at the testkit's OpenID Provider and
//! calling a `wiremock` FerroPIX server.

use std::collections::BTreeMap;
use std::error::Error;

use app::config::Config;
use app::pix::Pix;
use app::sign_in::sign_in;
use ferrohealth_session::clock::Clock;
use ferropix_testkit::oidc::{CODE_GRANT, IdTokenClaims, Provider, TokenAnswer};
use laravel::Application;
use laravel::testing::{MakesHttpRequests as _, TestResponse};
use stub_server::MockServer;
use url::Url;

/// The console's client id at the test provider.
pub(crate) const CLIENT_ID: &str = "ferropix-console";

/// The synthetic access token every test steward signs in with.
pub(crate) const ACCESS: &str = "synthetic-steward-access-token";

/// The synthetic refresh token a test steward's sign-in leaves.
pub(crate) const REFRESH: &str = "synthetic-steward-refresh-token";

/// The session cookie of the console, `Secure` off on loopback.
pub(crate) const SESSION_COOKIE: &str = "ferropix_console_session";

/// A console signed in at a test provider, over a `wiremock` server.
pub(crate) struct Console {
    /// The app.
    pub(crate) app: Application,
    /// The provider.
    pub(crate) provider: Provider,
    /// The FerroPIX server.
    pub(crate) pix: MockServer,
}

impl Console {
    /// A console whose provider and server are fresh.
    pub(crate) async fn start() -> Result<Self, Box<dyn Error>> {
        Self::start_with("").await
    }

    /// The console of [`Self::start`], its file opening with `head`.
    pub(crate) async fn start_with(head: &str) -> Result<Self, Box<dyn Error>> {
        let provider = Provider::start().await?;
        let pix = MockServer::start().await;
        ferropix_testkit::served::guard(&pix).await;
        let text = format!(
            "{head}\n[pix]\nbase_url = \"{server}\"\n\n\
             [session]\nsecure_cookie = false\n\n\
             [oidc]\nissuer = \"{issuer}\"\n\
             authorization_endpoint = \"{authorization}\"\n\
             token_endpoint = \"{token}\"\n\
             jwks_uri = \"{jwks}\"\n\
             end_session_endpoint = \"{end}\"\n\
             client_id = \"{CLIENT_ID}\"\n\
             redirect_uri = \"http://127.0.0.1:3000/auth/callback\"\n\
             post_logout_redirect_uri = \"http://127.0.0.1:3000/signed-out\"\n",
            server = pix.uri(),
            issuer = provider.issuer(),
            authorization = provider.authorization_endpoint(),
            token = provider.token_endpoint(),
            jwks = provider.jwks_uri(),
            end = provider.end_session_endpoint(),
        );
        let settings = Config::from_sources(Some(&text), &BTreeMap::new())?.resolve()?;
        let sign_in = sign_in(&settings, Clock::system()).await?;
        let app = app::testing::configure(
            settings.server,
            settings.site,
            sign_in,
            Pix::new(&settings.pix)?,
        )
        .create();
        Ok(Self { app, provider, pix })
    }

    /// Signs a steward in and returns the session cookie's value, with every
    /// answer of the flow for a test that inspects them.
    pub(crate) async fn sign_in(&self) -> Result<(String, Vec<TestResponse>), Box<dyn Error>> {
        self.sign_in_granted(None).await
    }

    /// [`Self::sign_in`] with the scopes the provider says it granted, when
    /// they are not the ones asked for.
    pub(crate) async fn sign_in_granted(
        &self,
        scope: Option<&str>,
    ) -> Result<(String, Vec<TestResponse>), Box<dyn Error>> {
        let begun = self.app.get("/login?return=%2F").await;
        let location = Url::parse(begun.header("location").ok_or("a redirect")?)?;
        let query: BTreeMap<String, String> = location.query_pairs().into_owned().collect();
        let nonce = query.get("nonce").ok_or("a nonce")?;
        let state = query.get("state").ok_or("a state")?;
        let claims = IdTokenClaims::new(&self.provider.issuer(), CLIENT_ID, nonce);
        let answer = TokenAnswer {
            id_token: Some(self.provider.id_token(&claims)?),
            refresh_token: Some(REFRESH.to_owned()),
            scope: scope.map(str::to_owned),
            ..TokenAnswer::bearer(ACCESS)
        };
        self.provider.answer_grant(&[CODE_GRANT], &answer).await?;
        let back = self
            .app
            .get(format!("/auth/callback?code=synthetic-code&state={state}"))
            .with_cookies_from(&begun)
            .await;
        let session = back.cookie(SESSION_COOKIE).ok_or("a session cookie")?;
        Ok((session, vec![begun, back]))
    }
}

/// Everything `response` carries: its status, every header and its body.
pub(crate) fn carried(response: &TestResponse) -> String {
    let headers: Vec<String> = response
        .headers()
        .iter()
        .map(|(name, value)| format!("{name}: {}", String::from_utf8_lossy(value.as_bytes())))
        .collect();
    format!(
        "{}\n{}\n{}",
        response.status(),
        headers.join("\n"),
        response.text()
    )
}
