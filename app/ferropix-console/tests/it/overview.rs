// SPDX-FileCopyrightText: Cadasto B.V.
// SPDX-License-Identifier: BUSL-1.1

//! The overview over a `wiremock` FerroPIX server: the steward's own token
//! goes to the server, and each refusal answers its own page.

use ferropix_operator_api::overview::{Asked, HttpListener, Listeners, Merges, Overview, Queue};
use ferropix_testkit::problem::refusal;
use laravel::testing::MakesHttpRequests as _;
use wiremock::matchers::{header, method, path};
use wiremock::{Mock, ResponseTemplate};

use crate::support::{ACCESS, Console, SESSION_COOKIE};

fn overview() -> Overview {
    Overview {
        queue: Queue {
            open: 3,
            waiting_over_week: 1,
            deferred: 0,
        },
        questions: Asked {
            open: 2,
            deaths: 1,
            current_pseudonyms: 1,
            oldest_seconds: 90_000,
        },
        records_created_24h: 12,
        records_linked_24h: 9,
        versions_fed_today: 40,
        sources_fed_today: 2,
        sources: 3,
        v2_refused_today: 0,
        sources_behind: Vec::new(),
        sources_quiet: Vec::new(),
        merges: Merges {
            made: 1,
            stewards: 1,
            undone: 0,
        },
        subscriptions_in_error: 0,
        notifications: Vec::new(),
        listeners: Listeners {
            http: HttpListener {
                port: 8080,
                requests_last_minute: 12,
            },
            mllp: None,
        },
        queue_depth: Vec::new(),
        feeds_per_hour: Vec::new(),
        oldest: Vec::new(),
    }
}

#[tokio::test]
async fn the_overview_reads_the_server_with_the_stewards_token() {
    let console = Console::start().await.expect("the console starts");
    let (session, _) = console.sign_in().await.expect("the steward signs in");
    Mock::given(method("GET"))
        .and(path("/operator/overview"))
        .and(header("authorization", format!("Bearer {ACCESS}").as_str()))
        .respond_with(ResponseTemplate::new(200).set_body_json(overview()))
        .expect(1)
        .mount(&console.pix)
        .await;
    let page = console.app.get("/").cookie(SESSION_COOKIE, &session).await;
    page.assert_ok();
    page.assert_inertia().component("Overview").has("overview");
}

#[tokio::test]
async fn a_refused_read_answers_its_status_on_the_error_page() {
    let console = Console::start().await.expect("the console starts");
    let (session, _) = console.sign_in().await.expect("the steward signs in");
    Mock::given(method("GET"))
        .and(path("/operator/overview"))
        .respond_with(refusal("not-permitted").expect("a type the server has"))
        .mount(&console.pix)
        .await;
    let page = console.app.get("/").cookie(SESSION_COOKIE, &session).await;
    page.assert_forbidden();
    page.assert_inertia().component("Error");
}

#[tokio::test]
async fn an_unreachable_server_answers_503() {
    let console = Console::start().await.expect("the console starts");
    let (session, _) = console.sign_in().await.expect("the steward signs in");
    Mock::given(method("GET"))
        .and(path("/operator/overview"))
        .respond_with(ResponseTemplate::new(500))
        .mount(&console.pix)
        .await;
    console
        .app
        .get("/")
        .cookie(SESSION_COOKIE, &session)
        .await
        .assert_status(503);
}
