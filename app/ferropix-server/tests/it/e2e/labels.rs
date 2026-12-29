// SPDX-FileCopyrightText: Cadasto B.V.
// SPDX-License-Identifier: BUSL-1.1

//! The security labels of a patient (#1341), behind `FERROPIX_E2E`: a label a
//! Source states is served with the `Patient` in ITI-78, ITI-119 and ITI-93, the
//! labels of all Sources together, and it keeps nobody from reading the patient
//! (FHIR R4 `Resource.meta.security`; the union is our own design).
//!
//! Every name, date and identifier is synthetic.
#![expect(
    clippy::disallowed_types,
    reason = "the test seam: the bodies and answers are JSON values"
)]

use ferropix_server::feed::Feeder;
use ferropix_server::feed::master::MasterChange;
use ferropix_server::store::outbox::{self, Wake};
use ferropix_testkit::containers::e2e_enabled;
use ferropix_testkit::synthetic::{HOSPITAL_DOMAIN, LABORATORY_DOMAIN};
use fhir_types::codec::Value as Document;
use http::{Method, StatusCode, header};
use secrecy::ExposeSecret as _;
use serde_json::{Value, json};

use super::feed_sender::{FIRST, MASTER, context, feeding, person, subscribe, with_master};
use super::match_identifiers::matched;
use super::pixm::{Harness, synthetic_seeds};
use super::registry::FHIR_JSON;
use super::undone::owner;
use super::{BSN_SYSTEM, bsn, feeds};

/// The code system of v3 Confidentiality.
const CONFIDENTIALITY: &str = "http://terminology.hl7.org/CodeSystem/v3-Confidentiality";

/// The one patient of these cases as `value` of `system`, labelled with `codes`.
fn labelled(system: &str, value: &str, codes: &[&str]) -> Value {
    let security: Vec<Value> = codes
        .iter()
        .map(|code| json!({"system": CONFIDENTIALITY, "code": code}))
        .collect();
    let mut patient = json!({
        "resourceType": "Patient",
        "identifier": [
            {"system": system, "value": value},
            {"system": BSN_SYSTEM, "value": bsn(81).expose()}
        ],
        "name": [{"family": "Zandvliet", "given": ["Mira"]}],
        "gender": "female",
        "birthDate": "1950-01-02"
    });
    if !security.is_empty() {
        patient["meta"] = json!({"security": security});
    }
    patient
}

/// Feeds [`labelled`] by ITI-104.
async fn fed(harness: &Harness, system: &str, value: &str, codes: &[&str]) {
    let patient: Document =
        serde_json::from_value(labelled(system, value, codes)).expect("a patient");
    let answer = harness.feed(system, value, &patient).await;
    assert!(answer.status.is_success(), "{}", answer.body);
}

/// The codes of the labels of `patient`, sorted.
fn codes(patient: &Value) -> Vec<String> {
    let mut codes: Vec<String> = patient["meta"]["security"]
        .as_array()
        .into_iter()
        .flatten()
        .map(|label| {
            assert_eq!(CONFIDENTIALITY, label["system"]);
            label["code"].as_str().unwrap_or_default().to_owned()
        })
        .collect();
    codes.sort();
    codes
}

/// The labels the person of the hospital's `H-1` is read with.
async fn served(harness: &Harness) -> Vec<String> {
    let person = owner(harness, HOSPITAL_DOMAIN, "H-1").await;
    let answer = harness
        .send(
            Method::GET,
            &format!("/fhir/{}", person[0]),
            Some(&harness.consumer()),
            &[(header::ACCEPT, FHIR_JSON)],
            None,
        )
        .await;
    assert_eq!(StatusCode::OK, answer.status, "{}", answer.body);
    codes(&answer.json())
}

/// A harness that holds the patient of two Sources in one person, the
/// hospital's labelled with `hospital` and the laboratory's with `laboratory`.
async fn two_sources(hospital: &[&str], laboratory: &[&str]) -> Harness {
    let harness = Harness::start(synthetic_seeds()).await;
    fed(&harness, HOSPITAL_DOMAIN, "H-1", hospital).await;
    fed(&harness, LABORATORY_DOMAIN, "L-1", laboratory).await;
    assert_eq!(
        owner(&harness, HOSPITAL_DOMAIN, "H-1").await,
        owner(&harness, LABORATORY_DOMAIN, "L-1").await,
        "one person"
    );
    harness
}

#[tokio::test]
async fn a_label_is_served_and_keeps_no_consumer_from_the_patient() {
    if !e2e_enabled() {
        return;
    }
    let harness = Harness::start(synthetic_seeds()).await;
    fed(&harness, HOSPITAL_DOMAIN, "H-1", &["R"]).await;
    assert_eq!(vec!["R"], served(&harness).await);
}

#[tokio::test]
async fn a_match_answers_the_patient_with_its_label() {
    if !e2e_enabled() {
        return;
    }
    let harness = Harness::start(synthetic_seeds()).await;
    fed(&harness, HOSPITAL_DOMAIN, "H-1", &["V"]).await;
    let asked = labelled(HOSPITAL_DOMAIN, "H-1", &[]);
    let answer = matched(&harness, &asked, false).await;
    assert_eq!(StatusCode::OK, answer.status, "{}", answer.body);
    assert_eq!(vec!["V"], codes(&answer.json()["entry"][0]["resource"]));
}

#[tokio::test]
async fn the_labels_of_two_sources_are_served_together() {
    if !e2e_enabled() {
        return;
    }
    let harness = two_sources(&["R"], &["V"]).await;
    assert_eq!(vec!["R", "V"], served(&harness).await);
}

#[tokio::test]
async fn a_source_without_a_label_takes_none_away() {
    if !e2e_enabled() {
        return;
    }
    let harness = two_sources(&["R"], &[]).await;
    assert_eq!(vec!["R"], served(&harness).await);
}

#[tokio::test]
async fn one_label_of_two_sources_is_served_once() {
    if !e2e_enabled() {
        return;
    }
    let harness = two_sources(&["R"], &["R"]).await;
    assert_eq!(vec!["R"], served(&harness).await);
}

#[tokio::test]
async fn a_revision_that_changes_a_label_alone_is_served_for_either_source() {
    if !e2e_enabled() {
        return;
    }
    let harness = two_sources(&[], &[]).await;
    assert_eq!(Vec::<String>::new(), served(&harness).await);
    fed(&harness, LABORATORY_DOMAIN, "L-1", &["R"]).await;
    assert_eq!(vec!["R"], served(&harness).await, "the laboratory's");
    fed(&harness, HOSPITAL_DOMAIN, "H-1", &["V"]).await;
    assert_eq!(vec!["R", "V"], served(&harness).await, "the hospital's");
}

#[tokio::test]
async fn a_source_that_states_another_label_lifts_its_own_alone() {
    if !e2e_enabled() {
        return;
    }
    let harness = two_sources(&["R"], &["V"]).await;
    fed(&harness, HOSPITAL_DOMAIN, "H-1", &["N"]).await;
    assert_eq!(vec!["N", "V"], served(&harness).await);
}

#[tokio::test]
async fn a_revision_that_states_no_label_leaves_the_one_the_source_stated() {
    if !e2e_enabled() {
        return;
    }
    let harness = Harness::start(synthetic_seeds()).await;
    fed(&harness, HOSPITAL_DOMAIN, "H-1", &["R"]).await;
    for _ in 0..2 {
        fed(&harness, HOSPITAL_DOMAIN, "H-1", &[]).await;
        assert_eq!(vec!["R"], served(&harness).await);
    }
}

#[tokio::test]
async fn a_subscriber_is_sent_the_label_of_a_master_identity() {
    if !e2e_enabled() {
        return;
    }
    let harness = Harness::start(with_master()).await;
    let store = feeding(&harness, 3, &Wake::default());
    subscribe(&store, "Patient", "https://subscriber.example.org/pmir").await;
    let feeder = feeds::Fed::with(Feeder::new(store.clone(), &harness.matching), &store);
    let mut patient = labelled(MASTER, FIRST, &["R"]);
    patient["id"] = json!(FIRST);
    patient["identifier"] = json!([{"system": BSN_SYSTEM, "value": bsn(81).expose()}]);
    let document: Document = serde_json::from_value(patient).expect("a patient");
    let patient = ferropix_server::store::demographics::patient(
        &serde_json::to_string(&document).expect("JSON"),
    )
    .expect("a Patient");
    feeder
        .master(
            MasterChange::Create,
            MASTER,
            person(FIRST),
            &patient,
            &context(),
        )
        .await
        .expect("created");
    let sent = outbox::claim(&store, 10, outbox::LEASE)
        .await
        .expect("the outbox reads");
    assert_eq!(1, sent.len(), "one message");
    let message: Value =
        serde_json::from_str(sent[0].payload.expose_secret()).expect("a JSON message");
    assert_eq!(
        vec!["R"],
        codes(&message["entry"][1]["resource"]["entry"][0]["resource"])
    );
}
