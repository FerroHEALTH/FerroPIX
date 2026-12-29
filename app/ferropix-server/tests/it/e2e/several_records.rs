// SPDX-FileCopyrightText: Cadasto B.V.
// SPDX-License-Identifier: BUSL-1.1

//! What a person of several records shows, behind `FERROPIX_E2E`: what the master
//! identity alone states stays beside the record that leads (#1343, PMIR 1.6.0
//! §2:3.93.4.1.3), and a person is inactive when each Source says so of its record
//! (#1340, FHIR R4 `Patient.active`).
//!
//! Every name, date and identifier is synthetic.
#![expect(
    clippy::disallowed_types,
    reason = "the test seam: the bodies and answers are JSON values"
)]

use ferropix_testkit::containers::e2e_enabled;
use ferropix_testkit::synthetic::{HOSPITAL_DOMAIN, LABORATORY_DOMAIN};
use http::{Method, StatusCode};
use serde_json::{Value, json};

use super::pixm::{Harness, synthetic_seeds};
use super::registry::{FHIR_JSON, SECOND, feed, read_patient, with_master};
use super::told::{on, outcome, vendored, warned};
use super::undone::owner;
use super::{BSN_SYSTEM, bsn};

/// The `Patient` every Source of a case states, `more` over it.
fn patient(identifiers: &[(&str, &str)], more: &Value) -> Value {
    let listed: Vec<Value> = identifiers
        .iter()
        .map(|(system, value)| json!({"system": system, "value": value}))
        .collect();
    let mut patient = json!({
        "resourceType": "Patient",
        "identifier": listed,
        "name": [{"family": "Zandvliet", "given": ["Mira"]}],
        "gender": "female",
        "birthDate": "1987-11-30"
    });
    let members = patient.as_object_mut().expect("an object");
    members.extend(more.as_object().expect("an object").clone());
    patient
}

/// Feeds the master identity [`SECOND`] of the patient with `more`, and returns the
/// warnings.
async fn master(harness: &Harness, more: &Value) -> Vec<(String, String)> {
    let mut message = vendored("Create");
    let entries = message["entry"][1]["resource"]["entry"]
        .as_array_mut()
        .expect("entries");
    entries.remove(0);
    let mut stated = patient(&[(BSN_SYSTEM, bsn(0).expose())], more);
    stated["id"] = json!(SECOND);
    entries[0]["resource"] = stated;
    let answer = feed(harness, &message, FHIR_JSON).await;
    let (code, warnings) = outcome(&answer);
    assert_eq!("ok", code, "{}", answer.body);
    warnings
}

/// Feeds `value` of `system`, with the BSN, and returns the warnings.
async fn source(harness: &Harness, own: (&str, &str), more: &Value) -> Vec<(String, String)> {
    let number = bsn(0);
    let stated = patient(&[own, (BSN_SYSTEM, number.expose())], more);
    let body = serde_json::from_value(stated).expect("a patient");
    let answer = harness.feed(own.0, own.1, &body).await;
    assert!(answer.status.is_success(), "{}", answer.body);
    warned(&answer.json()["issue"])
}

/// The person of the hospital's `H-1`, as ITI-78 serves it.
async fn served(harness: &Harness) -> Value {
    let person = owner(harness, HOSPITAL_DOMAIN, "H-1").await;
    let id = person[0].trim_start_matches("Patient/");
    let read = read_patient(harness, id).await;
    assert_eq!(StatusCode::OK, read.status, "{}", read.body);
    read.json()
}

/// How many patients `query` of ITI-78 finds.
async fn found(harness: &Harness, query: &str) -> usize {
    let uri = format!("/fhir/Patient?{query}");
    let answer = harness
        .send(Method::GET, &uri, Some(&harness.consumer()), &[], None)
        .await;
    assert_eq!(StatusCode::OK, answer.status, "{}", answer.body);
    answer.json()["entry"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|entry| entry["resource"]["resourceType"] == "Patient")
        .count()
}

/// The hospital's record.
const HOSPITAL: (&str, &str) = (HOSPITAL_DOMAIN, "H-1");

#[tokio::test]
async fn what_the_master_identity_alone_states_stays_beside_a_later_record() {
    if !e2e_enabled() {
        return;
    }
    let harness = Harness::start(with_master()).await;
    let mother = json!({"other": {"reference": "RelatedPerson/mom"}, "type": "seealso"});
    let more = json!({
        "link": [mother],
        "contact": [{"name": {"family": "Proefsma"}}],
        "telecom": [{"system": "phone", "value": "+31600000001"}],
        "address": [{"city": "Voorbeeldstad"}],
        "deceasedDateTime": "2026-12-01"
    });
    let told = master(&harness, &more).await;
    assert!(told.is_empty(), "it is kept: {told:?}");
    let hospital = json!({
        "telecom": [{"system": "phone", "value": "+31600000002"}],
        "deceasedBoolean": false
    });
    source(&harness, HOSPITAL, &hospital).await;
    let shown = served(&harness).await;
    assert_eq!(SECOND, shown["id"], "one person");
    assert_eq!(json!([mother]), shown["link"]);
    assert_eq!("Proefsma", shown["contact"][0]["name"]["family"]);
    assert_eq!("Voorbeeldstad", shown["address"][0]["city"]);
    assert_eq!(
        hospital["telecom"], shown["telecom"],
        "the later word leads"
    );
    assert_eq!(json!(false), shown["deceasedBoolean"]);
    assert!(shown["deceasedDateTime"].is_null(), "one word on the death");
    assert_eq!(1, found(&harness, "address-city=Voorbeeldstad").await);
    assert_eq!(1, found(&harness, "telecom=%2B31600000002").await);
    assert_eq!(0, found(&harness, "telecom=%2B31600000001").await);

    let moved = json!({"address": [{"city": "Elders"}]});
    source(&harness, HOSPITAL, &moved).await;
    let shown = served(&harness).await;
    assert_eq!("Elders", shown["address"][0]["city"]);
    assert_eq!(
        more["telecom"], shown["telecom"],
        "left out by the hospital"
    );
    assert_eq!(0, found(&harness, "address-city=Voorbeeldstad").await);
    assert_eq!(1, found(&harness, "telecom=%2B31600000001").await);
}

#[tokio::test]
async fn a_record_that_is_the_only_one_is_inactive_when_its_source_says_so() {
    if !e2e_enabled() {
        return;
    }
    let harness = Harness::start(synthetic_seeds()).await;
    let inactive = json!({"active": false});
    source(&harness, HOSPITAL, &json!({"active": true})).await;
    assert_eq!(json!(true), served(&harness).await["active"]);
    let told = source(&harness, HOSPITAL, &inactive).await;
    assert!(told.is_empty(), "{told:?}");
    assert_eq!(json!(false), served(&harness).await["active"]);
    let family = "family=Zandvliet";
    assert_eq!(1, found(&harness, &format!("{family}&active=false")).await);
    assert_eq!(0, found(&harness, &format!("{family}&active=true")).await);
    source(&harness, HOSPITAL, &json!({})).await;
    assert_eq!(json!(true), served(&harness).await["active"]);
    assert_eq!(1, found(&harness, &format!("{family}&active=true")).await);
}

#[tokio::test]
async fn a_source_whose_patient_another_one_uses_is_told_that_it_stays_active() {
    if !e2e_enabled() {
        return;
    }
    let harness = Harness::start(synthetic_seeds()).await;
    let laboratory = (LABORATORY_DOMAIN, "L-1");
    source(&harness, HOSPITAL, &json!({})).await;
    source(&harness, laboratory, &json!({})).await;
    let inactive = json!({"active": false});
    let told = (
        String::from("Patient.active"),
        String::from("business-rule"),
    );
    assert_eq!(vec![told], source(&harness, laboratory, &inactive).await);
    let person = owner(&harness, HOSPITAL_DOMAIN, "H-1").await;
    assert_eq!(
        person,
        owner(&harness, LABORATORY_DOMAIN, "L-1").await,
        "it merges nothing and parts nobody"
    );
    assert_eq!(json!(true), served(&harness).await["active"]);
    let told = source(&harness, HOSPITAL, &inactive).await;
    assert!(told.is_empty(), "{told:?}");
    assert_eq!(
        json!(false),
        served(&harness).await["active"],
        "both say so"
    );
}

#[tokio::test]
async fn an_iti_93_source_is_told_that_its_inactive_identity_stays_active() {
    if !e2e_enabled() {
        return;
    }
    let harness = Harness::start(with_master()).await;
    let inactive = json!({"active": false});
    let told = master(&harness, &inactive).await;
    assert!(told.is_empty(), "it alone: {told:?}");
    let read = read_patient(&harness, SECOND).await;
    assert_eq!(json!(false), read.json()["active"]);
    source(&harness, HOSPITAL, &json!({})).await;
    assert_eq!(json!(true), served(&harness).await["active"]);
    assert_eq!(
        vec![on(0, "", "business-rule")],
        master(&harness, &inactive).await
    );
}
