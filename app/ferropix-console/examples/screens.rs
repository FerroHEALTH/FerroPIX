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
use ferropix_operator_api::overview::{
    Backlog, DayCount, HourFeeds, HttpListener, Listeners, Merges, MllpListener,
    NotificationChannel, Overview, Queue, QueueEntry,
};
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
        sources_fed_today: 5,
        sources: 5,
        v2_refused_today: 23,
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

/// The invented person every person page shows.
const PERSON: &str = "0193f2a4-7c1e-7000-8000-000000000001";

/// The operator API documents the person pages read, as the wiremock server
/// answers them.
#[expect(
    clippy::disallowed_types,
    reason = "the wiremock server's bodies are the wire seam of the screens"
)]
mod fixtures {
    use serde_json::json;

    use super::PERSON;

    fn domain(id: &str, system: &str, name: &str, kind: &str) -> serde_json::Value {
        json!({ "id": id, "system": system, "name": name, "kind": kind })
    }

    pub(super) fn domains() -> serde_json::Value {
        let row = |id: &str, system: &str, name: &str, kind: &str, records: u64| {
            json!({
                "id": id, "system": system, "name": name, "kind": kind, "identifier_type": "MR",
                "sensitive": kind == "authoritative", "source_client_id": "hospital-ehr",
                "created_at": "2025-02-04T09:00:00Z", "records": records, "last_fed": "2026-12-18T12:59:00Z"
            })
        };
        json!({ "domains": [
        row("d-bsn", "urn:oid:2.999.10.0", "National ID (BSN)", "authoritative", 391_204),
        row("d-ehr", "urn:oid:2.999.10.1", "Hospital EHR", "local", 402_877),
        row("d-gp", "urn:oid:2.999.10.2", "GP network", "local", 188_310),
        row("d-lab", "urn:oid:2.999.10.3", "Laboratory", "local", 256_019),
    ] })
    }

    pub(super) fn persons() -> serde_json::Value {
        let names = [
            ("Jordan Sample", "1980-01-01", "female", "active"),
            ("Eva Specimen", "1939-04-11", "female", "active"),
            ("Tim Dummy", "2012-10-03", "male", "merged"),
            ("Max Mock", "1983-12-22", "male", "active"),
            ("Sam Proef", "1966-05-05", "female", "inactive"),
        ];
        let rows: Vec<serde_json::Value> = names
            .iter()
            .enumerate()
            .map(|(n, (name, born, gender, state))| {
                json!({
                    "id": format!("0193f2a4-7c1e-7000-8000-00000000000{}", n + 1),
                    "state": state,
                    "summary": { "name": name, "birth_date": born, "gender": gender },
                    "records": if *state == "inactive" { 0 } else { 1 + n % 3 },
                    "domains": if *state == "inactive" { vec![] } else {
                        vec![domain("d-ehr", "urn:oid:2.999.10.1", "Hospital EHR", "local"),
                             domain("d-lab", "urn:oid:2.999.10.3", "Laboratory", "local")]
                    },
                    "changed_at": format!("2026-12-18T1{n}:02:00Z"),
                })
            })
            .collect();
        json!({ "total": 482_113, "offset": 0, "next": 25, "rows": rows })
    }

    pub(super) fn person() -> serde_json::Value {
        let ehr = domain("d-ehr", "urn:oid:2.999.10.1", "Hospital EHR", "local");
        let gp = domain("d-gp", "urn:oid:2.999.10.2", "GP network", "local");
        let lab = domain("d-lab", "urn:oid:2.999.10.3", "Laboratory", "local");
        let bsn = domain(
            "d-bsn",
            "urn:oid:2.999.10.0",
            "National ID (BSN)",
            "authoritative",
        );
        let demographics = |given: &str, phone: &str| {
            json!({
                "names": [{ "family": "Sample", "given": [given] }],
                "birth_date": "1980-01-01", "gender": "female",
                "addresses": [{ "postal_code": "1000 AA" }],
                "telecom": [{ "system": "phone", "value": phone }]
            })
        };
        json!({
            "id": PERSON, "status": "active", "created_at": "2025-01-14T09:00:00Z",
            "leading": demographics("Jordan A.", "+31 6 0000 0001"),
            "identifiers": [
                { "handle": { "record": "r-ehr" }, "domain": ehr, "masked": "••••••471", "state": "active",
                  "last_fed": "2026-12-18T08:02:00Z", "link": { "kind": "feed", "made_by": "hospital-ehr", "made_at": "2025-01-14T09:00:00Z" } },
                { "handle": { "carried": "c-bsn" }, "domain": bsn, "masked": "••••••123", "state": "active",
                  "last_fed": "2026-12-18T08:02:00Z" },
                { "handle": { "record": "r-gp" }, "domain": gp, "masked": "••••••218", "state": "active",
                  "last_fed": "2026-12-17T10:00:00Z", "link": { "kind": "merge", "made_by": "Ava Steward", "made_at": "2026-12-16T10:12:00Z" } },
                { "handle": { "record": "r-lab" }, "domain": lab, "masked": "••••••804", "state": "active",
                  "last_fed": "2026-12-02T08:40:00Z", "link": { "kind": "probabilistic", "made_by": "ferropix", "made_at": "2026-12-02T08:40:00Z" } }
            ],
            "records": [
                { "id": "r-ehr", "domain": ehr, "version": 4, "received_at": "2026-12-18T08:02:00Z", "channel": "fhir", "state": "active",
                  "demographics": demographics("Jordan A.", "+31 6 0000 0001") },
                { "id": "r-gp", "domain": gp, "version": 2, "received_at": "2026-12-17T10:00:00Z", "channel": "v2", "state": "active",
                  "demographics": demographics("Jordan", "+31 6 0000 0009") },
                { "id": "r-lab", "domain": lab, "version": 1, "received_at": "2026-12-02T08:40:00Z", "channel": "v2", "state": "active",
                  "demographics": { "names": [{ "family": "Sample", "given": ["Jordan A."] }], "birth_date": "1980-01-01", "gender": "female" } }
            ],
            "history": [
                { "at": "2026-12-18T12:58:00Z", "actor": "Sam Example", "event": { "action": { "kind": "view" } } },
                { "at": "2026-12-16T10:12:00Z", "actor": "Ava Steward", "reason": "Same patient, confirmed by the ward",
                  "event": { "merged": { "merge": "0193f2a5-0000-7000-8000-00000000000b", "survivor": PERSON, "merged": "0193f2a3-d740-7000-8000-000000000009" } } },
                { "at": "2026-12-12T09:30:00Z", "actor": "hospital-ehr", "event": { "version": { "record": "r-ehr", "version": 4, "channel": "fhir" } } },
                { "at": "2026-12-02T08:40:00Z", "event": { "linked": { "record": "r-lab", "kind": "probabilistic" } } }
            ],
            "history_truncated": false,
            "pseudonyms": [
                { "domain": "p-research", "namespace": "urn:oid:2.999.40.1", "name": "Research cohort A", "masked": "••••••7f2" },
                { "domain": "p-quality", "namespace": "urn:oid:2.999.40.2", "name": "Quality registry", "masked": "••••••c91" },
                { "domain": "p-region", "namespace": "urn:oid:2.999.40.3", "name": "Regional exchange" }
            ]
        })
    }

    pub(super) fn results() -> serde_json::Value {
        let ehr = domain("d-ehr", "urn:oid:2.999.10.1", "Hospital EHR", "local");
        let hit = |n: u8, given: &str, family: &str, born: &str, score: f64, grade: &str| {
            json!({
                "id": format!("0193f2a4-7c1e-7000-8000-00000000000{n}"), "status": "active",
                "leading": { "names": [{ "family": family, "given": [given] }], "birth_date": born, "gender": "female" },
                "identifiers": [{ "domain": ehr, "masked": format!("••••••4{n}1") }],
                "score": score, "grade": grade
            })
        };
        json!({ "total": 3, "offset": 0, "persons": [
        hit(1, "Jordan", "Sample", "1980-01-01", 0.99, "certain"),
        hit(2, "Jordan", "Sample", "1980-01-01", 0.93, "probable"),
        hit(3, "Jorinde", "Sample", "1981-01-01", 0.64, "possible"),
    ] })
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
    for (verb, at, body) in [
        (
            "GET",
            String::from("/operator/domains"),
            fixtures::domains(),
        ),
        (
            "GET",
            String::from("/operator/persons"),
            fixtures::persons(),
        ),
        (
            "POST",
            String::from("/operator/persons/filter"),
            fixtures::persons(),
        ),
        (
            "GET",
            format!("/operator/persons/{PERSON}"),
            fixtures::person(),
        ),
        (
            "POST",
            String::from("/operator/search/demographics"),
            fixtures::results(),
        ),
        (
            "POST",
            String::from("/operator/search/identifier"),
            fixtures::results(),
        ),
    ] {
        Mock::given(method(verb))
            .and(path(at))
            .respond_with(ResponseTemplate::new(200).set_body_json(body))
            .mount(&pix)
            .await;
    }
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
