// SPDX-FileCopyrightText: Cadasto B.V.
// SPDX-License-Identifier: BUSL-1.1

//! The identifier and pseudonymisation domain pages over a `wiremock`
//! FerroPIX server: the lists and the pages read the server with the
//! steward's token, a new domain posts its OID as a `urn:oid:` system, and a
//! resolution goes on to the person or back with a notice, never echoing
//! the pseudonym.
#![expect(
    clippy::disallowed_types,
    reason = "the wiremock bodies and matchers are the wire seam these tests check"
)]

use ferropix_operator_api::domain::{Domain, DomainPage, Domains, Unread};
use ferropix_operator_api::patient::{DomainKind, IdentifierType};
use ferropix_operator_api::pseudonym::{
    PseudonymDomain, PseudonymDomainPage, PseudonymDomains, Resolution,
};
use ferropix_operator_api::source::Sources;
use ferropix_testkit::problem::refusal;
use laravel::testing::MakesHttpRequests as _;
use serde_json::{Value, json};
use wiremock::matchers::{body_json, body_partial_json, header, method, path};
use wiremock::{Mock, ResponseTemplate};

use crate::support::{ACCESS, Console, SESSION_COOKIE};

const DOMAIN: &str = "0193f2c0-0000-7000-8000-000000000003";
const PSEUDONYM_DOMAIN: &str = "0193f2c0-0000-7000-8000-000000000040";
const PERSON: &str = "0193f2a4-7c1e-7000-8000-000000000001";
const PSEUDONYM: &str = "3f0c2a5e-0000-4000-8000-000000000009";

fn domain() -> Domain {
    Domain {
        id: String::from(DOMAIN),
        system: String::from("urn:oid:2.999.10.3"),
        name: String::from("Synthetic laboratory"),
        kind: DomainKind::Local,
        identifier_type: IdentifierType::Pi,
        sensitive: false,
        source_client_id: String::from("synthetic-lab"),
        time_zone: None,
        answered_by: None,
        created_at: String::from("2026-02-04T09:00:00Z"),
        created_by: None,
        match_exactly: false,
        retired_at: None,
        records: 12,
        last_fed: None,
        moments_kept: None,
    }
}

fn pseudonym_domain() -> PseudonymDomain {
    PseudonymDomain {
        id: String::from(PSEUDONYM_DOMAIN),
        namespace: String::from("urn:oid:2.999.40.1"),
        name: String::from("Synthetic cohort"),
        consumer_client_ids: vec![String::from("synthetic-research")],
        reader_client_ids: Vec::new(),
        subscriber_client_ids: Vec::new(),
        created_at: String::from("2026-01-14T09:00:00Z"),
        retired_at: None,
        pseudonyms: 3,
        resolutions_30d: 1,
        created_by: None,
    }
}

#[tokio::test]
async fn the_domains_and_one_domain_read_the_server_with_the_stewards_token() {
    let console = Console::start().await.expect("the console starts");
    let (session, _) = console.sign_in().await.expect("the steward signs in");
    let bearer = format!("Bearer {ACCESS}");
    Mock::given(method("GET"))
        .and(path("/operator/domains"))
        .and(header("authorization", bearer.as_str()))
        .respond_with(ResponseTemplate::new(200).set_body_json(Domains {
            domains: vec![domain()],
            next: None,
        }))
        .expect(1)
        .mount(&console.pix)
        .await;
    Mock::given(method("GET"))
        .and(path(format!("/operator/domains/{DOMAIN}")))
        .and(header("authorization", bearer.as_str()))
        .respond_with(ResponseTemplate::new(200).set_body_json(DomainPage {
            domain: domain(),
            feeds: Vec::new(),
            fed_per_day: Vec::new(),
            unread: Unread::default(),
        }))
        .expect(1)
        .mount(&console.pix)
        .await;
    Mock::given(method("GET"))
        .and(path("/operator/sources"))
        .respond_with(ResponseTemplate::new(200).set_body_json(Sources {
            sources: Vec::new(),
            file: None,
        }))
        .expect(1)
        .mount(&console.pix)
        .await;
    let list = console
        .app
        .get("/domains")
        .cookie(SESSION_COOKIE, &session)
        .await;
    list.assert_ok();
    list.assert_inertia()
        .component("Domains/Index")
        .has("domains");
    let page = console
        .app
        .get(format!("/domains/{DOMAIN}"))
        .cookie(SESSION_COOKIE, &session)
        .await;
    page.assert_ok();
    page.assert_inertia().component("Domains/Show").has("page");
}

#[tokio::test]
async fn a_new_domain_posts_its_oid_as_a_urn_and_goes_on_to_it() {
    let console = Console::start().await.expect("the console starts");
    let (session, _) = console.sign_in().await.expect("the steward signs in");
    Mock::given(method("POST"))
        .and(path("/operator/domains"))
        .and(body_partial_json(json!({
            "system": "urn:oid:2.999.10.3",
            "kind": "local",
            "identifier_type": "MR",
            "source_client_id": "synthetic-lab",
            "sensitive": false,
            "reason": "the laboratory joins the index"
        })))
        .respond_with(ResponseTemplate::new(201).set_body_json(domain()))
        .expect(1)
        .mount(&console.pix)
        .await;
    console
        .app
        .post("/domains")
        .form(json!({
            "name": "Synthetic laboratory",
            "system": " 2.999.10.3 ",
            "source": "synthetic-lab",
            "kind": "local",
            "identifier_type": "MR",
            "sensitive": "false",
            "reason": " the laboratory joins the index "
        }))
        .cookie(SESSION_COOKIE, &session)
        .await
        .assert_redirect_to(format!("/domains/{DOMAIN}"));
}

/// Every refusal of a domain form that is about what the form holds: the
/// server's code, the field the form shows it on and the word it is keyed by.
const ON_THE_FORM: [(&str, &str, &str); 5] = [
    ("already-held", "key", "held"),
    ("invalid-request", "key", "unread"),
    ("source-not-admitted", "source", "not-admitted"),
    ("reason-required", "reason", "required"),
    ("retired", "form", "retired"),
];

/// Posts `form` to `address` at a server that refuses with each code, and
/// holds the word the page `back` then shows; `key` names the domain.
async fn refused_on_the_form(address: &str, (asked, back, key): (&str, &str, &str), form: Value) {
    for (code, field, word) in ON_THE_FORM {
        let console = Console::start().await.expect("the console starts");
        let (session, _) = console
            .sign_in_granted(Some("openid __ferropix.admin"))
            .await
            .expect("the administrator signs in");
        Mock::given(method("POST"))
            .and(path(asked))
            .respond_with(refusal(code).expect("a type the server has"))
            .expect(1)
            .mount(&console.pix)
            .await;
        Mock::given(method("GET"))
            .and(path(asked))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({ "domains": [] })))
            .mount(&console.pix)
            .await;
        Mock::given(method("GET"))
            .and(path("/operator/sources"))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({ "sources": [] })))
            .mount(&console.pix)
            .await;
        let answer = console
            .app
            .post(address)
            .header("referer", back)
            .form(form.clone())
            .cookie(SESSION_COOKIE, &session)
            .await;
        answer.assert_status(303);
        answer.assert_redirect_to(back);
        let page = console
            .app
            .get(back)
            .cookie(SESSION_COOKIE, &session)
            .with_cookies_from(&answer)
            .await;
        page.assert_ok();
        let field = if field == "key" { key } else { field };
        page.assert_inertia()
            .equals(&format!("errors.{field}"), word);
    }
}

#[tokio::test]
async fn a_refused_domain_goes_back_to_its_form_with_the_word_on_the_field() {
    refused_on_the_form(
        "/domains",
        ("/operator/domains", "/domains/new", "system"),
        json!({
            "name": "Synthetic laboratory",
            "system": "2.999.10.3",
            "source": "synthetic-lab",
            "kind": "local",
            "identifier_type": "MR",
            "sensitive": "false"
        }),
    )
    .await;
}

#[tokio::test]
async fn a_refused_pseudonym_domain_goes_back_to_its_list_with_the_word_on_the_field() {
    refused_on_the_form(
        "/pseudonym-domains",
        (
            "/operator/pseudonym-domains",
            "/pseudonym-domains",
            "namespace",
        ),
        json!({ "name": "Synthetic study", "namespace": "2.999.40.9" }),
    )
    .await;
}

#[tokio::test]
async fn a_refusal_of_the_person_and_not_of_the_form_keeps_its_status() {
    let console = Console::start().await.expect("the console starts");
    let (session, _) = console.sign_in().await.expect("the steward signs in");
    Mock::given(method("POST"))
        .and(path("/operator/pseudonym-domains"))
        .respond_with(refusal("not-permitted").expect("a type the server has"))
        .mount(&console.pix)
        .await;
    console
        .app
        .post("/pseudonym-domains")
        .form(json!({ "name": "Synthetic study", "namespace": "2.999.40.9" }))
        .cookie(SESSION_COOKIE, &session)
        .await
        .assert_forbidden();
}

#[tokio::test]
async fn a_domain_of_a_kind_or_type_the_form_does_not_offer_answers_422_and_asks_nothing() {
    let console = Console::start().await.expect("the console starts");
    let (session, _) = console.sign_in().await.expect("the steward signs in");
    Mock::given(method("POST"))
        .respond_with(ResponseTemplate::new(201))
        .expect(0)
        .mount(&console.pix)
        .await;
    for (kind, identifier_type) in [("master", "PI"), ("local", "XX")] {
        console
            .app
            .post("/domains")
            .form(json!({
                "name": "X",
                "system": "2.999.10.3",
                "source": "synthetic-lab",
                "kind": kind,
                "identifier_type": identifier_type,
                "sensitive": "false"
            }))
            .cookie(SESSION_COOKIE, &session)
            .await
            .assert_status(422);
    }
}

#[tokio::test]
async fn the_pseudonym_domains_and_one_domain_read_the_server() {
    let console = Console::start().await.expect("the console starts");
    let (session, _) = console.sign_in().await.expect("the steward signs in");
    Mock::given(method("GET"))
        .and(path("/operator/pseudonym-domains"))
        .respond_with(ResponseTemplate::new(200).set_body_json(PseudonymDomains {
            domains: vec![pseudonym_domain()],
        }))
        .expect(1)
        .mount(&console.pix)
        .await;
    Mock::given(method("GET"))
        .and(path(format!(
            "/operator/pseudonym-domains/{PSEUDONYM_DOMAIN}"
        )))
        .respond_with(
            ResponseTemplate::new(200).set_body_json(PseudonymDomainPage {
                domain: pseudonym_domain(),
                added_this_month: 1,
                repointed_this_month: 0,
                subscribers_without: vec![String::from("synthetic-research")],
                latest: Vec::new(),
            }),
        )
        .expect(1)
        .mount(&console.pix)
        .await;
    let list = console
        .app
        .get("/pseudonym-domains")
        .cookie(SESSION_COOKIE, &session)
        .await;
    list.assert_ok();
    list.assert_inertia()
        .component("Pseudonyms/Index")
        .has("domains");
    let page = console
        .app
        .get(format!("/pseudonym-domains/{PSEUDONYM_DOMAIN}"))
        .cookie(SESSION_COOKIE, &session)
        .await;
    page.assert_ok();
    page.assert_inertia()
        .component("Pseudonyms/Show")
        .has("page");
}

#[tokio::test]
async fn a_resolution_goes_on_to_the_person_it_resolves_to() {
    let console = Console::start().await.expect("the console starts");
    let (session, _) = console.sign_in().await.expect("the steward signs in");
    Mock::given(method("POST"))
        .and(path("/operator/pseudonyms/resolve"))
        .and(body_partial_json(json!({
            "namespace": "urn:oid:2.999.40.1",
            "pseudonym": PSEUDONYM,
            "reason": "Re-contact for consent"
        })))
        .respond_with(ResponseTemplate::new(200).set_body_json(Resolution {
            person: String::from(PERSON),
            action: String::from("action-1"),
        }))
        .expect(1)
        .mount(&console.pix)
        .await;
    let resolved = console
        .app
        .post("/pseudonyms/resolve")
        .form(json!({
            "namespace": "urn:oid:2.999.40.1",
            "pseudonym": format!(" {PSEUDONYM} "),
            "reason": " Re-contact for consent "
        }))
        .cookie(SESSION_COOKIE, &session)
        .await;
    resolved.assert_redirect_to(format!("/persons/{PERSON}"));
    assert!(
        !resolved.text().contains(PSEUDONYM),
        "the answer never echoes the pseudonym"
    );
}

#[tokio::test]
async fn a_pseudonym_no_domain_holds_goes_back_with_a_notice() {
    let console = Console::start().await.expect("the console starts");
    let (session, _) = console.sign_in().await.expect("the steward signs in");
    Mock::given(method("POST"))
        .and(path("/operator/pseudonyms/resolve"))
        .respond_with(refusal("not-found").expect("a type the server has"))
        .expect(1)
        .mount(&console.pix)
        .await;
    let answer = console
        .app
        .post("/pseudonyms/resolve")
        .header("referer", "/pseudonym-domains")
        .form(json!({
            "namespace": "urn:oid:2.999.40.1",
            "pseudonym": PSEUDONYM,
            "reason": "Re-contact for consent"
        }))
        .cookie(SESSION_COOKIE, &session)
        .await;
    answer.assert_status(303);
    assert!(
        !answer.text().contains(PSEUDONYM),
        "the answer never echoes the pseudonym"
    );
}

#[tokio::test]
async fn the_new_domain_form_answers_a_steward_without_the_admin_role_403() {
    let console = Console::start().await.expect("the console starts");
    let (session, _) = console.sign_in().await.expect("the steward signs in");
    Mock::given(method("GET"))
        .respond_with(ResponseTemplate::new(200))
        .expect(0)
        .mount(&console.pix)
        .await;
    console
        .app
        .get("/domains/new")
        .cookie(SESSION_COOKIE, &session)
        .await
        .assert_status(403);
}

/// Posts `form` to `address` on a console whose server takes one `verb` of
/// `body` at `at`, and returns the answer.
async fn written(
    (verb, at, body): (&str, String, Value),
    address: String,
    form: Value,
) -> laravel::testing::TestResponse {
    let console = Console::start().await.expect("the console starts");
    let (session, _) = console.sign_in().await.expect("the steward signs in");
    Mock::given(method(verb))
        .and(path(at))
        .and(body_json(body))
        .respond_with(ResponseTemplate::new(200).set_body_json(pseudonym_domain()))
        .expect(1)
        .mount(&console.pix)
        .await;
    let answer = console
        .app
        .post(address)
        .form(form)
        .cookie(SESSION_COOKIE, &session)
        .await;
    console.pix.verify().await;
    answer
}

#[tokio::test]
async fn a_pseudonym_domain_is_changed_and_retired_with_a_reason() {
    for (retire, sent) in [("false", false), ("true", true)] {
        written(
            (
                "PATCH",
                format!("/operator/pseudonym-domains/{PSEUDONYM_DOMAIN}"),
                json!({
                    "name": "Research cohort B",
                    "consumer_client_ids": ["cohort-b", "cohort-c"],
                    "reader_client_ids": ["cohort-query"],
                    "subscriber_client_ids": ["cohort-query"],
                    "retire": sent,
                    "reason": "the study ended",
                }),
            ),
            format!("/pseudonym-domains/{PSEUDONYM_DOMAIN}"),
            json!({
                "name": " Research cohort B ", "recipients": " cohort-b\r\n\r\ncohort-c ",
                "readers": "cohort-query", "subscribers": " cohort-query\r\n",
                "retire": retire, "reason": " the study ended ",
            }),
        )
        .await
        .assert_redirect_to(format!("/pseudonym-domains/{PSEUDONYM_DOMAIN}"));
    }
}

#[tokio::test]
async fn a_new_pseudonym_domain_carries_its_reason() {
    written(
        (
            "POST",
            String::from("/operator/pseudonym-domains"),
            json!({
                "namespace": "urn:oid:2.999.40.1",
                "name": "Research cohort A",
                "consumer_client_ids": [],
                "reader_client_ids": [],
                "subscriber_client_ids": [],
                "reason": "a new study",
            }),
        ),
        String::from("/pseudonym-domains"),
        json!({
            "name": "Research cohort A", "namespace": "2.999.40.1",
            "recipients": "", "reason": "a new study",
        }),
    )
    .await
    .assert_redirect_to(format!("/pseudonym-domains/{PSEUDONYM_DOMAIN}"));
}

#[tokio::test]
async fn a_pseudonym_domain_is_left_with_no_recipient() {
    written(
        (
            "PATCH",
            format!("/operator/pseudonym-domains/{PSEUDONYM_DOMAIN}"),
            json!({
                "name": "Quality registry", "consumer_client_ids": [],
                "reader_client_ids": [],
                "subscriber_client_ids": [],
                "retire": false, "reason": "nobody reads it",
            }),
        ),
        format!("/pseudonym-domains/{PSEUDONYM_DOMAIN}"),
        json!({
            "name": "Quality registry", "recipients": "",
            "retire": "false", "reason": "nobody reads it",
        }),
    )
    .await
    .assert_redirect_to(format!("/pseudonym-domains/{PSEUDONYM_DOMAIN}"));
}
