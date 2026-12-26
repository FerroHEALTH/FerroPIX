// SPDX-FileCopyrightText: Cadasto B.V.
// SPDX-License-Identifier: BUSL-1.1

//! The console's own file: `[server]`, the proxies in front of the console, `[site]`, what the frame
//! names, `[pix]`, the FerroPIX server it is a client of, and `ferrohealth-session`'s `[oidc]` and `[session]`.
//!
//! The file is the one `FERROPIX_CONSOLE_CONFIG` names, with
//! `FERROPIX_CONSOLE__<SECTION>__<KEY>` overrides and the `_file` rule for
//! every secret (`ferrohealth-config`). What Laravel for Rust owns (the
//! listener, `APP_KEY`, `APP_URL`, the log) is read from its own `APP_*`,
//! `SERVER_*` and `LOG_*` variables. No specification governs the shape:
//! our own design.
//!
//! ```toml
//! [server]
//! trusted_proxies = ["10.0.0.5"]
//!
//! [site]
//! organisation = "Acme Hospital"
//! profile_url = "https://smart.example.org/profile"
//! products = [{ id = "ferroterm", name = "FerroTERM", url = "https://term.example.org/" }]
//!
//! [pix]
//! base_url = "https://pix.example.org/"
//! timeout = "30s"
//! admin_scope = "__ferropix.admin"
//!
//! [oidc]
//! issuer = "https://idp.example.org/realms/console"
//! client_id = "ferropix-console"
//! client_secret_file = "/run/secrets/oidc-client"
//! redirect_uri = "https://console.example.org/auth/callback"
//!
//! [session]
//! store = "memory"
//! idle_timeout = "30min"
//! absolute_timeout = "12h"
//! ```

pub mod error;

use std::collections::BTreeMap;
use std::time::Duration;

use ferrohealth_config::loader::Loader;
use ferrohealth_config::units::Duration as Span;
use ferrohealth_server::client_address::TrustedProxy;
use ferrohealth_session::config::client::OidcSettings;
use ferrohealth_session::config::oidc::OidcSection;
use ferrohealth_session::config::session::{SessionSection, SessionSettings};
use serde::{Deserialize, Serialize};
use url::Url;

use crate::config::error::Error;

/// The prefix of the console's variables: `FERROPIX_CONSOLE_CONFIG` names
/// the file and `FERROPIX_CONSOLE__` overrides a key.
pub const PREFIX: &str = "FERROPIX_CONSOLE";

/// The console's file as written.
#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(default, deny_unknown_fields)]
pub struct Config {
    /// `[server]`: the proxies in front of the console.
    pub server: Server,
    /// `[site]`: the organisation, the steward's profile and the products the
    /// site runs beside FerroPIX.
    pub site: Site,
    /// `[pix]`: the FerroPIX server the console is a client of.
    pub pix: Pix,
    /// `[oidc]`: the OpenID Provider stewards sign in at; without it the
    /// console offers no sign-in.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub oidc: Option<OidcSection>,
    /// `[session]`: the store and the lifetimes of a steward's session.
    pub session: SessionSection,
}

/// `[server]`, what the console knows of the proxy that ends its TLS.
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(default, deny_unknown_fields)]
pub struct Server {
    /// The proxies whose `X-Forwarded-For` and `X-Forwarded-Proto` headers are
    /// believed, each an address or a CIDR block. Empty, the headers of every
    /// request are ignored. No other forwarded header is read.
    pub trusted_proxies: Vec<TrustedProxy>,
}

/// `[site]`, which every page's frame shows. It holds no secret and no
/// identity, so it reaches the browser as written.
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(default, deny_unknown_fields)]
pub struct Site {
    /// The organisation's name, under the product in the sidebar.
    pub organisation: String,
    /// The steward's profile page at FerroSMART, the user menu's Profile.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub profile_url: Option<String>,
    /// The other FerroHEALTH products the site runs, for the switcher.
    pub products: Vec<Sibling>,
}

/// A FerroHEALTH product beside FerroPIX.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Sibling {
    /// Its id, such as `ferroterm`.
    pub id: String,
    /// Its name, such as `FerroTERM`.
    pub name: String,
    /// Its console's address.
    pub url: String,
}

/// `[pix]` as written.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(default, deny_unknown_fields)]
pub struct Pix {
    /// The root of the FerroPIX server's HTTP surface, under which it serves
    /// `/health`, `/fhir` and `/operator`.
    pub base_url: String,
    /// How long one call to the server may take.
    pub timeout: Span,
    /// The scope the server's `[operator] admin_scope` names: the console
    /// offers an administrator's actions only when the provider granted it.
    pub admin_scope: String,
}

impl Default for Pix {
    fn default() -> Self {
        Self {
            base_url: String::from("http://127.0.0.1:8080/"),
            timeout: Span::from_secs(30),
            admin_scope: String::from("__ferropix.admin"),
        }
    }
}

/// The checked settings the console runs on.
#[derive(Debug, Clone)]
pub struct Settings {
    /// The proxies in front of the console.
    pub server: Server,
    /// What the frame names.
    pub site: Site,
    /// The FerroPIX server.
    pub pix: PixSettings,
    /// The session's store and lifetimes.
    pub session: SessionSettings,
    /// The provider, when one is configured.
    pub oidc: Option<OidcSettings>,
}

/// `[pix]` checked.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PixSettings {
    /// The server's root, ending in `/`.
    pub base: Url,
    /// How long one call may take.
    pub timeout: Duration,
    /// The scope that makes a steward an administrator.
    pub admin_scope: String,
}

impl Config {
    /// Reads the file `FERROPIX_CONSOLE_CONFIG` names and the process
    /// environment; without the variable only the defaults and the
    /// environment stand.
    ///
    /// # Errors
    /// Returns [`Error::Load`] with every refusal of the loader.
    pub fn load() -> Result<Self, Error> {
        Ok(Loader::new(PREFIX)?.load::<Self>(None)?.into_parts().0)
    }

    /// Reads `text` as the file and `environment` over it, for a test that
    /// states both.
    ///
    /// # Errors
    /// Returns [`Error::Load`] with every refusal of the loader.
    pub fn from_sources(
        text: Option<&str>,
        environment: &BTreeMap<String, String>,
    ) -> Result<Self, Error> {
        Ok(Loader::new(PREFIX)?
            .load_sources::<Self>(text, None, environment)?
            .into_parts()
            .0)
    }

    /// Checks every section into the settings the console runs on.
    ///
    /// # Errors
    /// Returns [`Error::Url`] or [`Error::UrlShape`] for a `pix.base_url`
    /// that is not an http or https root, [`Error::Zero`] for a zero
    /// timeout, and [`Error::Session`] for a refused `[oidc]` or
    /// `[session]`.
    pub fn resolve(&self) -> Result<Settings, Error> {
        let base = base_url("pix.base_url", &self.pix.base_url)?;
        let timeout = match self.pix.timeout.as_millis() {
            0 => {
                return Err(Error::Zero { key: "pix.timeout" });
            }
            millis => Duration::from_millis(millis),
        };
        if let Some(profile) = &self.site.profile_url {
            base_url("site.profile_url", profile)?;
        }
        for sibling in &self.site.products {
            base_url("site.products.url", &sibling.url)?;
        }
        let oidc = self
            .oidc
            .as_ref()
            .map(|oidc| {
                oidc.check_with_tls(&ferrohealth_smart::config::ServerTls)
                    .map_err(Error::from)
            })
            .transpose()?;
        Ok(Settings {
            server: self.server.clone(),
            site: self.site.clone(),
            pix: PixSettings {
                base,
                timeout,
                admin_scope: self.pix.admin_scope.clone(),
            },
            session: self.session.check()?,
            oidc,
        })
    }
}

fn base_url(key: &'static str, text: &str) -> Result<Url, Error> {
    let mut url = Url::parse(text).map_err(|source| Error::Url { key, source })?;
    let shape = |reason| Error::UrlShape { key, reason };
    if !matches!(url.scheme(), "http" | "https") {
        return Err(shape("must be an http or https URL"));
    }
    if url.host().is_none() {
        return Err(shape("must name a host"));
    }
    if !url.username().is_empty() || url.password().is_some() {
        return Err(shape("must not carry userinfo"));
    }
    if url.query().is_some() || url.fragment().is_some() {
        return Err(shape("must not carry a query or a fragment"));
    }
    // NOTE: RFC 3986 §5.2.3: a reference merges with the base path up to its
    // last `/`, so the base ends in one or its last segment would be dropped.
    if !url.path().ends_with('/') {
        let path = format!("{}/", url.path());
        url.set_path(&path);
    }
    Ok(url)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn resolved(text: &str) -> Result<Settings, Error> {
        Config::from_sources(Some(text), &BTreeMap::new())?.resolve()
    }

    #[test]
    fn the_base_url_gains_its_closing_slash() {
        let settings = resolved("[pix]\nbase_url = \"https://pix.example.org/api\"\n")
            .expect("the file is valid");
        assert_eq!("https://pix.example.org/api/", settings.pix.base.as_str());
    }

    #[test]
    fn a_base_url_with_userinfo_is_refused() {
        let refused = resolved("[pix]\nbase_url = \"https://a:b@pix.example.org/\"\n");
        assert!(
            matches!(
                refused,
                Err(Error::UrlShape {
                    key: "pix.base_url",
                    ..
                })
            ),
            "{refused:?}"
        );
    }

    #[test]
    fn a_zero_timeout_is_refused() {
        let refused = resolved("[pix]\ntimeout = \"0s\"\n");
        assert!(
            matches!(refused, Err(Error::Zero { key: "pix.timeout" })),
            "{refused:?}"
        );
    }

    #[test]
    fn an_unknown_key_is_refused() {
        let refused = Config::from_sources(Some("[pix]\nbase = \"x\"\n"), &BTreeMap::new());
        assert!(matches!(refused, Err(Error::Load(_))), "{refused:?}");
    }
}
