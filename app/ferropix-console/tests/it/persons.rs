// SPDX-FileCopyrightText: Cadasto B.V.
// SPDX-License-Identifier: BUSL-1.1

//! The person pages over a `wiremock` FerroPIX server: what a steward
//! types travels in a body, a path holds only a minted person id, and a
//! revealed value comes back as JSON that never enters a page's props.
#![expect(
    clippy::disallowed_types,
    reason = "the wiremock matchers and the posted forms are the wire seam these tests check"
)]

use ferropix_operator_api::domain::MAX_LIMIT;
use ferropix_operator_api::merge::Outcome;
use ferropix_operator_api::patient::{PersonStatus, Summary};
use ferropix_operator_api::person::Person;
use ferropix_operator_api::persons::{PersonRow, PersonState, Persons};
use ferropix_operator_api::reveal::{Revealed, Value};
use ferropix_operator_api::search::Results;
use ferropix_testkit::problem::refusal;
use laravel::testing::MakesHttpRequests as _;
use serde_json::json;
use wiremock::matchers::{body_json, body_partial_json, method, path, query_param};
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
        conflicts: Vec::new(),
        identifiers: Vec::new(),
        records: Vec::new(),
        history: Vec::new(),
        history_truncated: false,
        undo: None,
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

/// One domain numbered `n`, as the operator API writes it.
fn domain(n: u32) -> serde_json::Value {
    json!({
        "id": format!("0193f2c0-0000-7000-8000-{n:012}"),
        "system": format!("urn:oid:2.999.10.{n}"),
        "name": format!("Synthetic source {n}"),
        "kind": "local",
        "identifier_type": "PI",
        "sensitive": false,
        "source_client_id": "synthetic-source",
        "match_exactly": false,
        "created_at": "2026-10-03T09:00:00Z",
        "records": 0,
    })
}

#[tokio::test]
async fn one_domain_more_than_a_page_is_in_the_list_a_filter_and_the_search() {
    let console = Console::start().await.expect("the console starts");
    let (session, _) = console.sign_in().await.expect("the steward signs in");
    let full: Vec<_> = (1..=MAX_LIMIT).map(domain).collect();
    let last = format!("urn:oid:2.999.10.{MAX_LIMIT}");
    Mock::given(method("GET"))
        .and(path("/operator/domains"))
        .and(query_param("after", last.as_str()))
        .respond_with(
            ResponseTemplate::new(200).set_body_json(json!({ "domains": [domain(MAX_LIMIT + 1)] })),
        )
        .mount(&console.pix)
        .await;
    Mock::given(method("GET"))
        .and(path("/operator/domains"))
        .respond_with(
            ResponseTemplate::new(200).set_body_json(json!({ "domains": full, "next": last })),
        )
        .mount(&console.pix)
        .await;
    Mock::given(method("GET"))
        .and(path("/operator/persons"))
        .respond_with(ResponseTemplate::new(200).set_body_json(persons()))
        .mount(&console.pix)
        .await;
    for (address, list) in [
        ("/domains", "domains"),
        ("/persons", "domains.domains"),
        ("/search", "domains.domains"),
    ] {
        let page = console
            .app
            .get(address)
            .cookie(SESSION_COOKIE, &session)
            .await;
        page.assert_ok();
        page.assert_inertia().equals(
            &format!("{list}.{MAX_LIMIT}.name"),
            format!("Synthetic source {}", MAX_LIMIT + 1),
        );
    }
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
async fn the_persons_with_two_numbers_are_listed_and_counted() {
    let console = Console::start().await.expect("the console starts");
    let (session, _) = console.sign_in().await.expect("the steward signs in");
    no_domains(&console).await;
    Mock::given(method("GET"))
        .and(path("/operator/persons"))
        .and(query_param("two_numbers", "true"))
        .respond_with(ResponseTemplate::new(200).set_body_json(persons()))
        .expect(1)
        .mount(&console.pix)
        .await;
    Mock::given(method("GET"))
        .and(path("/operator/persons/two-numbers"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({ "persons": 3 })))
        .expect(1)
        .mount(&console.pix)
        .await;
    let page = console
        .app
        .get("/persons?two_numbers=true")
        .cookie(SESSION_COOKIE, &session)
        .await;
    page.assert_ok();
    page.assert_inertia().equals("filters.two_numbers", true);
    let counted = console
        .app
        .post("/persons/two-numbers")
        .cookie(SESSION_COOKIE, &session)
        .await;
    counted.assert_ok();
    assert_eq!(Some("no-store"), counted.header("cache-control"));
    assert_eq!(3, counted.json()["persons"]);
}

#[tokio::test]
async fn the_numbers_many_persons_hold_are_listed_with_their_holders() {
    let console = Console::start().await.expect("the console starts");
    let (session, _) = console.sign_in().await.expect("the steward signs in");
    no_domains(&console).await;
    let id = "0193f2a4-7c1e-7000-8000-0000000000aa";
    Mock::given(method("GET"))
        .and(path("/operator/persons/shared-numbers"))
        .and(query_param("limit", "10"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "total": 1, "offset": 0, "rows": [{
                "id": id,
                "domain": {
                    "id": "0193f2c0-0000-7000-8000-000000000010",
                    "system": "urn:oid:2.999.10.0",
                    "name": "National ID",
                    "kind": "authoritative"
                },
                "last": "000", "persons": 37, "noted_at": "2026-12-24T09:00:00Z"
            }]
        })))
        .expect(1)
        .mount(&console.pix)
        .await;
    Mock::given(method("GET"))
        .and(path("/operator/persons"))
        .and(query_param("shared_number", id))
        .respond_with(ResponseTemplate::new(200).set_body_json(persons()))
        .expect(1)
        .mount(&console.pix)
        .await;
    let listed = console
        .app
        .post("/persons/shared-numbers")
        .cookie(SESSION_COOKIE, &session)
        .await;
    listed.assert_ok();
    assert_eq!(Some("no-store"), listed.header("cache-control"));
    assert_eq!(37, listed.json()["rows"][0]["persons"]);
    let page = console
        .app
        .get(format!("/persons?shared_number={id}"))
        .cookie(SESSION_COOKIE, &session)
        .await;
    page.assert_ok();
    page.assert_inertia().equals("filters.shared_number", id);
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
            few_fields: false,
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
async fn a_search_nobody_can_be_found_by_draws_the_form_again_with_the_reason() {
    let console = Console::start().await.expect("the console starts");
    let (session, _) = console.sign_in().await.expect("the steward signs in");
    no_domains(&console).await;
    Mock::given(method("POST"))
        .and(path("/operator/search/demographics"))
        .respond_with(refusal("too-few-fields").expect("a type the server has"))
        .expect(1)
        .mount(&console.pix)
        .await;
    let page = console
        .app
        .post("/search/demographics")
        .form(json!({ "family": "Oosterveld" }))
        .cookie(SESSION_COOKIE, &session)
        .await;
    page.assert_ok();
    page.assert_inertia()
        .component("Search")
        .equals("refusal", "too-few-fields");
}

#[tokio::test]
async fn a_search_with_more_persons_than_a_page_reaches_the_next_one() {
    let console = Console::start().await.expect("the console starts");
    let (session, _) = console.sign_in().await.expect("the steward signs in");
    no_domains(&console).await;
    for search in ["demographics", "identifier"] {
        Mock::given(method("POST"))
            .and(path(format!("/operator/search/{search}")))
            .and(body_partial_json(json!({ "offset": 25, "limit": 25 })))
            .respond_with(ResponseTemplate::new(200).set_body_json(Results {
                total: 26,
                offset: 25,
                next: None,
                few_fields: false,
                persons: Vec::new(),
            }))
            .expect(1)
            .mount(&console.pix)
            .await;
        let form = json!({
            "family": "Oosterveld", "system": "urn:oid:2.999.10.1", "value": "4471",
            "page": "2",
        });
        let post = |form: serde_json::Value| {
            console
                .app
                .post(format!("/search/{search}"))
                .form(form)
                .cookie(SESSION_COOKIE, &session)
        };
        let page = post(form).await;
        page.assert_ok();
        page.assert_inertia()
            .component("Search")
            .equals("results.offset", 25)
            .equals("size", 25);
    }
}

#[tokio::test]
async fn an_identifier_search_without_a_domain_asks_for_every_domain() {
    let console = Console::start().await.expect("the console starts");
    let (session, _) = console.sign_in().await.expect("the steward signs in");
    no_domains(&console).await;
    Mock::given(method("POST"))
        .and(path("/operator/search/identifier"))
        .and(body_json(
            json!({ "value": "4471", "offset": 0, "limit": 25 }),
        ))
        .respond_with(ResponseTemplate::new(200).set_body_json(Results {
            total: 0,
            offset: 0,
            next: None,
            few_fields: false,
            persons: Vec::new(),
        }))
        .expect(1)
        .mount(&console.pix)
        .await;
    console
        .app
        .post("/search/identifier")
        .form(json!({ "system": "", "value": " 4471 " }))
        .cookie(SESSION_COOKIE, &session)
        .await
        .assert_ok();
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
            merged: Some(PERSON.to_owned()),
            moved: 1,
            removed: 0,
            questions: Vec::new(),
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
async fn an_undo_a_later_merge_stands_in_the_way_of_says_so() {
    let console = Console::start().await.expect("the console starts");
    let (session, _) = console.sign_in().await.expect("the steward signs in");
    let merge = "0193f2a5-0000-7000-8000-00000000000b";
    for (code, word) in [
        ("later-merge", json!("later-merge")),
        ("stale", json!(null)),
    ] {
        console.pix.reset().await;
        Mock::given(method("POST"))
            .and(path(format!("/operator/merges/{merge}/revert")))
            .respond_with(refusal(code).expect("a type the server has"))
            .expect(1)
            .mount(&console.pix)
            .await;
        let refused = console
            .app
            .post(format!("/persons/{PERSON}/undo"))
            .header("accept", "application/json")
            .form(json!({ "merge": merge, "survivor_version": "3", "reason": "two patients" }))
            .cookie(SESSION_COOKIE, &session)
            .await;
        refused.assert_status(409);
        assert_eq!(word, refused.json()["refusal"], "{code}");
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
            merged: Some(SURVIVOR.to_owned()),
            moved: 1,
            removed: 0,
            questions: Vec::new(),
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

#[tokio::test]
async fn a_separation_posts_the_record_and_its_version_and_answers_its_person() {
    let console = Console::start().await.expect("the console starts");
    let (session, _) = console.sign_in().await.expect("the steward signs in");
    let record = "0193f2a5-0000-7000-8000-00000000000d";
    Mock::given(method("POST"))
        .and(path(format!("/operator/persons/{PERSON}/separate")))
        .and(body_partial_json(
            json!({ "record": record, "version": 2, "reason": "two patients" }),
        ))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "action": "0193f2a5-0000-7000-8000-00000000000c",
            "person": SURVIVOR
        })))
        .expect(1)
        .mount(&console.pix)
        .await;
    let answered = console
        .app
        .post(format!("/persons/{PERSON}/separate"))
        .form(json!({ "record": record, "version": "2", "reason": "two patients" }))
        .cookie(SESSION_COOKIE, &session)
        .await;
    answered.assert_ok();
    assert_eq!(Some("no-store"), answered.header("cache-control"));
    assert_eq!(SURVIVOR, answered.json()["person"]);
}

#[tokio::test]
async fn a_chosen_page_size_is_the_size_of_the_page_in_every_list() {
    let console = Console::start().await.expect("the console starts");
    let (session, _) = console.sign_in().await.expect("the steward signs in");
    no_domains(&console).await;
    let empty = json!({ "total": 0, "offset": 100, "rows": [] });
    for list in ["candidates", "persons", "merges"] {
        Mock::given(method("GET"))
            .and(path(format!("/operator/{list}")))
            .and(query_param("offset", "100"))
            .and(query_param("limit", "100"))
            .respond_with(ResponseTemplate::new(200).set_body_json(empty.clone()))
            .expect(1)
            .mount(&console.pix)
            .await;
    }
    for list in ["queue", "persons", "merges"] {
        let get = |address: String| console.app.get(address).cookie(SESSION_COOKIE, &session);
        let page = get(format!("/{list}?page=2&size=100")).await;
        page.assert_ok();
        page.assert_inertia()
            .equals("filters.page", 2)
            .equals("filters.size", 100);
        get(format!("/{list}?size=30")).await.assert_status(422);
    }
}
