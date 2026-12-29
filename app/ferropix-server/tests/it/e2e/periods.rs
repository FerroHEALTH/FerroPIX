// SPDX-FileCopyrightText: Cadasto B.V.
// SPDX-License-Identifier: BUSL-1.1

//! The period a Source states an identifier is valid for (#1346), behind
//! `FERROPIX_E2E`: FHIR R4 `Identifier.period`, "during which identifier is/was
//! valid for use", and CX-7 and CX-8 of HL7 v2.5.1 §2.A.14, the first and the
//! last date on which it is valid. The cases send messages and read answers,
//! and nothing else.
//!
//! Every name, date and identifier is synthetic.
#![expect(
    clippy::disallowed_types,
    reason = "the test seam: the bodies and answers are JSON values"
)]

use ferropix_server::hl7v2::cursor::Cursors;
use ferropix_testkit::containers::e2e_enabled;
use ferropix_testkit::synthetic::{HOSPITAL_DOMAIN, LABORATORY_DOMAIN};
use http::{Method, StatusCode};
use serde_json::{Value, json};

use super::hl7v2::left_out::{told, warning};
use super::hl7v2::{V2, adt, bsn_cx, code};
use super::pixm::{Harness, synthetic_seeds};
use super::told::warned;
use super::undone::{merge_of, owner, undo};
use super::{BSN_SYSTEM, bsn};

/// A day no case reaches.
const FAR: &str = "2999-01-01";

/// The identifier `value` of `system`, valid for `period`.
pub(super) fn valid(system: &str, value: &str, period: &Value) -> Value {
    json!({"system": system, "value": value, "period": period})
}

/// Feeds `value` of `system` as the patient `given`, with `others` beside it, and
/// returns the warnings.
pub(super) async fn fed(
    harness: &Harness,
    (system, value, given): (&str, &str, &str),
    others: &[Value],
) -> Vec<(String, String)> {
    let mut identifier = vec![json!({"system": system, "value": value})];
    identifier.extend_from_slice(others);
    let patient = json!({
        "resourceType": "Patient",
        "identifier": identifier,
        "name": [{"family": "Zandvliet", "given": [given]}],
        "gender": "female",
        "birthDate": if given == "Mira" { "1950-01-02" } else { "1987-11-30" }
    });
    let body = serde_json::from_value(patient).expect("a patient");
    let answer = harness.feed(system, value, &body).await;
    assert!(answer.status.is_success(), "{}", answer.body);
    warned(&answer.json()["issue"])
}

/// The period ITI-78 answers for `asked` at the patient the hospital's `value`
/// finds, `null` when it answers none.
pub(super) async fn period_of(harness: &Harness, value: &str, asked: (&str, &str)) -> Value {
    let uri = format!("/fhir/Patient?identifier={HOSPITAL_DOMAIN}%7C{value}");
    let answer = harness
        .send(Method::GET, &uri, Some(&harness.consumer()), &[], None)
        .await;
    assert_eq!(StatusCode::OK, answer.status, "{}", answer.body);
    let bundle = answer.json();
    let held = bundle["entry"][0]["resource"]["identifier"]
        .as_array()
        .expect("the patient has identifiers")
        .iter()
        .find(|held| held["system"] == asked.0 && held["value"] == asked.1)
        .unwrap_or_else(|| panic!("{value} holds the number asked"));
    held["period"].clone()
}

#[tokio::test]
async fn a_number_whose_period_ended_finds_nobody_and_then_only_its_next_holder() {
    if !e2e_enabled() {
        return;
    }
    let harness = Harness::start(synthetic_seeds()).await;
    let number = bsn(0);
    let end = jiff::Timestamp::now()
        .checked_add(jiff::SignedDuration::from_secs(4))
        .expect("an instant");
    let period = json!({"end": end.to_string()});
    let own = (HOSPITAL_DOMAIN, "H-1", "Mira");
    let limited = [valid(BSN_SYSTEM, number.expose(), &period)];
    let told = fed(&harness, own, &limited).await;
    assert!(told.is_empty(), "it is kept: {told:?}");
    // The end is a moment of the clock: past it the answers hold however late they come.
    let left = end.duration_since(jiff::Timestamp::now()) + jiff::SignedDuration::from_secs(1);
    tokio::time::sleep(left.try_into().unwrap_or_default()).await;

    let asked = harness.pix_get(BSN_SYSTEM, number.expose(), &[]).await;
    assert_eq!(StatusCode::NOT_FOUND, asked.status, "{}", asked.body);
    let held = harness.pix_get(HOSPITAL_DOMAIN, "H-1", &[BSN_SYSTEM]).await;
    assert!(held.identifiers().is_empty(), "{}", held.body);
    let uri = format!(
        "/fhir/Patient?identifier={BSN_SYSTEM}%7C{}",
        number.expose()
    );
    let searched = harness
        .send(Method::GET, &uri, Some(&harness.consumer()), &[], None)
        .await;
    assert!(searched.json()["entry"][0]["resource"]["id"].is_null());

    let next = (LABORATORY_DOMAIN, "L-1", "Ilse");
    let given_out = [json!({"system": BSN_SYSTEM, "value": number.expose()})];
    fed(&harness, next, &given_out).await;
    let first = owner(&harness, HOSPITAL_DOMAIN, "H-1").await;
    let second = owner(&harness, LABORATORY_DOMAIN, "L-1").await;
    assert_ne!(first, second, "two patients");
    assert_eq!(
        second,
        owner(&harness, BSN_SYSTEM, number.expose()).await,
        "the number finds the patient who has it now, and only that one"
    );
}

#[tokio::test]
async fn iti_78_answers_the_period_each_number_was_stated_with() {
    if !e2e_enabled() {
        return;
    }
    let harness = Harness::start(synthetic_seeds()).await;
    let number = bsn(0);
    let period = json!({"start": "2001-02", "end": FAR});
    let own = json!({"start": "2020-05-06"});
    let numbers = [
        valid(HOSPITAL_DOMAIN, "H-1", &own),
        valid(BSN_SYSTEM, number.expose(), &period),
    ];
    let warned = fed(&harness, (HOSPITAL_DOMAIN, "H-1", "Mira"), &numbers).await;
    assert!(warned.is_empty(), "{warned:?}");
    let asked = (BSN_SYSTEM, number.expose());
    assert_eq!(period, period_of(&harness, "H-1", asked).await);
    let asked = (HOSPITAL_DOMAIN, "H-1");
    assert_eq!(own, period_of(&harness, "H-1", asked).await);
}

#[tokio::test]
async fn a_number_that_begins_later_is_kept_and_finds_nobody_yet() {
    if !e2e_enabled() {
        return;
    }
    let harness = Harness::start(synthetic_seeds()).await;
    let number = bsn(0);
    let later = [valid(BSN_SYSTEM, number.expose(), &json!({"start": FAR}))];
    let told = fed(&harness, (HOSPITAL_DOMAIN, "H-1", "Mira"), &later).await;
    assert!(told.is_empty(), "it is kept: {told:?}");
    let held = harness.pix_get(HOSPITAL_DOMAIN, "H-1", &[BSN_SYSTEM]).await;
    assert!(held.identifiers().is_empty(), "{}", held.body);
    let asked = harness.pix_get(BSN_SYSTEM, number.expose(), &[]).await;
    assert_eq!(StatusCode::NOT_FOUND, asked.status, "{}", asked.body);
}

#[tokio::test]
async fn a_merge_and_its_undo_keep_the_period_of_a_number() {
    if !e2e_enabled() {
        return;
    }
    let harness = Harness::start(synthetic_seeds()).await;
    let number = bsn(0);
    let period = json!({"end": FAR});
    let limited = [valid(BSN_SYSTEM, number.expose(), &period)];
    fed(&harness, (HOSPITAL_DOMAIN, "H-2", "Mira"), &limited).await;
    fed(&harness, (HOSPITAL_DOMAIN, "H-1", "Ilse"), &[]).await;
    let subsumed = owner(&harness, HOSPITAL_DOMAIN, "H-2").await;
    let merge = json!({
        "resourceType": "Patient",
        "active": false,
        "identifier": [
            {"system": HOSPITAL_DOMAIN, "value": "H-2"},
            valid(BSN_SYSTEM, number.expose(), &period)
        ],
        "link": [{
            "type": "replaced-by",
            "other": {"identifier": {"system": HOSPITAL_DOMAIN, "value": "H-1"}}
        }]
    });
    let body = serde_json::from_value(merge).expect("a patient");
    let answer = harness.feed(HOSPITAL_DOMAIN, "H-2", &body).await;
    assert_eq!(StatusCode::OK, answer.status, "{}", answer.body);
    let asked = (BSN_SYSTEM, number.expose());
    assert_eq!(period, period_of(&harness, "H-1", asked).await, "merged");
    let person = subsumed[0].trim_start_matches("Patient/");
    undo(&harness, &merge_of(&harness, person).await).await;
    assert_eq!(period, period_of(&harness, "H-2", asked).await, "undone");
}

#[tokio::test]
async fn an_iti_8_number_has_the_dates_of_cx_7_and_cx_8() {
    if !e2e_enabled() {
        return;
    }
    let v2 = Box::pin(V2::start(Cursors::default())).await;
    let number = bsn(0);
    let pid3 = format!("H-1^^^HOSP~{}^^^20010203^29990101", bsn_cx(0));
    let answer = v2.send(&adt("A01", "V-1", &pid3, 0, "19800229")).await;
    assert_eq!((code(&answer).as_str(), told(&answer)), ("AA", Vec::new()));
    assert_eq!(
        json!({"start": "2001-02-03", "end": FAR}),
        period_of(&v2.pix, "H-1", (BSN_SYSTEM, number.expose())).await
    );
    let pid3 = format!("H-2^^^HOSP~{}^^^29990101", bsn_cx(1));
    let answer = v2.send(&adt("A01", "V-2", &pid3, 1, "19610412")).await;
    assert_eq!((code(&answer).as_str(), told(&answer)), ("AA", Vec::new()));
    let asked = v2.pix.pix_get(BSN_SYSTEM, bsn(1).expose(), &[]).await;
    assert_eq!(StatusCode::NOT_FOUND, asked.status, "{}", asked.body);
}

#[tokio::test]
async fn an_iti_8_end_that_is_no_date_is_named_in_the_aa() {
    if !e2e_enabled() {
        return;
    }
    let v2 = Box::pin(V2::start(Cursors::default())).await;
    let pid3 = format!("H-1^^^HOSP~{}^^^\"\"^31-12-2999", bsn_cx(0));
    let answer = v2.send(&adt("A01", "V-1", &pid3, 0, "19800229")).await;
    assert_eq!(code(&answer), "AA", "{answer}");
    assert_eq!(vec![warning("PID^1^3^2^8", "102")], told(&answer));
    assert_eq!(
        owner(&v2.pix, HOSPITAL_DOMAIN, "H-1").await,
        owner(&v2.pix, BSN_SYSTEM, bsn(0).expose()).await,
        "it is kept"
    );
}

#[tokio::test]
async fn the_days_of_an_iti_8_number_are_in_the_zone_msh_7_names() {
    if !e2e_enabled() {
        return;
    }
    let v2 = Box::pin(V2::start(Cursors::default())).await;
    let pid3 = format!("H-1^^^HOSP~{}^^^^29990101", bsn_cx(0));
    let message = adt("A01", "V-1", &pid3, 0, "19800229");
    let zoned = message.replacen("|20261025100000|", "|20261025100000+0100|", 1);
    assert_ne!(message, zoned, "MSH-7 names a zone");
    let answer = v2.send(&zoned).await;
    assert_eq!((code(&answer).as_str(), told(&answer)), ("AA", Vec::new()));
    let over: String = sqlx::query_scalar(
        "SELECT to_char(over_at AT TIME ZONE 'UTC', 'YYYY-MM-DD HH24:MI') FROM pix.identifier_period",
    )
    .fetch_one(v2.pix.store.pool())
    .await
    .expect("the end reads");
    assert_eq!("2999-01-01 23:00", over);
}

#[tokio::test]
async fn a_merge_tells_of_a_number_that_begins_later() {
    if !e2e_enabled() {
        return;
    }
    let harness = Harness::start(synthetic_seeds()).await;
    let later = [valid(BSN_SYSTEM, bsn(0).expose(), &json!({"start": FAR}))];
    fed(&harness, (HOSPITAL_DOMAIN, "H-2", "Mira"), &later).await;
    fed(&harness, (HOSPITAL_DOMAIN, "H-1", "Ilse"), &[]).await;
    let merge = json!({
        "resourceType": "Patient",
        "active": false,
        "identifier": [{"system": HOSPITAL_DOMAIN, "value": "H-2"}],
        "link": [{
            "type": "replaced-by",
            "other": {"identifier": {"system": HOSPITAL_DOMAIN, "value": "H-1"}}
        }]
    });
    let body = serde_json::from_value(merge).expect("a patient");
    let answer = harness.feed(HOSPITAL_DOMAIN, "H-2", &body).await;
    assert_eq!(StatusCode::OK, answer.status, "{}", answer.body);
    let told = warned(&answer.json()["issue"]);
    assert_eq!(vec![(String::new(), String::from("business-rule"))], told);
}
