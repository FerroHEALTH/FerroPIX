// SPDX-FileCopyrightText: Cadasto B.V.
// SPDX-License-Identifier: BUSL-1.1

//! The steward's work over a `wiremock` FerroPIX server: the queue's
//! filters identify no one and sit in the address, a decision answers JSON
//! with the server's refusal intact, and the merges pages read what they
//! show.
#![expect(
    clippy::disallowed_types,
    reason = "the wiremock bodies and matchers are the wire seam these tests check"
)]

use ferropix_testkit::problem::refusal;
use laravel::testing::MakesHttpRequests as _;
use serde_json::{Value, json};
use wiremock::matchers::{body_partial_json, method, path, query_param};
use wiremock::{Mock, ResponseTemplate};

use crate::support::{Console, SESSION_COOKIE};

const PAIR: &str = "0193f2b0-1a2b-7000-8000-000000010491";

const MERGE: &str = "0193f2a5-0000-7000-8000-00000000000b";

const PERSON: &str = "0193f2a4-7c1e-7000-8000-000000000001";

fn domain() -> Value {
    json!({ "id": "d-ehr", "system": "urn:oid:2.999.10.1", "name": "Hospital EHR", "kind": "local" })
}

fn record(id: &str) -> Value {
    json!({
        "id": id, "version": 3, "head_version": 3, "domain": domain(),
        "demographics": {}, "birth": "not_stated", "began_at": "2026-12-01T08:00:00Z", "person": PERSON, "person_status": "active",
        "identifiers": [], "records": 1
    })
}

fn pair() -> Value {
    json!({
        "id": PAIR, "status": "open", "changed": false, "gone": false, "score": 0.9, "grade": "probable",
        "evidence": { "total": 12.0, "score": 0.9, "grade": "probable", "fields": [] },
        "a": record("r-a"), "b": record("r-b"),
        "thresholds": { "certain": 0.98, "probable": 0.8, "possible": 0.6 },
        "merges": false,
        "link": { "survivor": PERSON, "moves": [], "shared": [], "authoritative": [], "conflicts": [] },
        "others": [],
        "created_at": "2026-12-18T08:00:00Z"
    })
}

fn no_pairs() -> Value {
    json!({ "total": 0, "offset": 0, "rows": [] })
}

fn no_merges() -> Value {
    json!({ "total": 0, "offset": 0, "rows": [] })
}

/// Answers every domain read with no domain.
async fn no_domains(console: &Console) {
    Mock::given(method("GET"))
        .and(path("/operator/domains"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({ "domains": [] })))
        .mount(&console.pix)
        .await;
}

#[tokio::test]
async fn the_queue_reads_its_filters_from_the_address() {
    let console = Console::start().await.expect("the console starts");
    let (session, _) = console.sign_in().await.expect("the steward signs in");
    no_domains(&console).await;
    Mock::given(method("GET"))
        .and(path("/operator/candidates"))
        .and(query_param("grade", "probable"))
        .and(query_param("older_than_days", "7"))
        .and(query_param("offset", "50"))
        .respond_with(ResponseTemplate::new(200).set_body_json(no_pairs()))
        .expect(1)
        .mount(&console.pix)
        .await;
    let page = console
        .app
        .get("/queue?grade=probable&days=7&page=2")
        .cookie(SESSION_COOKIE, &session)
        .await;
    page.assert_ok();
    page.assert_inertia().component("Queue").has("candidates");
}

#[tokio::test]
async fn a_page_past_the_end_of_the_queue_shows_the_last_one_that_holds_pairs() {
    let console = Console::start().await.expect("the console starts");
    let (session, _) = console.sign_in().await.expect("the steward signs in");
    no_domains(&console).await;
    let side = json!({ "domain": domain(), "summary": {} });
    let row = json!({
        "id": PAIR, "a": side, "b": side, "score": 0.9, "grade": "probable",
        "status": "open", "changed": false, "created_at": "2026-12-18T08:00:00Z"
    });
    for (offset, rows) in [("50", json!([])), ("0", json!([row]))] {
        Mock::given(method("GET"))
            .and(path("/operator/candidates"))
            .and(query_param("offset", offset))
            .and(query_param("grade", "probable"))
            .respond_with(
                ResponseTemplate::new(200)
                    .set_body_json(json!({ "total": 1, "offset": 0, "rows": rows })),
            )
            .expect(1)
            .mount(&console.pix)
            .await;
    }
    let page = console
        .app
        .get("/queue?grade=probable&page=2")
        .cookie(SESSION_COOKIE, &session)
        .await;
    page.assert_ok();
    assert_eq!(
        PAIR,
        page.assert_inertia().page().props["candidates"]["rows"][0]["id"]
    );
    assert_eq!(
        1,
        page.assert_inertia().page().props["filters"]["page"],
        "the pager names the page shown"
    );
}

#[tokio::test]
async fn the_queue_refuses_a_grade_it_does_not_know() {
    let console = Console::start().await.expect("the console starts");
    let (session, _) = console.sign_in().await.expect("the steward signs in");
    Mock::given(method("GET"))
        .respond_with(ResponseTemplate::new(200))
        .expect(0)
        .mount(&console.pix)
        .await;
    console
        .app
        .get("/queue?grade=likely")
        .cookie(SESSION_COOKIE, &session)
        .await
        .assert_status(422);
}

#[tokio::test]
async fn the_queue_opens_the_pair_its_address_names() {
    let console = Console::start().await.expect("the console starts");
    let (session, _) = console.sign_in().await.expect("the steward signs in");
    no_domains(&console).await;
    Mock::given(method("GET"))
        .and(path("/operator/candidates"))
        .respond_with(ResponseTemplate::new(200).set_body_json(no_pairs()))
        .mount(&console.pix)
        .await;
    Mock::given(method("GET"))
        .and(path(format!("/operator/candidates/{PAIR}")))
        .respond_with(ResponseTemplate::new(200).set_body_json(pair()))
        .expect(1)
        .mount(&console.pix)
        .await;
    let page = console
        .app
        .get(format!("/queue?pair={PAIR}"))
        .cookie(SESSION_COOKIE, &session)
        .await;
    page.assert_ok();
    assert_eq!(
        PAIR,
        page.assert_inertia().page().props["pair"]["id"],
        "the open pair is in the props"
    );
}

#[tokio::test]
async fn a_pair_path_that_is_no_id_answers_404_and_asks_nothing() {
    let console = Console::start().await.expect("the console starts");
    let (session, _) = console.sign_in().await.expect("the steward signs in");
    Mock::given(method("GET"))
        .respond_with(ResponseTemplate::new(200))
        .expect(0)
        .mount(&console.pix)
        .await;
    console
        .app
        .get("/pairs/C-10491")
        .cookie(SESSION_COOKIE, &session)
        .await
        .assert_not_found();
}

#[tokio::test]
async fn a_pair_opens_on_the_tab_its_address_names() {
    let console = Console::start().await.expect("the console starts");
    let (session, _) = console.sign_in().await.expect("the steward signs in");
    Mock::given(method("GET"))
        .and(path(format!("/operator/candidates/{PAIR}")))
        .respond_with(ResponseTemplate::new(200).set_body_json(pair()))
        .mount(&console.pix)
        .await;
    let page = console
        .app
        .get(format!("/pairs/{PAIR}?tab=others"))
        .cookie(SESSION_COOKIE, &session)
        .await;
    page.assert_ok();
    let page = page.assert_inertia();
    page.component("Pairs/Show");
    assert_eq!(
        "others",
        page.page().props["tab"],
        "the tab is the address's"
    );
}

#[tokio::test]
async fn a_decision_posts_its_reason_and_versions_and_answers_json() {
    let console = Console::start().await.expect("the console starts");
    let (session, _) = console.sign_in().await.expect("the steward signs in");
    Mock::given(method("POST"))
        .and(path(format!("/operator/candidates/{PAIR}/decide")))
        .and(body_partial_json(json!({
            "verdict": "not-a-match", "a_version": 3, "b_version": 2, "reason": "twins",
        })))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "candidate": PAIR, "status": "not-a-match",
            "action": "0193f2b1-0000-7000-8000-000000000001",
        })))
        .expect(1)
        .mount(&console.pix)
        .await;
    let decided = console
        .app
        .post(format!("/pairs/{PAIR}/decide"))
        .form(json!({ "verdict": "not-a-match", "a_version": "3", "b_version": "2", "reason": " twins " }))
        .cookie(SESSION_COOKIE, &session)
        .await;
    decided.assert_ok();
    assert_eq!(Some("no-store"), decided.header("cache-control"));
    assert_eq!("not-a-match", decided.json()["status"]);
}

#[tokio::test]
async fn a_decision_on_a_changed_record_answers_the_servers_409() {
    let console = Console::start().await.expect("the console starts");
    let (session, _) = console.sign_in().await.expect("the steward signs in");
    Mock::given(method("POST"))
        .and(path(format!("/operator/candidates/{PAIR}/decide")))
        .respond_with(refusal("stale").expect("a type the server has"))
        .mount(&console.pix)
        .await;
    console
        .app
        .post(format!("/pairs/{PAIR}/decide"))
        .form(json!({ "verdict": "link", "a_version": "3", "b_version": "2", "reason": "same" }))
        .cookie(SESSION_COOKIE, &session)
        .await
        .assert_status(409);
}

#[tokio::test]
async fn a_decision_with_an_unknown_verdict_answers_422_and_asks_nothing() {
    let console = Console::start().await.expect("the console starts");
    let (session, _) = console.sign_in().await.expect("the steward signs in");
    Mock::given(method("POST"))
        .respond_with(ResponseTemplate::new(200))
        .expect(0)
        .mount(&console.pix)
        .await;
    console
        .app
        .post(format!("/pairs/{PAIR}/decide"))
        .form(json!({ "verdict": "maybe", "a_version": "3", "b_version": "2", "reason": "unsure" }))
        .cookie(SESSION_COOKIE, &session)
        .await
        .assert_status(422);
}

#[tokio::test]
async fn the_merges_list_reads_its_filters_and_a_typed_text_posts() {
    let console = Console::start().await.expect("the console starts");
    let (session, _) = console.sign_in().await.expect("the steward signs in");
    Mock::given(method("GET"))
        .and(path("/operator/merges"))
        .and(query_param("kind", "steward"))
        .and(query_param("state", "active"))
        .respond_with(ResponseTemplate::new(200).set_body_json(no_merges()))
        .expect(1)
        .mount(&console.pix)
        .await;
    Mock::given(method("POST"))
        .and(path("/operator/merges/filter"))
        .and(body_partial_json(json!({ "text": "sample" })))
        .respond_with(ResponseTemplate::new(200).set_body_json(no_merges()))
        .expect(1)
        .mount(&console.pix)
        .await;
    console
        .app
        .get("/merges?kind=steward&state=active")
        .cookie(SESSION_COOKIE, &session)
        .await
        .assert_inertia()
        .component("Merges/Index");
    console
        .app
        .post("/merges")
        .form(json!({ "text": " sample " }))
        .cookie(SESSION_COOKIE, &session)
        .await
        .assert_inertia()
        .component("Merges/Index");
}

#[tokio::test]
async fn a_merge_page_reads_its_merge() {
    let console = Console::start().await.expect("the console starts");
    let (session, _) = console.sign_in().await.expect("the steward signs in");
    let party = json!({ "id": PERSON, "summary": {} });
    Mock::given(method("GET"))
        .and(path(format!("/operator/merges/{MERGE}")))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "merge": {
                "id": MERGE, "survivor": party, "merged": party, "kind": "steward",
                "made_by": "Ava Steward", "made_at": "2026-12-16T10:12:00Z", "state": "active", "latest": true
            },
            "moved": [], "survivor_identifiers": 2, "pseudonyms": [], "notices": [], "closed": []
        })))
        .expect(1)
        .mount(&console.pix)
        .await;
    let page = console
        .app
        .get(format!("/merges/{MERGE}"))
        .cookie(SESSION_COOKIE, &session)
        .await;
    page.assert_ok();
    page.assert_inertia().component("Merges/Show");
}

#[tokio::test]
async fn a_link_over_two_national_numbers_answers_the_server_s_word_for_it() {
    let console = Console::start().await.expect("the console starts");
    let (session, _) = console.sign_in().await.expect("the steward signs in");
    for (code, word) in [
        ("identifier-conflict", json!("identifier-conflict")),
        ("stale", json!(null)),
    ] {
        console.pix.reset().await;
        Mock::given(method("POST"))
            .and(path(format!("/operator/candidates/{PAIR}/decide")))
            .respond_with(refusal(code).expect("a type the server has"))
            .expect(1)
            .mount(&console.pix)
            .await;
        let refused = console
            .app
            .post(format!("/pairs/{PAIR}/decide"))
            .header("accept", "application/json")
            .form(json!({
                "verdict": "link", "a_version": "3", "b_version": "3", "reason": "the same patient",
            }))
            .cookie(SESSION_COOKIE, &session)
            .await;
        refused.assert_status(409);
        assert_eq!(word, refused.json()["refusal"], "{code}");
    }
}
