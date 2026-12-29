// SPDX-FileCopyrightText: Cadasto B.V.
// SPDX-License-Identifier: BUSL-1.1

//! A birth order or a sex that a Source of FHIR states and that is not read (#1350),
//! behind `FERROPIX_E2E`: it is not the same as none, so two children of one birth
//! stay two over ITI-104 and ITI-93, and the Source is told. The cases of ITI-8 are in
//! `hl7v2::unread`. Every name, date and identifier is synthetic.
#![expect(
    clippy::disallowed_types,
    reason = "the test seam: the bodies and answers are JSON values"
)]

use ferropix_server::store::unconfirmed::unconfirmed;
use ferropix_testkit::containers::e2e_enabled;
use ferropix_testkit::synthetic::{HOSPITAL_DOMAIN, LABORATORY_DOMAIN};
use serde_json::{Value, json};

use super::pixm::{Harness, synthetic_seeds};
use super::registry::{FHIR_JSON, FIRST, feed, read_patient, with_master};
use super::told::{on, outcome, vendored, warned};
use super::undone::owner;
use super::{BSN_SYSTEM, bsn};

/// No warning.
const NOTHING: [(String, String); 0] = [];

/// The element of a value its sender could not give, by FHIR R4's own extension.
fn absent() -> Value {
    json!({"extension": [{
        "url": "http://hl7.org/fhir/StructureDefinition/data-absent-reason",
        "valueCode": "error"
    }]})
}

/// An unnamed child of one birth, under the one number typed for both, with `said`.
fn child(own: Option<(&str, &str)>, said: &Value) -> Value {
    let mut identifiers = vec![json!({"system": BSN_SYSTEM, "value": bsn(0).expose()})];
    if let Some((system, value)) = own {
        identifiers.insert(0, json!({"system": system, "value": value}));
    }
    let mut patient = json!({
        "resourceType": "Patient",
        "identifier": identifiers,
        "name": [{"family": "Wolderink", "given": ["Baby"]}],
        "birthDate": "2026-12-20"
    });
    for (name, value) in said.as_object().expect("members") {
        patient[name] = value.clone();
    }
    patient
}

/// Feeds [`child`] as `value` of `system` and returns the warnings.
async fn fed(harness: &Harness, system: &str, value: &str, said: &Value) -> Vec<(String, String)> {
    let body = serde_json::from_value(child(Some((system, value)), said)).expect("a patient");
    let answer = harness.feed(system, value, &body).await;
    assert!(answer.status.is_success(), "{}", answer.body);
    warned(&answer.json()["issue"])
}

/// Whether the hospital's H-1 and the laboratory's L-1 are one person.
async fn joined(harness: &Harness) -> bool {
    owner(harness, HOSPITAL_DOMAIN, "H-1").await == owner(harness, LABORATORY_DOMAIN, "L-1").await
}

#[tokio::test]
async fn iti_104_joins_no_twins_by_an_order_that_is_not_read() {
    if !e2e_enabled() {
        return;
    }
    let told = |element: &str| vec![(element.to_owned(), String::from("value"))];
    let none = json!({});
    for (said, other, element) in [
        (
            json!({"multipleBirthInteger": 0}),
            &none,
            "Patient.multipleBirth",
        ),
        (
            json!({"multipleBirthInteger": 0}),
            &json!({"multipleBirthBoolean": false}),
            "Patient.multipleBirth",
        ),
        (
            json!({"_multipleBirthInteger": absent()}),
            &none,
            "Patient.multipleBirth",
        ),
        (
            json!({"_gender": absent()}),
            &json!({"gender": "male"}),
            "Patient.gender",
        ),
    ] {
        let harness = Harness::start(synthetic_seeds()).await;
        assert_eq!(
            told(element),
            fed(&harness, HOSPITAL_DOMAIN, "H-1", &said).await
        );
        assert_eq!(
            NOTHING,
            *fed(&harness, LABORATORY_DOMAIN, "L-1", other).await
        );
        assert!(!joined(&harness).await, "{said} beside {other}");
    }
}

#[tokio::test]
async fn iti_104_still_joins_records_that_state_nothing_or_say_that_nothing_is_known() {
    if !e2e_enabled() {
        return;
    }
    let mut unknown = absent();
    unknown["extension"][0]["valueCode"] = json!("unknown");
    for said in [
        json!({}),
        json!({"_multipleBirthBoolean": unknown, "gender": "unknown"}),
    ] {
        let harness = Harness::start(synthetic_seeds()).await;
        let boy = json!({"gender": "male"});
        assert_eq!(NOTHING, *fed(&harness, HOSPITAL_DOMAIN, "H-1", &boy).await);
        assert_eq!(
            NOTHING,
            *fed(&harness, LABORATORY_DOMAIN, "L-1", &said).await
        );
        assert!(joined(&harness).await, "{said}");
    }
}

#[tokio::test]
async fn iti_93_joins_no_twins_by_an_order_that_is_not_read() {
    if !e2e_enabled() {
        return;
    }
    let harness = Harness::start(with_master()).await;
    assert_eq!(
        NOTHING,
        *fed(&harness, HOSPITAL_DOMAIN, "H-1", &json!({})).await
    );
    let mut message = vendored("Create");
    let mut twin = child(None, &json!({"multipleBirthInteger": 0}));
    twin["id"] = json!(FIRST);
    message["entry"][1]["resource"]["entry"][0]["resource"] = twin;
    let answer = feed(&harness, &message, FHIR_JSON).await;
    assert_eq!(
        (String::from("ok"), vec![on(0, "", "value")]),
        outcome(&answer),
        "{}",
        answer.body
    );
    let master = format!("Patient/{FIRST}");
    assert!(
        !owner(&harness, HOSPITAL_DOMAIN, "H-1")
            .await
            .contains(&master),
        "the hospital's child is not the master identity's"
    );
    let served = read_patient(&harness, FIRST).await.json();
    assert_eq!(0, served["multipleBirthInteger"], "served as it was sent");
}

#[tokio::test]
async fn a_person_joined_before_a_record_of_it_states_an_order_that_is_not_read_is_listed() {
    if !e2e_enabled() {
        return;
    }
    let harness = Harness::start(synthetic_seeds()).await;
    fed(&harness, HOSPITAL_DOMAIN, "H-1", &json!({})).await;
    fed(&harness, LABORATORY_DOMAIN, "L-1", &json!({})).await;
    assert!(joined(&harness).await);
    assert_eq!(
        0,
        unconfirmed(&harness.store).await.expect("it reads").len()
    );
    fed(
        &harness,
        LABORATORY_DOMAIN,
        "L-1",
        &json!({"multipleBirthInteger": 0}),
    )
    .await;
    assert!(joined(&harness).await, "nothing is undone by itself");
    assert_eq!(
        1,
        unconfirmed(&harness.store).await.expect("it reads").len()
    );
}
