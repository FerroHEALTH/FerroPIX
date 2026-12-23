// SPDX-FileCopyrightText: Cadasto B.V.
// SPDX-License-Identifier: BUSL-1.1

//! The person pages over a `wiremock` FerroPIX server: what a steward
//! types travels in a body, a path holds only a minted person id, and a
//! revealed value comes back as JSON that never enters a page's props.
#![expect(
    clippy::disallowed_types,
    reason = "the wiremock matchers and the posted forms are the wire seam these tests check"
)]

use ferropix_operator_api::merge::Outcome;
use ferropix_operator_api::patient::{PersonStatus, Summary};
use ferropix_operator_api::person::Person;
use ferropix_operator_api::persons::{PersonRow, PersonState, Persons};
use ferropix_operator_api::reveal::{Revealed, Value};
use ferropix_operator_api::search::Results;
use laravel::testing::MakesHttpRequests as _;
use serde_json::json;
use wiremock::matchers::{body_partial_json, method, path, query_param};
use wiremock::{Mock, ResponseTemplate};

use crate::support::{Console, SESSION_COOKIE};

const PERSON: &str = "0193f2a4-7c1e-7000-8000-000000000001";

const SURVIVOR: &str = "0193f2a3-9e05-7000-8000-000000000002";

/// The value the reveal answers, which no page may carry.
const SECRET: &str = "synthetic-value-4471";

fn persons() -> Persons {
    Persons {
        total: 1,
        offset: 0,
        next: None,
        rows: vec![PersonRow {
            id: PERSON.to_owned(),
            state: PersonState::Active,
            summary: Summary {
                name: Some(String::from("Mira Oosterveld")),
                birth_date: Some(String::from("1961-03-04")),
                gender: Some(String::from("female")),
            },
            records: 1,
            domains: Vec::new(),
            changed_at: String::from("2026-12-18T08:02:00Z"),
        }],
    }
}

fn person() -> Person {
    Person {
        id: PERSON.to_owned(),
        status: PersonStatus::Active,
        merged_into: None,
        created_at: String::from("2026-12-01T08:00:00Z"),
        leading: None,
        identifiers: Vec::new(),
        records: Vec::new(),
        history: Vec::new(),
        history_truncated: false,
        pseudonyms: Vec::new(),
    }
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
async fn the_list_reads_a_page_of_persons_by_filters_that_identify_no_one() {
    let console = Console::start().await.expect("the console starts");
    let (session, _) = console.sign_in().await.expect("the steward signs in");
    no_domains(&console).await;
    Mock::given(method("GET"))
        .and(path("/operator/persons"))
        .and(query_param("state", "merged"))
        .and(query_param("offset", "25"))
        .respond_with(ResponseTemplate::new(200).set_body_json(persons()))
        .expect(1)
        .mount(&console.pix)
        .await;
    let page = console
        .app
        .get("/persons?state=merged&page=2")
        .cookie(SESSION_COOKIE, &session)
        .await;
    page.assert_ok();
    page.assert_inertia()
        .component("Persons/Index")
        .has("persons")
        .has("domains");
}

#[tokio::test]
async fn a_typed_filter_posts_its_text_in_the_body() {
    let console = Console::start().await.expect("the console starts");
    let (session, _) = console.sign_in().await.expect("the steward signs in");
    no_domains(&console).await;
    Mock::given(method("POST"))
        .and(path("/operator/persons/filter"))
        .and(body_partial_json(json!({ "text": "oosterveld" })))
        .respond_with(ResponseTemplate::new(200).set_body_json(persons()))
        .expect(1)
        .mount(&console.pix)
        .await;
    let page = console
        .app
        .post("/persons")
        .form(json!({ "text": "oosterveld" }))
        .cookie(SESSION_COOKIE, &session)
        .await;
    page.assert_ok();
    page.assert_inertia().component("Persons/Index");
}

#[tokio::test]
async fn a_path_that_is_no_person_id_answers_404_and_asks_nothing() {
    let console = Console::start().await.expect("the console starts");
    let (session, _) = console.sign_in().await.expect("the steward signs in");
    Mock::given(method("GET"))
        .respond_with(ResponseTemplate::new(200))
        .expect(0)
        .mount(&console.pix)
        .await;
    console
        .app
        .get("/persons/oosterveld")
        .cookie(SESSION_COOKIE, &session)
        .await
        .assert_not_found();
}

#[tokio::test]
async fn a_reveal_answers_json_and_the_person_page_never_carries_the_value() {
    let console = Console::start().await.expect("the console starts");
    let (session, _) = console.sign_in().await.expect("the steward signs in");
    Mock::given(method("GET"))
        .and(path(format!("/operator/persons/{PERSON}")))
        .respond_with(ResponseTemplate::new(200).set_body_json(person()))
        .mount(&console.pix)
        .await;
    Mock::given(method("POST"))
        .and(path(format!("/operator/persons/{PERSON}/reveal")))
        .and(body_partial_json(
            json!({ "target": { "record": "r-1" }, "reason": "a correction" }),
        ))
        .respond_with(ResponseTemplate::new(200).set_body_json(Revealed {
            value: Value(SECRET.to_owned()),
            system: String::from("urn:oid:2.999.10.1"),
            seconds: 15,
            action: String::from("0193f2a4-0000-7000-8000-00000000000a"),
        }))
        .expect(1)
        .mount(&console.pix)
        .await;
    let revealed = console
        .app
        .post(format!("/persons/{PERSON}/reveal"))
        .form(json!({ "kind": "record", "id": "r-1", "reason": "a correction" }))
        .cookie(SESSION_COOKIE, &session)
        .await;
    revealed.assert_ok();
    assert_eq!(Some("no-store"), revealed.header("cache-control"));
    assert_eq!(
        SECRET,
        revealed.json()["value"],
        "the value comes back as JSON"
    );
    let page = console
        .app
        .get(format!("/persons/{PERSON}"))
        .cookie(SESSION_COOKIE, &session)
        .await;
    page.assert_ok();
    assert!(
        !page.text().contains(SECRET),
        "the person page carries no revealed value"
    );
}

#[tokio::test]
async fn a_search_posts_its_fields_in_the_body() {
    let console = Console::start().await.expect("the console starts");
    let (session, _) = console.sign_in().await.expect("the steward signs in");
    no_domains(&console).await;
    Mock::given(method("POST"))
        .and(path("/operator/search/demographics"))
        .and(body_partial_json(
            json!({ "family": "Oosterveld", "birth_date": "1961-03-04" }),
        ))
        .respond_with(ResponseTemplate::new(200).set_body_json(Results {
            total: 0,
            offset: 0,
            next: None,
            persons: Vec::new(),
        }))
        .expect(1)
        .mount(&console.pix)
        .await;
    let page = console
        .app
        .post("/search/demographics")
        .form(json!({ "family": " Oosterveld ", "birth_date": "1961-03-04", "given": "" }))
        .cookie(SESSION_COOKIE, &session)
        .await;
    page.assert_ok();
    page.assert_inertia().component("Search").has("results");
}

#[tokio::test]
async fn a_merge_posts_the_persons_and_versions_it_previewed_and_answers_the_survivor() {
    let console = Console::start().await.expect("the console starts");
    let (session, _) = console.sign_in().await.expect("the steward signs in");
    Mock::given(method("POST"))
        .and(path("/operator/merges"))
        .and(body_partial_json(json!({
            "survivor": SURVIVOR,
            "merged": PERSON,
            "survivor_version": "3",
            "merged_version": "1",
            "reason": "the same patient",
        })))
        .respond_with(ResponseTemplate::new(201).set_body_json(Outcome {
            merge: String::from("0193f2a5-0000-7000-8000-00000000000b"),
            action: String::from("0193f2a5-0000-7000-8000-00000000000c"),
            survivor: SURVIVOR.to_owned(),
            merged: PERSON.to_owned(),
            moved: 1,
        }))
        .expect(1)
        .mount(&console.pix)
        .await;
    let made = console
        .app
        .post(format!("/persons/{PERSON}/merge"))
        .form(json!({
            "survivor": SURVIVOR,
            "survivor_version": "3",
            "merged": PERSON,
            "merged_version": "1",
            "reason": "the same patient",
        }))
        .cookie(SESSION_COOKIE, &session)
        .await;
    made.assert_ok();
    assert_eq!(Some("no-store"), made.header("cache-control"));
    assert_eq!(SURVIVOR, made.json()["survivor"]);
}

/// Posts `form` as a merge of [`PERSON`] on `console` and returns the status.
async fn merged(console: &Console, session: &str, form: serde_json::Value) -> u16 {
    console
        .app
        .post(format!("/persons/{PERSON}/merge"))
        .form(form)
        .cookie(SESSION_COOKIE, session)
        .await
        .status()
        .as_u16()
}

#[tokio::test]
async fn a_merge_that_is_not_of_this_person_and_another_answers_422_and_asks_nothing() {
    let console = Console::start().await.expect("the console starts");
    let (session, _) = console.sign_in().await.expect("the steward signs in");
    Mock::given(method("POST"))
        .respond_with(ResponseTemplate::new(201))
        .expect(0)
        .mount(&console.pix)
        .await;
    let third = "0193f2a3-9e05-7000-8000-000000000003";
    for (survivor, other) in [(SURVIVOR, third), (PERSON, PERSON), (PERSON, "no-id")] {
        let form = json!({
            "survivor": survivor, "survivor_version": "3",
            "merged": other, "merged_version": "1", "reason": "the same patient",
        });
        assert_eq!(422, merged(&console, &session, form).await, "{other}");
    }
}

#[tokio::test]
async fn a_merge_of_a_changed_person_answers_409_and_a_silent_server_503() {
    for (server, answered) in [(409, 409), (500, 503)] {
        let console = Console::start().await.expect("the console starts");
        let (session, _) = console.sign_in().await.expect("the steward signs in");
        Mock::given(method("POST"))
            .and(path("/operator/merges"))
            .respond_with(ResponseTemplate::new(server))
            .mount(&console.pix)
            .await;
        let form = json!({
            "survivor": SURVIVOR, "survivor_version": "3",
            "merged": PERSON, "merged_version": "1", "reason": "the same patient",
        });
        assert_eq!(answered, merged(&console, &session, form).await);
    }
}

#[tokio::test]
async fn an_undo_posts_the_merge_and_version_it_previewed_and_answers_json() {
    let console = Console::start().await.expect("the console starts");
    let (session, _) = console.sign_in().await.expect("the steward signs in");
    let merge = "0193f2a5-0000-7000-8000-00000000000b";
    Mock::given(method("POST"))
        .and(path(format!("/operator/merges/{merge}/revert")))
        .and(body_partial_json(
            json!({ "survivor_version": "3", "reason": "two patients" }),
        ))
        .respond_with(ResponseTemplate::new(200).set_body_json(Outcome {
            merge: merge.to_owned(),
            action: String::from("0193f2a5-0000-7000-8000-00000000000c"),
            survivor: PERSON.to_owned(),
            merged: SURVIVOR.to_owned(),
            moved: 1,
        }))
        .expect(1)
        .mount(&console.pix)
        .await;
    let undone = console
        .app
        .post(format!("/persons/{PERSON}/undo"))
        .form(json!({ "merge": merge, "survivor_version": "3", "reason": "two patients" }))
        .cookie(SESSION_COOKIE, &session)
        .await;
    undone.assert_ok();
    assert_eq!(Some("no-store"), undone.header("cache-control"));
    assert_eq!(merge, undone.json()["merge"]);
}
