// SPDX-FileCopyrightText: Cadasto B.V.
// SPDX-License-Identifier: BUSL-1.1

//! A `Patient.gender` outside `administrative-gender`, which FHIR R4 binds it to as
//! required, over ITI-104 and ITI-93 behind `FERROPIX_E2E` (#1347): the patient is
//! refused, so a known sex stays, and the Source is told. FHIR R4 leaves the answer
//! to the server: our own design.
#![expect(
    clippy::disallowed_types,
    reason = "the test seam: the bodies and answers are JSON values"
)]

use ferropix_testkit::containers::e2e_enabled;
use ferropix_testkit::synthetic::HOSPITAL_DOMAIN;
use http::StatusCode;
use serde_json::{Value, json};

use super::pixm::{Answer, Harness, synthetic_seeds};
use super::registry::{
    FHIR_JSON, FIRST, SECOND, bundle, entry, feed, read_patient, refused, with_master,
};

/// Feeds the hospital's H-1, `gender` its gender when one is given.
async fn fed(harness: &Harness, gender: Option<&str>) -> Answer {
    let mut patient = json!({
        "resourceType": "Patient",
        "identifier": [{"system": HOSPITAL_DOMAIN, "value": "H-1"}],
        "name": [{"family": "Zandvliet", "given": ["Mira"]}],
        "birthDate": "1961-04-12"
    });
    if let Some(gender) = gender {
        patient["gender"] = json!(gender);
    }
    let body = serde_json::from_value(patient).expect("a patient");
    harness.feed(HOSPITAL_DOMAIN, "H-1", &body).await
}

/// The gender of the newest version the store holds.
async fn newest(harness: &Harness) -> Option<String> {
    sqlx::query_scalar(
        "SELECT demographics->>'gender' FROM pix.source_record_version
         ORDER BY version DESC LIMIT 1",
    )
    .fetch_one(harness.store.pool())
    .await
    .expect("a version")
}

#[tokio::test]
async fn iti_104_refuses_a_gender_that_is_none_and_keeps_the_known_one() {
    if !e2e_enabled() {
        return;
    }
    let harness = Harness::start(synthetic_seeds()).await;
    let first = fed(&harness, Some("female")).await;
    assert_eq!(StatusCode::CREATED, first.status, "{}", first.body);
    let answer = fed(&harness, Some("VROUW")).await;
    assert_eq!(
        StatusCode::UNPROCESSABLE_ENTITY,
        answer.status,
        "{}",
        answer.body
    );
    assert_eq!("code-invalid", answer.issue().0);
    assert!(!answer.body.contains("VROUW"), "no value is told");
    assert_eq!(Some("female"), newest(&harness).await.as_deref());
    let without = fed(&harness, None).await;
    assert_eq!(StatusCode::OK, without.status, "{}", without.body);
    assert_eq!(None, newest(&harness).await, "a revision states the whole");
}

#[tokio::test]
async fn iti_93_refuses_the_one_patient_whose_gender_is_none() {
    if !e2e_enabled() {
        return;
    }
    let harness = Harness::start(with_master()).await;
    let ids = [
        ("ex-patient-create1", FIRST),
        ("ex-patient-create2", SECOND),
    ];
    let mut message: Value = bundle("Create", &ids);
    message["entry"][1]["resource"]["entry"][0]["resource"]["gender"] = json!("VROUW");
    let answer = feed(&harness, &message, FHIR_JSON).await;
    let told = refused(&answer);
    let first = told.first().expect("an issue");
    assert!(first.0.starts_with(&entry(0)), "{first:?}");
    assert_eq!("code-invalid", first.1);
    assert!(!answer.body.contains("VROUW"), "no value is told");
    let held = [FIRST, SECOND].map(|id| read_patient(&harness, id));
    let [first, second] = held;
    assert_eq!(StatusCode::NOT_FOUND, first.await.status);
    assert_eq!(StatusCode::OK, second.await.status, "the other is applied");
}
