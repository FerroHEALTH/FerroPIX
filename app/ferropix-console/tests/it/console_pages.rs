// SPDX-FileCopyrightText: Cadasto B.V.
// SPDX-License-Identifier: BUSL-1.1

//! The audit trail, Matching, Settings, Help, Preferences and the command
//! menu's person search over a `wiremock` FerroPIX server: each reads the
//! server with the steward's token, a refusal answers its status and never
//! an empty page, and a filter the console cannot read is refused before
//! the server is asked.
#![expect(
    clippy::disallowed_types,
    reason = "the wiremock bodies, the forms and the matchers are the wire seam these tests check"
)]

use std::error::Error;

use ferropix_operator_api::actions::{
    Action, ActionFilter, Actions, By, EXPORT_LIMIT, EXPORT_NEXT,
};
use ferropix_operator_api::configuration::{Configuration, Origin, Section, Setting};
use ferropix_operator_api::matching::{FieldWeights, Matching, Origins};
use ferropix_operator_api::persons::Persons;
use ferropix_testkit::problem::refusal;
use http::StatusCode;
use laravel::testing::MakesHttpRequests as _;
use serde_json::json;
use wiremock::matchers::{body_partial_json, header, method, path, query_param};
use wiremock::{Mock, ResponseTemplate};

use crate::support::{ACCESS, Console, SESSION_COOKIE};

/// A person id FerroPIX minted, invented for these cases.
const PERSON: &str = "0193f2a4-7c1e-7000-8000-000000000001";

fn action() -> Action {
    Action {
        id: String::from("0193f2b1-0000-7000-8000-000000000009"),
        kind: String::from("link"),
        actor: String::from("steward-1"),
        by: By::Person,
        at: String::from("2026-12-18T09:00:00.000000Z"),
        person: Some(String::from(PERSON)),
        second_person: None,
        record: None,
        candidate: None,
        merge: None,
        domain: None,
        pseudonym_domain: None,
        reason: Some(String::from("same person")),
        request_id: Some(String::from("0193f2b1-0000-7000-8000-00000000000a")),
    }
}

#[tokio::test]
async fn a_posted_person_filter_reads_its_page_by_offset_and_is_not_drawn_back() {
    let console = Console::start().await.expect("the console starts");
    let (session, _) = console.sign_in().await.expect("the steward signs in");
    Mock::given(method("GET"))
        .and(path("/operator/actions"))
        .and(header("authorization", format!("Bearer {ACCESS}").as_str()))
        .and(query_param("offset", "50"))
        .and(query_param("limit", "25"))
        .and(query_param("kind", "link"))
        .and(query_param("person", PERSON))
        .and(query_param("from", "2026-12-01T00:00:00Z"))
        .and(query_param("to", "2026-12-19T00:00:00Z"))
        .respond_with(ResponseTemplate::new(200).set_body_json(Actions {
            actions: vec![action()],
            total: 51,
        }))
        .expect(1)
        .mount(&console.pix)
        .await;
    let page = console
        .app
        .post("/audit")
        .form(json!({
            "kind": "link", "person": PERSON, "from": "2026-12-01", "to": "2026-12-18", "page": "3",
        }))
        .cookie(SESSION_COOKIE, &session)
        .await;
    page.assert_ok();
    page.assert_inertia()
        .component("Audit")
        .has("actions")
        .equals("filters.page", 3)
        .equals("filters.size", 25)
        .equals("filtered", true)
        .missing("filters.person");
}

#[tokio::test]
async fn a_day_of_the_trail_is_a_day_where_the_steward_reads_it() {
    let console = Console::start().await.expect("the console starts");
    let (session, _) = console.sign_in().await.expect("the steward signs in");
    // An action at 00:30 on 18 December in Amsterdam is at 23:30 UTC the day before.
    Mock::given(method("GET"))
        .and(path("/operator/actions"))
        .and(query_param("from", "2026-12-17T23:00:00Z"))
        .and(query_param("to", "2026-12-18T23:00:00Z"))
        .respond_with(ResponseTemplate::new(200).set_body_json(Actions {
            actions: vec![action()],
            total: 1,
        }))
        .expect(2)
        .mount(&console.pix)
        .await;
    Mock::given(method("POST"))
        .and(path("/operator/actions/export"))
        .and(body_partial_json(json!({
            "from": "2026-12-17T23:00:00Z", "to": "2026-12-18T23:00:00Z",
        })))
        .respond_with(ResponseTemplate::new(200).set_body_string("id,kind\r\n"))
        .expect(1)
        .mount(&console.pix)
        .await;
    // The page names the browser's zone, which the server does not know.
    let page = console
        .app
        .get("/audit?from=2026-12-18&to=2026-12-18&zone=Europe/Amsterdam")
        .cookie(SESSION_COOKIE, &session)
        .await;
    page.assert_ok();
    page.assert_inertia()
        .equals("filters.zone", "Europe/Amsterdam");
    console
        .app
        .post("/audit/export")
        .form(json!({ "from": "2026-12-18", "to": "2026-12-18", "zone": "Europe/Amsterdam" }))
        .cookie(SESSION_COOKIE, &session)
        .await
        .assert_ok();
    // A chosen zone is the one the times are shown in, whatever an address names.
    let saved = console
        .app
        .put("/preferences")
        .json(json!({
            "language": "en", "density": "compact", "dateFormat": "iso",
            "timeZone": "Europe/Amsterdam", "singleKeyShortcuts": true, "revealSeconds": 30,
        }))
        .cookie(SESSION_COOKIE, &session)
        .await;
    console
        .app
        .get("/audit?from=2026-12-18&to=2026-12-18&zone=America/New_York")
        .with_cookies_from(&saved)
        .cookie(SESSION_COOKIE, &session)
        .await
        .assert_ok();
}

#[tokio::test]
async fn a_trail_filter_the_console_cannot_read_answers_422_and_asks_nothing() {
    let console = Console::start().await.expect("the console starts");
    let (session, _) = console.sign_in().await.expect("the steward signs in");
    Mock::given(method("GET"))
        .respond_with(ResponseTemplate::new(200))
        .expect(0)
        .mount(&console.pix)
        .await;
    console
        .app
        .post("/audit")
        .form(json!({ "person": "not-an-id" }))
        .cookie(SESSION_COOKIE, &session)
        .await
        .assert_status(422);
    for address in [
        "/audit?from=18-12-2026",
        "/audit?size=30",
        "/audit?zone=Mars/Olympus",
    ] {
        console
            .app
            .get(address)
            .cookie(SESSION_COOKIE, &session)
            .await
            .assert_status(422);
    }
}

#[tokio::test]
async fn a_refused_trail_answers_the_servers_status() {
    let console = Console::start().await.expect("the console starts");
    let (session, _) = console.sign_in().await.expect("the steward signs in");
    Mock::given(method("GET"))
        .and(path("/operator/actions"))
        .respond_with(refusal("not-permitted").expect("a type the server has"))
        .mount(&console.pix)
        .await;
    console
        .app
        .get("/audit")
        .cookie(SESSION_COOKIE, &session)
        .await
        .assert_status(403);
}

#[tokio::test]
async fn an_export_posts_the_filter_and_answers_the_csv_as_an_attachment() {
    let console = Console::start().await.expect("the console starts");
    let (session, _) = console.sign_in().await.expect("the steward signs in");
    Mock::given(method("POST"))
        .and(path("/operator/actions/export"))
        .and(header("authorization", format!("Bearer {ACCESS}").as_str()))
        .and(body_partial_json(json!({ "actor": "steward-1" })))
        .respond_with(
            ResponseTemplate::new(200)
                .insert_header("content-type", "text/csv")
                .set_body_string("id,kind,actor,at,person,reason,request\n"),
        )
        .expect(1)
        .mount(&console.pix)
        .await;
    let export = console
        .app
        .post("/audit/export")
        .form(json!({ "actor": " steward-1 " }))
        .cookie(SESSION_COOKIE, &session)
        .await;
    export.assert_ok();
    assert_eq!(Some("no-store"), export.header("cache-control"));
    export.assert_download("ferropix-actions.csv");
    assert!(export.text().starts_with("id,kind,actor"));
}

/// Mounts the part of the export asked for with `before`, answering `rows`
/// and naming `next` when more follow.
async fn part(console: &Console, before: Option<&str>, rows: &str, next: Option<&str>) {
    let answer = ResponseTemplate::new(200)
        .set_body_string(format!("id,kind,actor,at,person,reason,request\r\n{rows}"));
    let answer = match next {
        Some(id) => answer.insert_header(EXPORT_NEXT, id),
        None => answer,
    };
    let before = before.map(str::to_owned);
    Mock::given(method("POST"))
        .and(path("/operator/actions/export"))
        .and(move |request: &wiremock::Request| {
            request
                .body_json::<ActionFilter>()
                .is_ok_and(|filter| filter.before == before && filter.limit.is_none())
        })
        .respond_with(answer)
        .expect(1)
        .mount(&console.pix)
        .await;
}

#[tokio::test]
async fn an_export_past_the_servers_limit_holds_every_action_under_one_header() {
    let console = Console::start().await.expect("the console starts");
    let (session, _) = console.sign_in().await.expect("the steward signs in");
    let full = (0..EXPORT_LIMIT)
        .map(|row| format!("a-{row},view,steward-1,,,,\r\n"))
        .collect::<Vec<_>>()
        .concat();
    let last = format!("a-{}", EXPORT_LIMIT - 1);
    part(&console, None, &full, Some(&last)).await;
    part(&console, Some(&last), "a-rest,view,steward-1,,,,\r\n", None).await;
    let export = console
        .app
        .post("/audit/export")
        .form(json!({}))
        .cookie(SESSION_COOKIE, &session)
        .await;
    export.assert_ok();
    let text = export.text();
    let rows: Vec<&str> = text.lines().collect();
    assert_eq!(usize::try_from(EXPORT_LIMIT + 2).ok(), Some(rows.len()));
    assert_eq!(
        1,
        rows.iter().filter(|row| row.starts_with("id,")).count(),
        "one header row"
    );
    assert!(rows.last().is_some_and(|row| row.starts_with("a-rest,")));
}

#[tokio::test]
async fn an_export_whose_later_part_fails_is_no_file() {
    let console = Console::start().await.expect("the console starts");
    let (session, _) = console.sign_in().await.expect("the steward signs in");
    part(&console, None, "a-1,view,steward-1,,,,\r\n", Some("a-1")).await;
    Mock::given(method("POST"))
        .and(path("/operator/actions/export"))
        .and(body_partial_json(json!({ "before": "a-1" })))
        .respond_with(ResponseTemplate::new(500))
        .expect(1)
        .mount(&console.pix)
        .await;
    console
        .app
        .post("/audit/export")
        .form(json!({}))
        .cookie(SESSION_COOKIE, &session)
        .await
        .assert_status(503);
}

#[tokio::test]
async fn matching_and_settings_read_their_documents() {
    let console = Console::start().await.expect("the console starts");
    let (session, _) = console.sign_in().await.expect("the steward signs in");
    Mock::given(method("GET"))
        .and(path("/operator/matching"))
        .respond_with(ResponseTemplate::new(200).set_body_json(Matching {
            link_at: 0.95,
            review_at: 0.8,
            possible_at: 0.6,
            auto_link: true,
            origins: Origins {
                link_at: Origin::File,
                review_at: Origin::File,
                possible_at: Origin::Default,
                auto_link: Origin::Default,
                blocking_keys: Origin::Default,
            },
            blocking_keys: Vec::new(),
            fields: vec![FieldWeights {
                field: String::from("gender"),
                comparator: String::from("exact"),
                m: 0.9,
                u: 0.4,
                agree: 1.17,
                disagree: -2.58,
                partial: None,
                origin: Origin::Default,
            }],
        }))
        .expect(1)
        .mount(&console.pix)
        .await;
    Mock::given(method("GET"))
        .and(path("/operator/configuration"))
        .respond_with(ResponseTemplate::new(200).set_body_json(Configuration {
            file: Some(String::from("ferropix.toml")),
            sections: vec![Section {
                table: Some(String::from("server")),
                settings: vec![Setting {
                    key: String::from("server.listen"),
                    value: String::from("\"0.0.0.0:8080\""),
                    origin: Origin::File,
                }],
            }],
        }))
        .expect(1)
        .mount(&console.pix)
        .await;
    for (address, component, prop) in [
        ("/matching", "Matching", "matching"),
        ("/settings", "Settings", "configuration"),
    ] {
        let page = console
            .app
            .get(address)
            .cookie(SESSION_COOKIE, &session)
            .await;
        page.assert_ok();
        page.assert_inertia().component(component).has(prop);
    }
}

#[tokio::test]
async fn a_refused_settings_read_answers_503_for_a_failing_server() {
    let console = Console::start().await.expect("the console starts");
    let (session, _) = console.sign_in().await.expect("the steward signs in");
    Mock::given(method("GET"))
        .and(path("/operator/configuration"))
        .respond_with(ResponseTemplate::new(500))
        .mount(&console.pix)
        .await;
    console
        .app
        .get("/settings")
        .cookie(SESSION_COOKIE, &session)
        .await
        .assert_status(503);
}

/// The dependencies document the server answers, every value invented.
fn dependencies() -> serde_json::Value {
    json!({
        "server": {
            "version": "0.0.64",
            "commit": "a41c7e2",
            "started_at": "2026-12-18T06:12:00Z",
        },
        "readiness": {
            "state": "up",
            "phase": "serving",
            "indicators": [{ "name": "store", "state": "up" }],
        },
        "upstreams": [],
    })
}

#[tokio::test]
async fn help_shows_a_refused_capability_statement_as_a_failure() {
    let console = Console::start().await.expect("the console starts");
    let (session, _) = console.sign_in().await.expect("the steward signs in");
    Mock::given(method("GET"))
        .and(path("/operator/dependencies"))
        .respond_with(ResponseTemplate::new(200).set_body_json(dependencies()))
        .expect(1)
        .mount(&console.pix)
        .await;
    Mock::given(method("GET"))
        .and(path("/fhir/metadata"))
        .respond_with(ResponseTemplate::new(500))
        .expect(1)
        .mount(&console.pix)
        .await;
    let page = console
        .app
        .get("/help")
        .cookie(SESSION_COOKIE, &session)
        .await;
    page.assert_ok();
    page.assert_inertia()
        .component("Help")
        .has("dependencies")
        .equals("capability.state", "failed")
        .equals("capability.status", 503);
}

#[tokio::test]
async fn help_fails_with_the_servers_dependencies() {
    let console = Console::start().await.expect("the console starts");
    let (session, _) = console.sign_in().await.expect("the steward signs in");
    Mock::given(method("GET"))
        .and(path("/operator/dependencies"))
        .respond_with(refusal("not-permitted").expect("a type the server has"))
        .mount(&console.pix)
        .await;
    Mock::given(method("GET"))
        .and(path("/fhir/metadata"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "resourceType": "CapabilityStatement",
        })))
        .mount(&console.pix)
        .await;
    console
        .app
        .get("/help")
        .cookie(SESSION_COOKIE, &session)
        .await
        .assert_status(403);
}

#[tokio::test]
async fn saved_preferences_are_shared_with_every_page() {
    let console = Console::start().await.expect("the console starts");
    let (session, _) = console.sign_in().await.expect("the steward signs in");
    let saved = console
        .app
        .put("/preferences")
        .json(json!({
            "language": "nl",
            "density": "compact",
            "dateFormat": "iso",
            "timeZone": "Europe/Amsterdam",
            "singleKeyShortcuts": false,
            "revealSeconds": 30,
        }))
        .cookie(SESSION_COOKIE, &session)
        .await;
    saved.assert_status(303);
    assert!(
        saved.cookie(app::preferences::COOKIE).is_some(),
        "the choices are kept in their cookie"
    );
    let page = console
        .app
        .get("/preferences")
        .with_cookies_from(&saved)
        .cookie(SESSION_COOKIE, &session)
        .await;
    page.assert_ok();
    page.assert_inertia()
        .component("Preferences")
        .equals("locale", "nl")
        .equals("preferences.density", "compact")
        .equals("preferences.dateFormat", "iso")
        .equals("preferences.timeZone", "Europe/Amsterdam")
        .equals("preferences.singleKeyShortcuts", false)
        .equals("preferences.revealSeconds", 30);
}

#[tokio::test]
async fn a_choice_the_console_does_not_offer_is_refused() {
    let console = Console::start().await.expect("the console starts");
    let (session, _) = console.sign_in().await.expect("the steward signs in");
    for (field, value) in [
        ("revealSeconds", json!(60)),
        ("timeZone", json!("Mars/Olympus")),
        ("density", json!("cosy")),
        ("language", json!("fr")),
    ] {
        let mut chosen = json!({
            "language": "en",
            "density": "comfortable",
            "dateFormat": "medium",
            "timeZone": null,
            "singleKeyShortcuts": true,
            "revealSeconds": 15,
        });
        chosen[field] = value;
        let refused = console
            .app
            .put("/preferences")
            .json(chosen)
            .cookie(SESSION_COOKIE, &session)
            .await;
        assert_ne!(
            StatusCode::SEE_OTHER,
            refused.status(),
            "{field} takes no value the console does not offer"
        );
        assert!(
            refused.cookie(app::preferences::COOKIE).is_none(),
            "a refused {field} keeps no cookie"
        );
    }
}

#[tokio::test]
async fn the_command_menu_finds_persons_by_the_typed_text() {
    let console = Console::start().await.expect("the console starts");
    let (session, _) = console.sign_in().await.expect("the steward signs in");
    Mock::given(method("POST"))
        .and(path("/operator/persons/filter"))
        .and(header("authorization", format!("Bearer {ACCESS}").as_str()))
        .and(body_partial_json(
            json!({ "text": "jor", "offset": 0, "limit": 5 }),
        ))
        .respond_with(ResponseTemplate::new(200).set_body_json(Persons {
            total: 0,
            offset: 0,
            next: None,
            rows: Vec::new(),
        }))
        .expect(1)
        .mount(&console.pix)
        .await;
    let found = console
        .app
        .post("/commands/persons")
        .form(json!({ "text": " jor " }))
        .cookie(SESSION_COOKIE, &session)
        .await;
    found.assert_ok();
    assert_eq!(Some("no-store"), found.header("cache-control"));
    assert_eq!(json!([]), found.json());
}

#[tokio::test]
async fn a_blank_command_search_is_refused_and_asks_nothing() {
    let console = Console::start().await.expect("the console starts");
    let (session, _) = console.sign_in().await.expect("the steward signs in");
    Mock::given(method("POST"))
        .respond_with(ResponseTemplate::new(200))
        .expect(0)
        .mount(&console.pix)
        .await;
    let found = console
        .app
        .post("/commands/persons")
        .form(json!({ "text": "  " }))
        .header("accept", "application/json")
        .cookie(SESSION_COOKIE, &session)
        .await;
    found.assert_status(422);
}

#[tokio::test]
async fn a_refused_form_goes_back_to_the_page_the_script_names() {
    let console = Console::start().await.expect("the console starts");
    let (session, _) = console.sign_in().await.expect("the steward signs in");
    let refused = console
        .app
        .put("/preferences")
        .header("x-inertia", "true")
        .header("console-page", "/preferences")
        .cookie(SESSION_COOKIE, &session)
        .form([
            ("language", "en"),
            ("density", "invented"),
            ("dateFormat", "medium"),
            ("singleKeyShortcuts", "true"),
            ("revealSeconds", "15"),
        ])
        .await;
    refused.assert_redirect_to("/preferences");
}

/// The page a browser names as the one a form came from.
const PAGE: (&str, &str) = ("referer", "https://console.example.org/preferences");

/// Where a refused form lands: sent from `peer` over plain `http` with the
/// headers of a proxy that ends TLS and `name`, to a console that trusts
/// `10.0.0.0/8`.
async fn refused_form_from(
    peer: [u8; 4],
    (name, value): (&str, &str),
) -> Result<String, Box<dyn Error>> {
    let console = Console::start_with("[server]\ntrusted_proxies = [\"10.0.0.0/8\"]\n").await?;
    let (session, _) = console.sign_in().await?;
    let answer = console
        .app
        .put("http://console.example.org/preferences")
        .with_ip(peer)
        .header("x-forwarded-proto", "https")
        .header("x-forwarded-for", "203.0.113.7")
        .header("sec-fetch-site", "same-origin")
        .header("x-inertia", "true")
        .header(name, value)
        .cookie(SESSION_COOKIE, &session)
        .form(json!({
            "language": "en",
            "density": "invented",
            "dateFormat": "medium",
            "singleKeyShortcuts": "true",
            "revealSeconds": "15",
        }))
        .await;
    answer.assert_status(303);
    Ok(answer.header("location").ok_or("a location")?.to_owned())
}

#[tokio::test]
async fn a_refused_form_behind_a_trusted_proxy_goes_back_to_its_page_over_https() {
    assert_eq!(
        "https://console.example.org/preferences",
        refused_form_from([10, 0, 0, 5], PAGE)
            .await
            .expect("the form is refused")
    );
}

// NOTE: laravel-rust 0.6 middleware.md, "Trusting proxies": a proxy may pass a client's
// `X-Forwarded-Host` along, and a redirect with no page to go back to is built from the host.
#[tokio::test]
async fn a_forged_forwarded_host_reaches_no_redirect() {
    assert_eq!(
        "https://console.example.org/",
        refused_form_from([10, 0, 0, 5], ("x-forwarded-host", "evil.example.org"))
            .await
            .expect("the form is refused")
    );
}

// NOTE: RFC 7239 §8.1: a forwarded header anybody can send says nothing about the browser.
#[tokio::test]
async fn the_forwarded_headers_of_any_other_sender_are_ignored() {
    let back = refused_form_from([192, 0, 2, 9], PAGE)
        .await
        .expect("the form is refused");
    assert!(
        back.starts_with("http://console.example.org/"),
        "the console takes the request as it came, over http: {back}"
    );
}
