// SPDX-FileCopyrightText: Cadasto B.V.
// SPDX-License-Identifier: BUSL-1.1

//! The end of the number a record is fed under, in an authoritative domain (#1374),
//! behind `FERROPIX_E2E`: it stops the finding, keeps the record, and the next patient
//! fed under the number is a patient of their own.
//!
//! FHIR R4 `Identifier.period` is the "time period during which identifier is/was valid
//! for use". Every name, date and identifier is synthetic.
#![expect(
    clippy::disallowed_types,
    reason = "the test seam: the bodies and answers are JSON values"
)]

use ferropix_testkit::containers::e2e_enabled;
use ferropix_testkit::synthetic::HOSPITAL_DOMAIN;
use http::{Method, StatusCode};
use jiff::tz::Offset;
use jiff::{SignedDuration, Timestamp};
use serde_json::{Value, json};

use super::new_year::{Clock, asked, at, searched};
use super::periods::{fed, valid};
use super::pixm::{Harness, synthetic_seeds};
use super::told::warned;
use super::undone::owner;
use super::{BSN_SYSTEM, assert_blocks_mirror, bsn};

/// Feeds the patient `given` under `value` of `system`, valid for `period`, and returns
/// the warnings.
pub(super) async fn under(
    harness: &Harness,
    (system, value): (&str, &str),
    given: &str,
    period: &Value,
) -> Vec<(String, String)> {
    let patient = json!({
        "resourceType": "Patient",
        "identifier": [valid(system, value, period)],
        "name": [{"family": "Zandvliet", "given": [given]}],
        "gender": "female",
        "birthDate": if given == "Mira" { "1950-01-02" } else { "1987-11-30" }
    });
    let body = serde_json::from_value(patient).expect("a patient");
    let answer = harness.feed(system, value, &body).await;
    assert!(answer.status.is_success(), "{}", answer.body);
    warned(&answer.json()["issue"])
}

/// Holds that a message got no warning.
fn silent(told: &[(String, String)]) {
    assert!(told.is_empty(), "{told:?}");
}

/// The patient ITI-78 answers for the given name `given`, the only one.
pub(super) async fn named(harness: &Harness, given: &str) -> Value {
    let uri = format!("/fhir/Patient?family=Zandvliet&given={given}");
    let answer = harness
        .send(Method::GET, &uri, Some(&harness.consumer()), &[], None)
        .await;
    assert_eq!(StatusCode::OK, answer.status, "{}", answer.body);
    let found: Vec<Value> = answer.json()["entry"]
        .as_array()
        .into_iter()
        .flatten()
        .map(|entry| entry["resource"].clone())
        .filter(|resource| resource["resourceType"] == "Patient")
        .collect();
    assert_eq!(1, found.len(), "{given}: {}", answer.body);
    found[0].clone()
}

/// The reference ITI-83 names `patient` by.
pub(super) fn reference(patient: &Value) -> Vec<String> {
    vec![format!(
        "Patient/{}",
        patient["id"].as_str().expect("an id")
    )]
}

/// The BSN at `0` as `patient` holds it.
pub(super) fn number_of(patient: &Value) -> Value {
    patient["identifier"]
        .as_array()
        .expect("identifiers")
        .iter()
        .find(|identifier| identifier["system"] == BSN_SYSTEM)
        .expect("the number stays on the record")
        .clone()
}

/// A period that ended long ago.
pub(super) fn ended() -> Value {
    json!({"end": "2020-01-31"})
}

#[tokio::test]
async fn the_end_of_the_number_a_record_is_fed_under_stops_the_finding_and_keeps_the_patient() {
    if !e2e_enabled() {
        return;
    }
    let harness = Harness::start(synthetic_seeds()).await;
    let number = bsn(0);
    let period = json!({"end": "2999-12-31"});
    let told = under(&harness, (BSN_SYSTEM, number.expose()), "Mira", &period).await;
    assert!(told.is_empty(), "{told:?}");
    let person = owner(&harness, BSN_SYSTEM, number.expose()).await;
    let mut clock = Clock::of(&harness);
    for (moment, found) in [
        ("2999-12-31T09:30:00Z", true),
        ("3000-01-01T12:30:00Z", false),
    ] {
        clock.to(at(moment)).await;
        let status = asked(&harness, 0).await.status;
        let expected = if found {
            StatusCode::OK
        } else {
            StatusCode::NOT_FOUND
        };
        assert_eq!(expected, status, "{moment}");
        assert_eq!(
            usize::from(found),
            searched(&harness, 0).await.len(),
            "{moment}"
        );
        let mira = named(&harness, "Mira").await;
        assert_eq!(person, reference(&mira), "{moment}: found by name");
        let held = number_of(&mira);
        assert_eq!(period, held["period"], "{moment}");
        assert_eq!(!found, held["use"] == "old", "{moment}: {held}");
    }
    assert_blocks_mirror(harness.store.pool(), "the end of an own number").await;
}

#[tokio::test]
async fn an_ended_number_finds_the_patient_who_carries_it_and_not_the_one_fed_under_it() {
    if !e2e_enabled() {
        return;
    }
    let harness = Harness::start(synthetic_seeds()).await;
    let number = bsn(0);
    let period = json!({"end": "2999-12-31"});
    under(&harness, (BSN_SYSTEM, number.expose()), "Mira", &period).await;
    let next = [valid(
        BSN_SYSTEM,
        number.expose(),
        &json!({"start": "3000-01-01"}),
    )];
    fed(&harness, (HOSPITAL_DOMAIN, "H-1", "Ilse"), &next).await;
    let mira = reference(&named(&harness, "Mira").await);
    let ilse = owner(&harness, HOSPITAL_DOMAIN, "H-1").await;
    assert_ne!(mira, ilse);
    let mut clock = Clock::of(&harness);
    clock.to(at("2999-12-31T09:30:00Z")).await;
    assert_eq!(mira, owner(&harness, BSN_SYSTEM, number.expose()).await);
    clock.to(at("3000-01-01T06:30:00Z")).await;
    assert_eq!(
        StatusCode::CONFLICT,
        asked(&harness, 0).await.status,
        "nobody is picked"
    );
    assert_eq!(2, searched(&harness, 0).await.len());
    clock.to(at("3000-01-01T12:30:00Z")).await;
    assert_eq!(ilse, owner(&harness, BSN_SYSTEM, number.expose()).await);
    assert_eq!(1, searched(&harness, 0).await.len());
}

#[tokio::test]
async fn another_patient_fed_under_an_ended_number_writes_over_nobody() {
    if !e2e_enabled() {
        return;
    }
    let harness = Harness::start(synthetic_seeds()).await;
    let number = bsn(0);
    let own = (BSN_SYSTEM, number.expose());
    let told = under(&harness, own, "Mira", &ended()).await;
    assert_eq!(1, told.len(), "its Source is told: {told:?}");
    assert_eq!(StatusCode::NOT_FOUND, asked(&harness, 0).await.status);
    let before = named(&harness, "Mira").await;

    let told = under(&harness, own, "Ilse", &json!({"start": "2020-02-01"})).await;
    assert_eq!(
        1,
        told.len(),
        "its Source is told of the new patient: {told:?}"
    );
    let ilse = named(&harness, "Ilse").await;
    assert_ne!(before["id"], ilse["id"], "two patients");
    assert_eq!("1987-11-30", ilse["birthDate"]);
    assert_eq!(reference(&ilse), owner(&harness, own.0, own.1).await);
    let after = named(&harness, "Mira").await;
    assert_eq!(before["id"], after["id"]);
    assert_eq!("1950-01-02", after["birthDate"]);
    assert_eq!("old", number_of(&after)["use"]);

    silent(&under(&harness, own, "Ilse", &json!({"start": "2020-02-01"})).await);
    assert_eq!(
        ilse["id"],
        named(&harness, "Ilse").await["id"],
        "a revision"
    );
    assert_blocks_mirror(harness.store.pool(), "a number passed on").await;
}

#[tokio::test]
async fn the_same_patient_fed_under_an_ended_number_is_found_by_it_again() {
    if !e2e_enabled() {
        return;
    }
    let harness = Harness::start(synthetic_seeds()).await;
    let number = bsn(0);
    let own = (BSN_SYSTEM, number.expose());
    under(&harness, own, "Mira", &ended()).await;
    let before = named(&harness, "Mira").await;
    let renewed = json!({"start": "2020-02-01", "end": "2999-12-31"});
    silent(&under(&harness, own, "Mira", &renewed).await);
    let after = named(&harness, "Mira").await;
    assert_eq!(before["id"], after["id"], "one patient");
    assert_eq!(reference(&after), owner(&harness, own.0, own.1).await);
    assert_eq!(renewed, number_of(&after)["period"]);
}

#[tokio::test]
async fn in_the_hours_of_doubt_another_patient_under_the_number_writes_over_nobody_too() {
    if !e2e_enabled() {
        return;
    }
    let harness = Harness::start(synthetic_seeds()).await;
    let number = bsn(0);
    let own = (BSN_SYSTEM, number.expose());
    let now = Timestamp::now();
    // This day ended somewhere already, and lasts elsewhere for two hours or more.
    let hours_ago = now
        .checked_sub(SignedDuration::from_hours(10))
        .expect("an instant");
    let day = Offset::UTC.to_datetime(hours_ago).date().to_string();
    under(&harness, own, "Mira", &json!({"end": day})).await;
    let mira = named(&harness, "Mira").await;
    assert_eq!(
        reference(&mira),
        owner(&harness, own.0, own.1).await,
        "found still"
    );
    under(&harness, own, "Ilse", &json!({"start": "2020-02-01"})).await;
    let ilse = named(&harness, "Ilse").await;
    assert_ne!(mira["id"], ilse["id"]);
    assert_eq!("1950-01-02", named(&harness, "Mira").await["birthDate"]);
    assert_eq!(StatusCode::CONFLICT, asked(&harness, 0).await.status);
    assert_eq!(2, searched(&harness, 0).await.len());
    let later = now
        .checked_add(SignedDuration::from_hours(72))
        .expect("an instant");
    Clock::of(&harness).to(later).await;
    assert_eq!(reference(&ilse), owner(&harness, own.0, own.1).await);
}

#[tokio::test]
async fn the_end_of_a_number_of_a_local_domain_changes_nothing() {
    if !e2e_enabled() {
        return;
    }
    let harness = Harness::start(synthetic_seeds()).await;
    let own = (HOSPITAL_DOMAIN, "H-1");
    silent(&under(&harness, own, "Mira", &ended()).await);
    let mira = named(&harness, "Mira").await;
    assert_eq!(reference(&mira), owner(&harness, own.0, own.1).await);
}
