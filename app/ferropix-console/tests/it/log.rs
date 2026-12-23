// SPDX-FileCopyrightText: Cadasto B.V.
// SPDX-License-Identifier: BUSL-1.1

//! The console's log names the route's template and never the path, the
//! query or an id in either, whatever the answer and whatever the filter.

use std::io;
use std::sync::{Arc, Mutex, PoisonError};

use ferrohealth_telemetry::telemetry::{Console as Terminal, Service, Telemetry};
use ferropix_operator_api::domain::Domains;
use ferropix_testkit::problem::refusal;
use http::StatusCode;
use laravel::config::logging::Logging;
use laravel::testing::MakesHttpRequests as _;
use tracing_subscriber::layer::SubscriberExt as _;
use wiremock::matchers::{method, path};
use wiremock::{Mock, ResponseTemplate};

use crate::support::{Console, SESSION_COOKIE};

/// The id every request names, invented.
const NAMED: &str = "Qz7-named-in-the-path";

/// A person's id as FerroPIX mints it, invented.
const PERSON: &str = "0193f2a4-7c1e-7000-8000-0000000000a7";

/// What the log wrote.
#[derive(Clone, Default)]
struct Lines(Arc<Mutex<Vec<u8>>>);

impl Lines {
    fn text(&self) -> String {
        let written = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        String::from_utf8_lossy(&written).into_owned()
    }
}

impl io::Write for Lines {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        self.0
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .extend_from_slice(bytes);
        Ok(bytes.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

/// The log at `level` in `format`, written to the lines it returns, for as
/// long as the guard lives.
fn log(format: &str, level: &str) -> (Lines, tracing::subscriber::DefaultGuard) {
    let logging: Logging = laravel::Application::configure()
        .for_testing(env!("CARGO_MANIFEST_DIR"))
        .with_envs([("LOG_FORMAT", format), ("LOG_LEVEL", level)])
        .create()
        .config()
        .logging
        .clone();
    let section = app::log::section(&logging).expect("the level is a filter");
    let lines = Lines::default();
    let written = lines.clone();
    let layers = Telemetry::new(&section, Service::new("console", "0.0.0"))
        .expect("the log builds")
        .layers(&section, &Terminal::new(false, None), move || {
            written.clone()
        })
        .expect("the layers build");
    let subscriber = tracing_subscriber::registry().with(layers.layers);
    (lines, tracing::subscriber::set_default(subscriber))
}

#[tokio::test]
async fn no_line_names_a_path_a_query_or_an_id_in_either() {
    for format in ["json", "text"] {
        let console = Console::start().await.expect("the console starts");
        let (session, _) = console.sign_in().await.expect("the steward signs in");
        Mock::given(method("GET"))
            .and(path("/operator/domains"))
            .respond_with(ResponseTemplate::new(200).set_body_json(Domains {
                domains: Vec::new(),
                next: None,
            }))
            .mount(&console.pix)
            .await;
        Mock::given(method("GET"))
            .and(path(format!("/operator/persons/{PERSON}")))
            .respond_with(refusal("not-permitted").expect("a type the server has"))
            .mount(&console.pix)
            .await;
        Mock::given(method("GET"))
            .and(path(format!("/operator/sources/{NAMED}")))
            .respond_with(refusal("store-unavailable").expect("a type the server has"))
            .mount(&console.pix)
            .await;
        let (lines, _logging) = log(format, "trace");
        for (asked, status) in [
            (format!("/domains?q={NAMED}"), StatusCode::OK),
            (
                format!("/persons/{PERSON}?tab={NAMED}"),
                StatusCode::FORBIDDEN,
            ),
            (format!("/sources/{NAMED}"), StatusCode::SERVICE_UNAVAILABLE),
            (format!("/nowhere/{NAMED}?q={NAMED}"), StatusCode::NOT_FOUND),
        ] {
            console
                .app
                .get(&asked)
                .cookie(SESSION_COOKIE, &session)
                .await
                .assert_status(status);
        }
        let signed_out = console.app.get(format!("/persons/{PERSON}")).await;
        assert_ne!(StatusCode::OK, signed_out.status(), "{format}");

        let text = lines.text();
        for named in ["Qz7", PERSON] {
            assert!(!text.contains(named), "{format}: {named}: {text}");
        }
        for route in [
            "/domains",
            "/persons/{person}",
            "/sources/{source}",
            "/{fallback}",
        ] {
            assert!(text.contains(route), "{format}: {route}: {text}");
        }
        assert!(text.contains("request_id"), "{format}: {text}");
    }
}

#[test]
fn the_level_is_the_operators_and_the_frameworks_request_line_stays_off() {
    let (lines, _logging) = log("json", "laravel::request=trace,app=warn");
    tracing::error!(target: "laravel::request", "Qz7line");
    tracing::info!(target: "app::quiet", "Qz7quiet");
    tracing::warn!(target: "app::heard", "Qz7heard");
    let text = lines.text();
    assert!(
        !text.contains("Qz7line") && !text.contains("Qz7quiet"),
        "{text}"
    );
    assert!(text.contains("Qz7heard"), "{text}");
}
