// SPDX-FileCopyrightText: Cadasto B.V.
// SPDX-License-Identifier: BUSL-1.1

//! The sources pages over a `wiremock` FerroPIX server: the list and one
//! source read the server with the steward's token, and an id no
//! configuration could name answers `404` before the server is asked.

use ferropix_operator_api::configuration::{Origin, Setting};
use ferropix_operator_api::domain::Domains;
use ferropix_operator_api::patient::Channel;
use ferropix_operator_api::source::{Admission, Health, Source, SourcePage, Sources, Today};
use laravel::testing::MakesHttpRequests as _;
use wiremock::matchers::{header, method, path};
use wiremock::{Mock, ResponseTemplate};

use crate::support::{ACCESS, Console, SESSION_COOKIE};

fn source() -> Source {
    Source {
        id: String::from("EAST.ADT"),
        name: String::from("EAST|ADT"),
        channel: Channel::V2,
        admission: Admission::RegisteredSender {
            application: String::from("ADT"),
            facility: String::from("EAST"),
        },
        domains: vec![String::from("urn:oid:2.999.1.1")],
        last_activity: Some(String::from("2026-10-25T09:00:00Z")),
        messages_today: 4,
        rejected_today: Some(1),
        lag_seconds: Some(90),
        health: Health::Slow,
    }
}

#[tokio::test]
async fn the_sources_read_the_server_with_the_stewards_token() {
    let console = Console::start().await.expect("the console starts");
    let (session, _) = console.sign_in().await.expect("the steward signs in");
    Mock::given(method("GET"))
        .and(path("/operator/sources"))
        .and(header("authorization", format!("Bearer {ACCESS}").as_str()))
        .respond_with(ResponseTemplate::new(200).set_body_json(Sources {
            sources: vec![source()],
            file: Some(String::from("ferropix.toml")),
        }))
        .expect(1)
        .mount(&console.pix)
        .await;
    let page = console
        .app
        .get("/sources")
        .cookie(SESSION_COOKIE, &session)
        .await;
    page.assert_ok();
    page.assert_inertia()
        .component("Sources/Index")
        .has("sources");
}

#[tokio::test]
async fn one_source_reads_its_page() {
    let console = Console::start().await.expect("the console starts");
    let (session, _) = console.sign_in().await.expect("the steward signs in");
    Mock::given(method("GET"))
        .and(path("/operator/sources/EAST.ADT"))
        .and(header("authorization", format!("Bearer {ACCESS}").as_str()))
        .respond_with(ResponseTemplate::new(200).set_body_json(SourcePage {
            source: source(),
            today: Today {
                hours: Vec::new(),
                events: Vec::new(),
                usual_lag_seconds: Some(2),
                last_rejected: None,
                unknown_identifiers: Some(0),
            },
            admission: vec![Setting {
                key: String::from("hl7v2.senders"),
                value: String::from("EAST|ADT"),
                origin: Origin::File,
            }],
            messages: Vec::new(),
        }))
        .expect(1)
        .mount(&console.pix)
        .await;
    Mock::given(method("GET"))
        .and(path("/operator/domains"))
        .respond_with(ResponseTemplate::new(200).set_body_json(Domains {
            domains: Vec::new(),
            next: None,
        }))
        .expect(1)
        .mount(&console.pix)
        .await;
    let page = console
        .app
        .get("/sources/EAST.ADT")
        .cookie(SESSION_COOKIE, &session)
        .await;
    page.assert_ok();
    page.assert_inertia()
        .component("Sources/Show")
        .has("page")
        .has("domains");
}

#[tokio::test]
async fn an_unknown_source_answers_the_servers_not_found() {
    let console = Console::start().await.expect("the console starts");
    let (session, _) = console.sign_in().await.expect("the steward signs in");
    Mock::given(method("GET"))
        .and(path("/operator/sources/NOPE.ADT"))
        .respond_with(ResponseTemplate::new(404).set_body_raw(
            r#"{"type":"https://ferropix.eu/problems/not-found","title":"Not Found","status":404}"#,
            "application/problem+json",
        ))
        .mount(&console.pix)
        .await;
    let page = console
        .app
        .get("/sources/NOPE.ADT")
        .cookie(SESSION_COOKIE, &session)
        .await;
    page.assert_not_found();
}
