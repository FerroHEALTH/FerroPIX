// SPDX-FileCopyrightText: Cadasto B.V.
// SPDX-License-Identifier: BUSL-1.1

//! What ITI-119 and the operator's search say of a person that holds another
//! national number than the one asked for, and of a question nobody can be
//! found by (#1235, #1241), over PostgreSQL 19, behind `FERROPIX_E2E`.
//!
//! PDQm 3.2.0 §2:3.119.4.2.2.4 leaves the grade to the Supplier, and FHIR R4
//! `match-grade` says that a `certain` record is "to be automatically
//! considered as a full match". Every name, date and identifier is synthetic.
#![expect(
    clippy::disallowed_types,
    reason = "the test seam: the match's input and answer are JSON values"
)]

use ferropix_operator_api::actions::{Actions, By};
use ferropix_operator_api::patient::Grade;
use ferropix_operator_api::problem::Problem;
use ferropix_operator_api::search::Results;
use ferropix_testkit::containers::e2e_enabled;
use ferropix_testkit::synthetic::{HOSPITAL_DOMAIN, LABORATORY_DOMAIN};
use fhir_types::codec::Value as Document;
use http::{Method, StatusCode, header};
use serde_json::{Value, json};

use super::decisions::fed;
use super::operator::{document, get, post};
use super::pixm::{Answer, Harness, synthetic_seeds};
use super::{BSN_SYSTEM, bsn};

/// Sanne, carrying `identifiers`.
fn sanne(identifiers: &Value) -> Value {
    json!({
        "resourceType": "Patient",
        "identifier": identifiers,
        "name": [{"family": "Wolderink", "given": ["Sanne"]}],
        "gender": "female",
        "birthDate": "1966-08-17",
        "address": [{"postalCode": "9917ZZ"}]
    })
}

/// The identifier `value` in `system`.
fn identifier(system: &str, value: &str) -> Value {
    json!({"system": system, "value": value})
}

/// The synthetic BSN at `index`.
fn number(index: usize) -> String {
    bsn(index).expose().to_owned()
}

/// Feeds Sanne as `value` in `system`, carrying the BSN `national` when given.
async fn feed(harness: &Harness, system: &str, value: &str, national: Option<&str>) {
    let mut identifiers = vec![identifier(system, value)];
    identifiers.extend(national.map(|national| identifier(BSN_SYSTEM, national)));
    let body: Document =
        serde_json::from_value(sanne(&Value::Array(identifiers))).expect("a patient");
    fed(harness, system, value, &body).await;
}

/// Matches `patient`, asking for certain matches alone when `certain`.
pub(super) async fn matched(harness: &Harness, patient: &Value, certain: bool) -> Answer {
    let body = json!({"resourceType": "Parameters", "parameter": [
        {"name": "resource", "resource": patient},
        {"name": "onlyCertainMatches", "valueBoolean": certain}
    ]});
    harness
        .send(
            Method::POST,
            "/fhir/Patient/$match",
            Some(&harness.consumer()),
            &[(header::CONTENT_TYPE, "application/fhir+json")],
            Some(body.to_string()),
        )
        .await
}

/// The grade and the score of each person `answer` holds.
pub(super) fn graded(answer: &Answer) -> Vec<(String, f64)> {
    assert_eq!(StatusCode::OK, answer.status, "{}", answer.body);
    answer.json()["entry"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|entry| entry["resource"]["resourceType"] == "Patient")
        .map(|entry| {
            (
                entry["search"]["extension"][0]["valueCode"]
                    .as_str()
                    .expect("a grade")
                    .to_owned(),
                entry["search"]["score"].as_f64().expect("a score"),
            )
        })
        .collect()
}

#[tokio::test]
async fn a_person_with_another_national_number_is_never_a_certain_match() {
    if !e2e_enabled() {
        return;
    }
    let harness = Harness::start(synthetic_seeds()).await;
    feed(&harness, HOSPITAL_DOMAIN, "H-1", Some(&number(0))).await;
    let same = sanne(&json!([identifier(BSN_SYSTEM, &number(0))]));
    let found = graded(&matched(&harness, &same, true).await);
    assert_eq!(1, found.len(), "the same number is a certain match");
    assert_eq!("certain", found[0].0);
    let other = sanne(&json!([identifier(BSN_SYSTEM, &number(1))]));
    assert!(
        graded(&matched(&harness, &other, true).await).is_empty(),
        "a consumer that acts on a certain match alone gets none"
    );
    let found = graded(&matched(&harness, &other, false).await);
    assert_eq!(1, found.len(), "the person is answered for a review");
    assert_eq!("possible", found[0].0);
    assert!(
        found[0].1 <= harness.matching.possible_at,
        "the score says no more than the grade: {}",
        found[0].1
    );
}

#[tokio::test]
async fn a_number_another_record_of_the_person_holds_counts_too() {
    if !e2e_enabled() {
        return;
    }
    let harness = Harness::start_with(synthetic_seeds(), |settings| {
        settings.matching.auto_link = true;
    })
    .await;
    feed(&harness, HOSPITAL_DOMAIN, "H-1", None).await;
    feed(&harness, LABORATORY_DOMAIN, "L-1", Some(&number(0))).await;
    let other = sanne(&json!([identifier(BSN_SYSTEM, &number(1))]));
    let found = graded(&matched(&harness, &other, false).await);
    assert_eq!(vec!["possible"], grades(&found), "one person, two records");
}

/// The grades of `found`.
pub(super) fn grades(found: &[(String, f64)]) -> Vec<&str> {
    found.iter().map(|(grade, _)| grade.as_str()).collect()
}

#[tokio::test]
async fn a_retired_number_in_the_input_is_no_conflict() {
    if !e2e_enabled() {
        return;
    }
    let harness = Harness::start(synthetic_seeds()).await;
    feed(&harness, HOSPITAL_DOMAIN, "H-1", Some(&number(0))).await;
    let retired = sanne(&json!([
        {"use": "old", "system": BSN_SYSTEM, "value": number(1)}
    ]));
    let found = graded(&matched(&harness, &retired, true).await);
    assert_eq!(vec!["certain"], grades(&found));
}

#[tokio::test]
async fn a_match_on_nothing_a_person_is_found_by_is_refused_and_says_what_it_needs() {
    if !e2e_enabled() {
        return;
    }
    let harness = Harness::start(synthetic_seeds()).await;
    feed(&harness, HOSPITAL_DOMAIN, "H-1", None).await;
    let name = json!({"resourceType": "Patient", "name": [{"family": "Wolderink"}]});
    let answer = matched(&harness, &name, false).await;
    assert_eq!(StatusCode::BAD_REQUEST, answer.status, "{}", answer.body);
    assert!(
        answer.issue().1.contains("family name with a birth date"),
        "{}",
        answer.body
    );
}

#[tokio::test]
async fn a_search_on_a_family_name_alone_is_refused_and_one_on_few_fields_says_so() {
    if !e2e_enabled() {
        return;
    }
    let harness = Harness::start(synthetic_seeds()).await;
    feed(&harness, HOSPITAL_DOMAIN, "H-1", None).await;
    let search = "/operator/search/demographics";
    let refused = post(&harness, search, r#"{"family":"Wolderink"}"#).await;
    assert_eq!(StatusCode::BAD_REQUEST, refused.status, "{}", refused.body);
    let problem: Problem = serde_json::from_str(&refused.body).expect("a problem");
    assert_eq!(Some("too-few-fields"), problem.slug());
    let few = post(
        &harness,
        search,
        r#"{"family":"Wolderink","birth_date":"1966-08-17"}"#,
    )
    .await;
    let few: Results = document(&few, "a search on two fields");
    assert!(few.few_fields, "two fields are few");
    assert_eq!(1, few.total);
    let enough = post(
        &harness,
        search,
        r#"{"family":"Wolderink","given":"Sanne","birth_date":"1966-08-17"}"#,
    )
    .await;
    let enough: Results = document(&enough, "a search on three fields");
    assert!(!enough.few_fields);
    assert_eq!(Some(Grade::Certain), enough.persons[0].grade);
}

#[tokio::test]
async fn the_trail_says_whether_a_steward_or_the_system_linked() {
    if !e2e_enabled() {
        return;
    }
    let harness = Harness::start(synthetic_seeds()).await;
    feed(&harness, HOSPITAL_DOMAIN, "H-1", None).await;
    feed(&harness, LABORATORY_DOMAIN, "L-1", None).await;
    let queued = super::decisions::queue(&harness, "").await;
    let read = super::decisions::candidate(&harness, &queued.rows[0].id).await;
    let link = super::decisions::body("link", &read, "");
    let answer = super::decisions::decide(&harness, &read.id, &link).await;
    assert_eq!(StatusCode::OK, answer.status, "{}", answer.body);
    let trail: Actions = document(&get(&harness, "/operator/actions?kind=link").await, "links");
    let by: Vec<By> = trail.actions.iter().map(|action| action.by).collect();
    assert_eq!(
        vec![By::Person, By::System, By::System],
        by,
        "the steward's link after the two a feed made"
    );
}

#[tokio::test]
async fn any_national_number_finds_its_person_however_it_is_written() {
    if !e2e_enabled() {
        return;
    }
    let harness = Harness::start(synthetic_seeds()).await;
    feed(&harness, HOSPITAL_DOMAIN, "H-1", Some("12345678")).await;
    for written in ["012345678", "12345678", "12.345.678", "0123-45-678"] {
        let searched = harness
            .send(
                Method::GET,
                &format!("/fhir/Patient?identifier={BSN_SYSTEM}%7C{written}"),
                Some(&harness.consumer()),
                &[(header::ACCEPT, "application/fhir+json")],
                None,
            )
            .await;
        assert_eq!(StatusCode::OK, searched.status, "{}", searched.body);
        assert_eq!(1, searched.json()["total"], "{written} is searched");
        let asked = sanne(&json!([identifier(BSN_SYSTEM, written)]));
        let found = graded(&matched(&harness, &asked, true).await);
        assert_eq!(1, found.len(), "{written} is a certain match");
    }
    let other = sanne(&json!([identifier(BSN_SYSTEM, "12345")]));
    assert_eq!(
        Vec::<(String, f64)>::new(),
        graded(&matched(&harness, &other, true).await),
        "a number of five digits is compared too, and is another one"
    );
}
