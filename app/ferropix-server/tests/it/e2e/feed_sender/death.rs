// SPDX-FileCopyrightText: Cadasto B.V.
// SPDX-License-Identifier: BUSL-1.1

//! A death that one Source of a patient reports, while the record of another Source leads
//! (#1420): what ITI-78 and ITI-119 answer, and what a subscriber of ITI-93 gets.
//!
//! FHIR R4 `Patient.deceased[x]` is a modifier element, and no value is no statement on the
//! death. How the records of one person make one `Patient` no specification says: our own
//! design. Every name, date and number is synthetic.

use ferropix_testkit::containers::e2e_enabled;
use ferropix_testkit::synthetic::{HOSPITAL_DOMAIN, LABORATORY_DOMAIN};
use serde_json::{Value, json};

use super::super::match_identifiers::matched;
use super::super::pixm::Harness;
use super::super::several_records::{patient, served};
use super::super::{BSN_SYSTEM, bsn};
use super::pseudonyms::{settled, started, subscribe};

/// A Source of the patient.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum By {
    /// The hospital, under its own number.
    Hospital,
    /// The laboratory, under its own number.
    Laboratory,
    /// The Source of the national number, whose record leads.
    National,
}

/// What each answer states of a death: its name, `deceasedDateTime` and `deceasedBoolean`.
type Told = [(&'static str, Value, Value); 3];

/// When the patient died, as the hospital states it.
const DIED: &str = "2026-12-20";

/// The path the subscriber takes its messages at.
const ROUTE: &str = "/subscriber";

/// Feeds the whole patient with `more` as `by` states it, over ITI-104.
async fn feed(harness: &Harness, by: By, more: &Value) {
    let number = bsn(0);
    let national = (BSN_SYSTEM, number.expose());
    let own = match by {
        By::Hospital => (HOSPITAL_DOMAIN, "H-1"),
        By::Laboratory => (LABORATORY_DOMAIN, "L-1"),
        By::National => national,
    };
    let mut identifiers = vec![own];
    if by != By::National {
        identifiers.push(national);
    }
    let body = serde_json::from_value(patient(&identifiers, more)).expect("a patient");
    let answer = harness.feed(own.0, own.1, &body).await;
    assert!(answer.status.is_success(), "{by:?}: {}", answer.body);
}

/// The one patient `$match` finds by the name, the sex and the birth date.
async fn found(harness: &Harness) -> Value {
    let mut asked = patient(&[], &json!({}));
    // An empty array is no FHIR JSON.
    asked
        .as_object_mut()
        .expect("an object")
        .remove("identifier");
    let answer = matched(harness, &asked, false).await;
    assert!(answer.status.is_success(), "{}", answer.body);
    let answered = answer.json();
    let found: Vec<&Value> = answered["entry"]
        .as_array()
        .into_iter()
        .flatten()
        .map(|entry| &entry["resource"])
        .filter(|resource| resource["resourceType"] == "Patient")
        .collect();
    assert_eq!(1, found.len(), "one patient: {answered}");
    found[0].clone()
}

/// Feeds `reports` in order and returns what ITI-78, ITI-119 and the last message to a
/// subscriber state of the death.
async fn told(reports: &[(By, Value)]) -> Told {
    let (harness, stub) = started().await;
    subscribe(&harness.store, &stub, ROUTE, None).await;
    for (by, more) in reports {
        feed(&harness, *by, more).await;
    }
    settled(&harness, reports.len()).await;
    let requests = stub.received_requests().await.expect("recording is on");
    let last = requests.last().expect("a message");
    let message: Value = serde_json::from_slice(&last.body).expect("a JSON message");
    let sent = message["entry"][1]["resource"]["entry"]
        .as_array()
        .and_then(|entries| entries.last())
        .map(|entry| entry["resource"].clone())
        .expect("a patient in the message");
    assert_eq!("Patient", sent["resourceType"], "{message}");
    [
        ("ITI-78", served(&harness).await),
        ("ITI-119", found(&harness).await),
        ("ITI-93", sent),
    ]
    .map(|(name, patient)| {
        (
            name,
            patient["deceasedDateTime"].clone(),
            patient["deceasedBoolean"].clone(),
        )
    })
}

/// Holds that each answer states the death on [`DIED`].
fn assert_died(told: &Told) {
    let died = ["ITI-78", "ITI-119", "ITI-93"].map(|name| (name, json!(DIED), Value::Null));
    assert_eq!(&died, told);
}

#[tokio::test]
async fn a_death_stays_shown_after_another_source_says_nothing_of_it() {
    if !e2e_enabled() {
        return;
    }
    let phone = json!({"telecom": [{"system": "phone", "value": "+31600000002"}]});
    let reports = [
        (By::Laboratory, json!({})),
        (By::Hospital, json!({"deceasedDateTime": DIED})),
        (By::Laboratory, phone),
    ];
    assert_died(&Box::pin(told(&reports)).await);
}

#[tokio::test]
async fn a_death_is_shown_beside_a_national_record_that_says_nothing_of_it() {
    if !e2e_enabled() {
        return;
    }
    let reports = [
        (By::Hospital, json!({})),
        (By::National, json!({})),
        (By::Hospital, json!({"deceasedDateTime": DIED})),
    ];
    assert_died(&Box::pin(told(&reports)).await);
}

#[tokio::test]
async fn a_death_stays_shown_after_another_source_says_that_the_patient_lives() {
    if !e2e_enabled() {
        return;
    }
    let reports = [
        (By::Hospital, json!({"deceasedDateTime": DIED})),
        (By::Laboratory, json!({"deceasedBoolean": false})),
    ];
    assert_died(&Box::pin(told(&reports)).await);
}

#[tokio::test]
async fn a_source_that_takes_its_report_back_ends_the_death() {
    if !e2e_enabled() {
        return;
    }
    let reports = [
        (By::Hospital, json!({"deceasedDateTime": DIED})),
        (By::Laboratory, json!({})),
        (By::Hospital, json!({"deceasedBoolean": false})),
        (By::Laboratory, json!({})),
    ];
    for (name, date, flag) in Box::pin(told(&reports)).await {
        assert!(date.is_null() && flag != true, "{name}: {date} {flag}");
    }
}
