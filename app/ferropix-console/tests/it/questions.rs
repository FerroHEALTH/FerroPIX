// SPDX-FileCopyrightText: Cadasto B.V.
// SPDX-License-Identifier: BUSL-1.1

//! The messages that may be about another patient, over a `wiremock` FerroPIX server: the
//! list's page, both persons of one question, and the answer and its undo with the version and
//! the message the page read. Every name and date is invented.
#![expect(
    clippy::disallowed_types,
    reason = "the wiremock bodies and matchers are the wire seam these tests check"
)]

use ferropix_testkit::problem::refusal;
use laravel::testing::MakesHttpRequests as _;
use serde_json::{Value, json};
use wiremock::matchers::{body_json, method, path, query_param};
use wiremock::{Mock, ResponseTemplate};

use crate::support::{Console, SESSION_COOKIE};

const QUESTION: &str = "0193f2b7-0000-7000-8000-000000000001";

const MESSAGE: &str = "0193f2b7-0000-7000-8000-000000000002";

const PERSON: &str = "0193f2a4-7c1e-7000-8000-000000000001";

fn domain() -> Value {
    json!({ "id": "d-ehr", "system": "urn:oid:2.999.10.1", "name": "Hospital EHR", "kind": "local" })
}

fn question() -> Value {
    json!({
        "id": QUESTION, "state": "open", "asked_at": "2026-12-28T09:00:00Z",
        "last_at": "2026-12-29T09:00:00Z", "times": 2,
        "record": {
            "id": "r-a", "version": 3, "head_version": 3, "domain": domain(),
            "demographics": { "names": [{ "family": "Sample", "given": ["Mira"] }] },
            "birth": "not_stated", "began_at": "2026-12-01T08:00:00Z", "person": PERSON,
            "person_status": "active", "identifiers": [], "records": 1
        },
        "said": { "names": [{ "family": "Example", "given": ["Ilse"] }] },
        "messages": [{
            "id": MESSAGE, "received_at": "2026-12-29T09:00:00Z", "channel": "v2",
            "kinds": ["correction"],
            "demographics": { "names": [{ "family": "Example", "given": ["Ilse"] }] }
        }]
    })
}

/// Answers `at` posted with exactly `body` once.
async fn takes(console: &Console, at: &str, body: Value) {
    Mock::given(method("POST"))
        .and(path(format!("/operator/questions/{QUESTION}/{at}")))
        .and(body_json(body))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "action": "0193f2b1-0000-7000-8000-000000000001", "person": PERSON, "written": true,
        })))
        .expect(1)
        .mount(&console.pix)
        .await;
}

#[tokio::test]
async fn the_answered_questions_are_a_page_of_their_own() {
    let console = Console::start().await.expect("the console starts");
    let (session, _) = console.sign_in().await.expect("the steward signs in");
    Mock::given(method("GET"))
        .and(path("/operator/questions"))
        .and(query_param("answered", "true"))
        .and(query_param("offset", "0"))
        .respond_with(
            ResponseTemplate::new(200)
                .set_body_json(json!({ "total": 0, "offset": 0, "rows": [] })),
        )
        .expect(1)
        .mount(&console.pix)
        .await;
    let left = |id: &str| {
        json!({
            "id": id, "namespace": "urn:oid:2.999.7.1", "name": "Clinical record", "last": "3e1",
            "made_at": "2026-12-12T08:30:00Z", "asked_at": "2026-12-18T07:40:00Z", "aside": false,
            "others": []
        })
    };
    Mock::given(method("GET"))
        .and(path("/operator/pseudonyms/questions"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "total": 1, "rows": [left(QUESTION)], "answered": [left(MESSAGE)]
        })))
        .expect(1)
        .mount(&console.pix)
        .await;
    let page = console
        .app
        .get("/questions?answered=true")
        .cookie(SESSION_COOKIE, &session)
        .await;
    page.assert_ok();
    let page = page.assert_inertia();
    page.component("Questions/Index").has("questions");
    let shown = &page.page().props["pseudonyms"];
    assert_eq!(
        json!([]),
        shown["rows"],
        "the open ones are on the other page"
    );
    assert_eq!(
        MESSAGE, shown["answered"][0]["id"],
        "a wrong one is answered again"
    );
}

#[tokio::test]
async fn a_question_shows_both_persons() {
    let console = Console::start().await.expect("the console starts");
    let (session, _) = console.sign_in().await.expect("the steward signs in");
    Mock::given(method("GET"))
        .and(path(format!("/operator/questions/{QUESTION}")))
        .respond_with(ResponseTemplate::new(200).set_body_json(question()))
        .mount(&console.pix)
        .await;
    let page = console
        .app
        .get(format!("/questions/{QUESTION}"))
        .cookie(SESSION_COOKIE, &session)
        .await;
    page.assert_ok();
    let page = page.assert_inertia();
    page.component("Questions/Show");
    let shown = &page.page().props["question"];
    assert_eq!(
        "Mira",
        shown["record"]["demographics"]["names"][0]["given"][0]
    );
    assert_eq!("Ilse", shown["said"]["names"][0]["given"][0]);
    console
        .app
        .get("/questions/no-id")
        .cookie(SESSION_COOKIE, &session)
        .await
        .assert_not_found();
}

#[tokio::test]
async fn an_answer_says_why_a_waiting_message_was_refused() {
    let console = Console::start().await.expect("the console starts");
    let (session, _) = console.sign_in().await.expect("the steward signs in");
    for (code, word) in [
        ("message-refused", json!("message-refused")),
        ("still-one-person", json!("still-one-person")),
        ("retired", json!("retired")),
        ("stale", json!(null)),
    ] {
        console.pix.reset().await;
        Mock::given(method("POST"))
            .and(path(format!("/operator/questions/{QUESTION}/answer")))
            .respond_with(refusal(code).expect("a type the server has"))
            .expect(1)
            .mount(&console.pix)
            .await;
        let refused = console
            .app
            .post(format!("/questions/{QUESTION}/answer"))
            .header("accept", "application/json")
            .form(json!({
                "verdict": "one-patient", "version": "3", "message": MESSAGE, "reason": "papers"
            }))
            .cookie(SESSION_COOKIE, &session)
            .await;
        refused.assert_status(409);
        assert_eq!(word, refused.json()["refusal"], "{code}");
    }
}

#[tokio::test]
async fn the_questions_an_act_left_are_asked_alone() {
    let console = Console::start().await.expect("the console starts");
    let (session, _) = console.sign_in().await.expect("the steward signs in");
    Mock::given(method("GET"))
        .and(path("/operator/questions"))
        .respond_with(
            ResponseTemplate::new(200)
                .set_body_json(json!({ "total": 0, "offset": 0, "rows": [] })),
        )
        .mount(&console.pix)
        .await;
    Mock::given(method("GET"))
        .and(path("/operator/pseudonyms/questions"))
        .and(query_param("ids", format!("{QUESTION},{MESSAGE}")))
        .respond_with(
            ResponseTemplate::new(200)
                .set_body_json(json!({ "total": 0, "rows": [], "answered": [] })),
        )
        .expect(1)
        .mount(&console.pix)
        .await;
    let page = console
        .app
        .get(format!("/questions?asked={QUESTION},{MESSAGE}"))
        .cookie(SESSION_COOKIE, &session)
        .await;
    page.assert_ok();
    let page = page.assert_inertia();
    assert_eq!(json!(true), page.page().props["filters"]["asked"]);
}

#[tokio::test]
async fn whose_a_pseudonym_is_is_posted_with_its_reason() {
    let console = Console::start().await.expect("the console starts");
    let (session, _) = console.sign_in().await.expect("the steward signs in");
    Mock::given(method("POST"))
        .and(path(format!(
            "/operator/pseudonyms/questions/{QUESTION}/answer"
        )))
        .and(body_json(
            json!({ "whose": PERSON, "reason": "read in the record" }),
        ))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({ "action": MESSAGE })))
        .expect(1)
        .mount(&console.pix)
        .await;
    for (whose, status) in [(PERSON, 200), ("both", 422)] {
        console
            .app
            .post(format!("/questions/pseudonyms/{QUESTION}/answer"))
            .form(json!({ "whose": whose, "reason": " read in the record " }))
            .cookie(SESSION_COOKIE, &session)
            .await
            .assert_status(status);
    }
}

#[tokio::test]
async fn an_answer_and_its_undo_post_what_the_page_read() {
    let console = Console::start().await.expect("the console starts");
    let (session, _) = console.sign_in().await.expect("the steward signs in");
    let answer =
        json!({ "verdict": "one-patient", "version": 3, "message": MESSAGE, "reason": "papers" });
    takes(&console, "answer", answer).await;
    takes(
        &console,
        "undo",
        json!({ "version": 4, "reason": "a mistake" }),
    )
    .await;
    let forms = [
        (
            "answer",
            json!({ "verdict": "one-patient", "version": "3", "message": MESSAGE, "reason": " papers " }),
        ),
        ("undo", json!({ "version": "4", "reason": "a mistake" })),
    ];
    for (at, form) in forms {
        let answered = console
            .app
            .post(format!("/questions/{QUESTION}/{at}"))
            .form(form)
            .cookie(SESSION_COOKIE, &session)
            .await;
        answered.assert_ok();
        assert_eq!(Some("no-store"), answered.header("cache-control"), "{at}");
    }
}
