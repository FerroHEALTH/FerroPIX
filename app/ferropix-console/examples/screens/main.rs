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
use ferropix_operator_api::candidate::{CandidateRow, Side, Status};
use ferropix_operator_api::overview::{
    Asked, Backlog, Behind, DayCount, HourFeeds, HttpListener, Listeners, Merges, MllpListener,
    NotificationChannel, Overview, Queue, Quiet,
};
use ferropix_operator_api::patient::{DomainKind, DomainRef, Grade, Summary};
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
        questions: Asked {
            open: 2,
            deaths: 1,
            current_pseudonyms: 1,
            oldest_seconds: 183_600,
        },
        records_created_24h: 184,
        records_linked_24h: 161,
        versions_fed_today: 2_412,
        sources_fed_today: 5,
        sources: 5,
        v2_refused_today: 23,
        sources_behind: vec![Behind {
            source: String::from(registry::SENDER),
            name: String::from("GPNET|ADT"),
            lag_seconds: 240,
        }],
        sources_quiet: vec![Quiet {
            source: String::from("regio-xchg"),
            name: String::from("regio-xchg"),
            silent_days: Some(6),
        }],
        merges: Merges {
            made: 214,
            stewards: 4,
            undone: 3,
        },
        subscriptions_in_error: 1,
        notifications: vec![Backlog {
            channel: NotificationChannel::Hl7v2,
            destination: String::from("Pharmacy"),
            waiting: 18,
            failing: 18,
            abandoned_24h: 2,
            oldest: Some(String::from("2026-12-18T08:40:00Z")),
        }],
        listeners: Listeners {
            http: HttpListener {
                port: 8080,
                requests_last_minute: 212,
            },
            mllp: Some(MllpListener {
                port: 2575,
                last_message: Some(String::from("2026-12-18T10:59:56Z")),
                senders_seen_today: 4,
                senders: 4,
            }),
        },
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
        oldest: oldest(),
    }
}

/// The four pairs waiting longest, with their persons and sources.
fn oldest() -> Vec<CandidateRow> {
    let domain = |name: &str| {
        let n = match name {
            "Hospital EHR" => 1,
            "GP network" => 2,
            "Laboratory" => 3,
            _ => 4,
        };
        DomainRef {
            id: format!("0193f2c0-0000-7000-8000-0000000000{}", 10 + n),
            system: format!("urn:oid:2.999.10.{n}"),
            name: name.to_owned(),
            kind: DomainKind::Local,
        }
    };
    [
        (
            "10470",
            "2026-12-04T09:12:00Z",
            0.71,
            ("Tim Dummy", "2012-10-03", "male"),
            ("Laboratory", "GP network"),
        ),
        (
            "10472",
            "2026-12-05T10:40:00Z",
            0.74,
            ("Eva Specimen", "1939-04-11", "female"),
            ("GP network", "Hospital EHR"),
        ),
        (
            "10474",
            "2026-12-06T08:05:00Z",
            0.76,
            ("Max Mock", "1983-12-22", "male"),
            ("Hospital EHR", "Pharmacy"),
        ),
        (
            "10479",
            "2026-12-09T15:30:00Z",
            0.79,
            ("Sam Proef", "1966-05-05", "female"),
            ("GP network", "Laboratory"),
        ),
    ]
    .into_iter()
    .map(
        |(number, created_at, score, (name, born, gender), (a, b))| {
            let summary = Summary {
                name: Some(name.to_owned()),
                birth_date: Some(born.to_owned()),
                gender: Some(gender.to_owned()),
            };
            CandidateRow {
                id: format!("0193f2b0-1a2b-7000-8000-0000000{number}"),
                a: Side {
                    domain: domain(a),
                    summary: summary.clone(),
                    death: None,
                },
                b: Side {
                    domain: domain(b),
                    summary,
                    death: None,
                },
                score,
                grade: Grade::Probable,
                status: Status::Open,
                changed: false,
                created_at: created_at.to_owned(),
                deferred_until: None,
            }
        },
    )
    .collect()
}

/// The invented person every person page shows.
const PERSON: &str = "0193f2a4-7c1e-7000-8000-000000000001";

/// The invented pair the queue and the compare page show.
const PAIR: &str = "0193f2b0-1a2b-7000-8000-000000010491";

/// The invented pair of twins that hold two national numbers.
const TWINS: &str = "0193f2b0-1a2b-7000-8000-000000010493";

/// A pair that waits because the two records may be of two children of one birth.
const NEWBORNS: &str = "0193f2b0-1a2b-7000-8000-000000010495";

/// A late record beside a child who had its name before.
const RENAMED: &str = "0193f2b0-1a2b-7000-8000-000000010497";

/// The same late record beside the twin who died.
const UNNAMED: &str = "0193f2b0-1a2b-7000-8000-000000010498";

/// A pair that closed by itself.
const WITHDRAWN: &str = "0193f2b0-1a2b-7000-8000-000000010496";

/// The invented person that holds two different numbers.
const TWO_NUMBERS: &str = "0193f2a4-7c1e-7000-8000-000000000002";

/// The invented deferred pair whose record changed.
const CHANGED: &str = "0193f2b0-1a2b-7000-8000-000000010494";

/// The invented merge the merges pages show.
const MERGE: &str = "0193f2a5-0000-7000-8000-00000000000b";

/// The operator API documents the audit trail, Matching, Settings and Help
/// read, as the wiremock server answers them.
#[expect(
    clippy::disallowed_types,
    reason = "the wiremock server's bodies are the wire seam of the screens"
)]
mod console;
mod domains;
/// The operator API documents the person pages read, as the wiremock server
/// answers them.
#[expect(
    clippy::disallowed_types,
    reason = "the wiremock server's bodies are the wire seam of the screens"
)]
mod fixtures;
#[expect(
    clippy::disallowed_types,
    reason = "the wiremock server's bodies are the wire seam of the screens"
)]
mod questions;
mod registry;

type Started = (
    Provider,
    MockServer,
    (
        app::config::Server,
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
    ferropix_testkit::served::guard(&pix).await;
    Mock::given(method("GET"))
        .and(path("/operator/overview"))
        .respond_with(ResponseTemplate::new(200).set_body_json(overview()))
        .mount(&pix)
        .await;
    registry::mount(&pix).await;
    console::mount(&pix).await;
    domains::mount(&pix).await?;
    fixtures::mount(&pix).await?;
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
         scopes = [\"openid\", \"__ferropix.admin\"]\n\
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
    let parts = (
        settings.server,
        settings.site,
        sign_in,
        Pix::new(&settings.pix)?,
    );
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
    let (_provider, _pix, (server, site, sign_in, pix)) = match runtime.block_on(start(ORIGIN)) {
        Ok(started) => started,
        Err(error) => {
            eprintln!("the fixtures could not start: {error}");
            return ExitCode::FAILURE;
        }
    };
    app::console::configure(server, site, sign_in, pix).run()
}
