// SPDX-FileCopyrightText: Cadasto B.V.
// SPDX-License-Identifier: BUSL-1.1

//! An authorization server that does not answer when FerroPIX starts (#1299).
//!
//! FerroPIX starts, is not ready, admits nobody and names no token endpoint
//! until the issuer is read; an issuer that answers and breaks a rule is a
//! fault. No specification governs the start of a server: our own design.

#![expect(
    clippy::disallowed_types,
    reason = "the test's fixtures and wire assertions are JSON"
)]

use std::net::Ipv4Addr;
use std::sync::Arc;
use std::time::Duration;

use axum::Router;
use ferrohealth_health::document::State;
use ferrohealth_health::registry::{HealthIndicator as _, Outcome};
use ferropix_server::auth::late::AuthorizationServers;
use ferropix_server::auth::{Smart, SmartError};
use ferropix_server::config::settings::Settings;
use http::{Method, StatusCode};
use tokio::net::TcpSocket;
use wiremock::matchers;
use wiremock::{Mock, MockServer, ResponseTemplate};

use crate::auth::{EVERY_SCOPE, Issuer, application, bearer, send, settings};
use crate::support::Secrets;

const DISCOVERY: &str = "/fhir/.well-known/smart-configuration";
const DEPENDENCIES: &str = "/operator/dependencies";

/// The settings of a server that trusts the issuer `uri` alone.
async fn trusting(uri: &str, secrets: &Secrets) -> Settings {
    let mut settings = settings(&Issuer::start().await, secrets);
    for issuer in &mut settings.auth.resolved.issuers {
        issuer.issuer = String::from(uri);
    }
    settings
}

/// A loopback address nothing listens on, held so that no other test takes
/// it: a bound socket that never listens refuses every connection.
fn silent() -> (TcpSocket, String) {
    let socket = TcpSocket::new_v4().expect("a socket");
    socket
        .bind((Ipv4Addr::LOCALHOST, 0).into())
        .expect("a loopback port");
    let address = socket.local_addr().expect("an address");
    (socket, format!("http://{address}"))
}

/// What the readiness indicator says of `smart`.
async fn told(smart: &Arc<Smart>) -> Outcome {
    AuthorizationServers(Arc::clone(smart)).check().await
}

/// Waits until the indicator of `smart` satisfies `wanted`.
async fn until(smart: &Arc<Smart>, wanted: impl Fn(&Outcome) -> bool) -> Outcome {
    let settled = async {
        loop {
            let outcome = told(smart).await;
            if wanted(&outcome) {
                return outcome;
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
    };
    tokio::time::timeout(Duration::from_mins(1), settled)
        .await
        .expect("the issuer is asked again")
}

/// Asserts that `app` admits nobody and names no token endpoint.
async fn closed(app: &Router, token: &str) {
    let answer = send(app, Method::GET, DEPENDENCIES, Some(&bearer(token))).await;
    assert_eq!(StatusCode::SERVICE_UNAVAILABLE, answer.status);
    let anonymous = send(app, Method::GET, DEPENDENCIES, None).await;
    assert_eq!(StatusCode::UNAUTHORIZED, anonymous.status);
    let discovery = send(app, Method::GET, DISCOVERY, None).await;
    assert_eq!(StatusCode::SERVICE_UNAVAILABLE, discovery.status);
    let metadata = send(app, Method::GET, "/fhir/metadata", None).await;
    let security = &metadata.json()["rest"][0]["security"];
    assert_eq!("SMART-on-FHIR", security["service"][0]["coding"][0]["code"]);
    assert!(security["extension"].is_null(), "{security}");
}

#[tokio::test(flavor = "multi_thread")]
async fn an_issuer_that_comes_up_late_is_read_and_its_tokens_are_admitted() {
    let (socket, uri) = silent();
    let secrets = Secrets::new();
    let (app, smart, _spool) = application(trusting(&uri, &secrets).await).await;
    let outcome = told(&smart).await;
    assert_eq!(State::Down, outcome.state());
    let detail = outcome.detail().expect("a reason");
    assert!(detail.contains(&uri), "{detail}");
    assert!(detail.contains("does not answer yet"), "{detail}");

    let listener = socket.listen(128).expect("the issuer listens");
    let issuer = Issuer::start_on(listener.into_std().expect("the listener")).await;
    assert_eq!(uri, issuer.uri());
    let reading = smart.read_late().expect("an issuer is late");
    until(&smart, |outcome| outcome.state() == State::Up).await;
    reading
        .await
        .expect("the task ends once every issuer is read");

    let token = issuer.token("console", EVERY_SCOPE);
    let answer = send(&app, Method::GET, DEPENDENCIES, Some(&bearer(&token))).await;
    assert_eq!(StatusCode::OK, answer.status, "{}", answer.body);
    let endpoint = format!("{uri}/token");
    let discovery = send(&app, Method::GET, DISCOVERY, None).await;
    assert_eq!(StatusCode::OK, discovery.status);
    assert_eq!(
        serde_json::json!(endpoint),
        discovery.json()["token_endpoint"]
    );
    let metadata = send(&app, Method::GET, "/fhir/metadata", None).await;
    assert_eq!(
        serde_json::json!(endpoint),
        metadata.json()["rest"][0]["security"]["extension"][0]["extension"][0]["valueUri"]
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn an_issuer_that_never_answers_admits_nobody_and_opens_nothing() {
    let (_socket, uri) = silent();
    let secrets = Secrets::new();
    let (app, smart, _spool) = application(trusting(&uri, &secrets).await).await;
    // A token of this issuer's name, signed with another issuer's key.
    let token = crate::auth::signing_key().token(&uri, "console", EVERY_SCOPE);
    closed(&app, &token).await;
    let other = Issuer::start().await.token("console", EVERY_SCOPE);
    let untrusted = send(&app, Method::GET, DEPENDENCIES, Some(&bearer(&other))).await;
    assert_eq!(StatusCode::UNAUTHORIZED, untrusted.status);
    assert_eq!(State::Down, told(&smart).await.state());
}

/// Answers `body` with `status` where the metadata of `server` is read.
async fn metadata(server: &MockServer, status: u16, body: serde_json::Value) {
    Mock::given(matchers::method("GET"))
        .respond_with(ResponseTemplate::new(status).set_body_json(body))
        .mount(server)
        .await;
}

#[tokio::test(flavor = "multi_thread")]
async fn only_an_issuer_that_is_not_up_yet_is_waited_for() {
    let secrets = Secrets::new();
    for (status, starts) in [
        (503, true),
        (502, true),
        (429, true),
        (404, false),
        (200, false),
    ] {
        let server = MockServer::start().await;
        let another = serde_json::json!({ "issuer": "https://another.example.org" });
        metadata(&server, status, another).await;
        let settings = trusting(&server.uri(), &secrets).await;
        let started = Box::pin(Smart::discover(settings.auth, &settings.domains)).await;
        assert_eq!(starts, started.is_ok(), "{status}: {started:?}");
        if let Err(refused) = started {
            assert!(matches!(refused, SmartError::Issuer { .. }), "{refused:?}");
        }
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn an_issuer_that_is_no_url_refuses_the_start() {
    let secrets = Secrets::new();
    let settings = trusting("no url", &secrets).await;
    let refused = Box::pin(Smart::discover(settings.auth, &settings.domains))
        .await
        .expect_err("the setting is wrong");
    assert!(matches!(refused, SmartError::Issuer { .. }), "{refused:?}");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_late_issuer_that_breaks_a_rule_is_told_as_a_fault_and_never_trusted() {
    let server = MockServer::start().await;
    metadata(&server, 503, serde_json::json!({})).await;
    let uri = server.uri();
    let secrets = Secrets::new();
    let (app, smart, _spool) = application(trusting(&uri, &secrets).await).await;
    server.reset().await;
    let another = serde_json::json!({ "issuer": "https://another.example.org" });
    metadata(&server, 200, another).await;
    let reading = smart.read_late().expect("an issuer is late");
    let outcome = until(&smart, |outcome| {
        outcome
            .detail()
            .is_some_and(|detail| detail.contains("answers and cannot be used"))
    })
    .await;
    assert_eq!(State::Down, outcome.state());
    let token = crate::auth::signing_key().token(&uri, "console", EVERY_SCOPE);
    closed(&app, &token).await;
    reading.abort();
}
