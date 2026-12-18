// SPDX-FileCopyrightText: Cadasto B.V.
// SPDX-License-Identifier: BUSL-1.1

//! The console over invented data, for the browser screenshots and the axe
//! checks CI runs (`tests/e2e`): the testkit's OpenID Provider signs every
//! browser in, and a `wiremock` FerroPIX server answers each page with a
//! fixture. Every name, date and identifier is invented. It listens on [`ORIGIN`].
#![expect(
    clippy::print_stderr,
    reason = "an example reports why it could not start on its standard error"
)]

use std::collections::BTreeMap;
use std::process::ExitCode;

use app::config::Config;
use app::pix::Pix;
use app::sign_in::sign_in;
use ferrohealth_session::clock::Clock;
use ferropix_operator_api::overview::{DayCount, HourFeeds, Overview, Queue, QueueEntry};
use ferropix_operator_api::patient::Grade;
use ferropix_testkit::oidc::Provider;
use wiremock::matchers::{method, path};
use wiremock::{Mock, MockServer, ResponseTemplate};

/// The console's client id at the provider.
const CLIENT_ID: &str = "ferropix-console";

/// Where the console listens: CI sets `APP_URL`, `SERVER_HOST` and `SERVER_PORT` to match.
const ORIGIN: &str = "http://127.0.0.1:8000";

fn overview() -> Overview {
    Overview {
        queue: Queue {
            open: 37,
            waiting_over_week: 12,
            deferred: 3,
        },
        records_created_24h: 184,
        records_linked_24h: 161,
        versions_fed_today: 2_412,
        subscriptions_in_error: 1,
        queue_depth: (4..=17)
            .map(|day| DayCount {
                day: format!("2026-12-{day:02}"),
                open: 20 + (day * 7) % 19,
            })
            .collect(),
        feeds_per_hour: (0..24)
            .map(|hour| HourFeeds {
                hour: format!("2026-12-18T{hour:02}:00:00Z"),
                fhir: 40 + (hour * 13) % 37,
                v2: 25 + (hour * 7) % 23,
                pmir: 5 + hour % 6,
            })
            .collect(),
        oldest: [
            ("C-10470", "2026-12-04T09:12:00Z", 0.71),
            ("C-10472", "2026-12-05T10:40:00Z", 0.74),
            ("C-10474", "2026-12-06T08:05:00Z", 0.76),
            ("C-10479", "2026-12-09T15:30:00Z", 0.79),
        ]
        .into_iter()
        .map(|(candidate, created_at, score)| QueueEntry {
            candidate: candidate.to_owned(),
            created_at: created_at.to_owned(),
            score,
            grade: Grade::Probable,
        })
        .collect(),
    }
}

type Started = (
    Provider,
    MockServer,
    (
        app::config::Site,
        ferrohealth_session::routes::SignIn<app::sign_in::ConsolePages>,
        Pix,
    ),
);

async fn start(origin: &str) -> Result<Started, Box<dyn std::error::Error>> {
    let provider = Provider::start().await?;
    provider
        .approve(CLIENT_ID, "synthetic-steward-access-token")
        .await;
    let pix = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/operator/overview"))
        .respond_with(ResponseTemplate::new(200).set_body_json(overview()))
        .mount(&pix)
        .await;
    let text = format!(
        "[site]\norganisation = \"Acme Hospital\"\n\
         products = [{{ id = \"ferroterm\", name = \"FerroTERM\", url = \"https://term.acme.example/\" }}]\n\n\
         [pix]\nbase_url = \"{server}\"\n\n\
         [session]\nsecure_cookie = false\n\n\
         [oidc]\nissuer = \"{issuer}\"\n\
         authorization_endpoint = \"{authorization}\"\n\
         token_endpoint = \"{token}\"\n\
         jwks_uri = \"{jwks}\"\n\
         end_session_endpoint = \"{end}\"\n\
         client_id = \"{CLIENT_ID}\"\n\
         redirect_uri = \"{origin}/auth/callback\"\n\
         post_logout_redirect_uri = \"{origin}/signed-out\"\n",
        server = pix.uri(),
        issuer = provider.issuer(),
        authorization = provider.authorization_endpoint(),
        token = provider.token_endpoint(),
        jwks = provider.jwks_uri(),
        end = provider.end_session_endpoint(),
    );
    let settings = Config::from_sources(Some(&text), &BTreeMap::new())?.resolve()?;
    let sign_in = sign_in(&settings, Clock::system()).await?;
    let parts = (settings.site, sign_in, Pix::new(&settings.pix)?);
    Ok((provider, pix, parts))
}

fn main() -> ExitCode {
    let runtime = match tokio::runtime::Runtime::new() {
        Ok(runtime) => runtime,
        Err(error) => {
            eprintln!("the runtime could not start: {error}");
            return ExitCode::FAILURE;
        }
    };
    // The provider and the server live on `runtime` for as long as the console runs.
    let (_provider, _pix, (site, sign_in, pix)) = match runtime.block_on(start(ORIGIN)) {
        Ok(started) => started,
        Err(error) => {
            eprintln!("the fixtures could not start: {error}");
            return ExitCode::FAILURE;
        }
    };
    app::console::configure(site, sign_in, pix).run()
}
