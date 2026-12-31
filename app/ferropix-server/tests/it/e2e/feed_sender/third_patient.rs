// SPDX-FileCopyrightText: Cadasto B.V.
// SPDX-License-Identifier: BUSL-1.1

//! A pseudonym that can be of three patients (#1473), over PostgreSQL 18 and 19.
//!
//! Behind `FERROPIX_E2E`. Two records leave one person, one after the other, before anybody
//! answers. The question names every patient, each message says `open` of its patient, and one
//! answer is the last word for all three. Every number is synthetic.
#![expect(
    clippy::disallowed_types,
    reason = "the test seam: the bodies are JSON values"
)]

use ferropix_testkit::containers::e2e_enabled;
use ferropix_testkit::synthetic::{HOSPITAL_DOMAIN, LABORATORY_DOMAIN, PRACTICE_DOMAIN};
use http::StatusCode;
use serde_json::{Value, json};
use wiremock::MockServer;

use super::super::apart::{HOSPITAL, LABORATORY, feed, page, person_of};
use super::super::operator::{get, post};
use super::super::pixm::{Answer, Harness};
use super::super::placed::{left_before, upgraded};
use super::super::silent::carrying;
use super::super::unread::fed;
use super::super::{BSN_SYSTEM, bsn};
use super::in_question::{all_said, drained, each, first_erased, last_word, states};
use super::pseudonyms::{EHR, bodies, loaded, minted_of, settled, started, subscribe};

/// The practice's record.
const PRACTICE: (&str, &str) = (PRACTICE_DOMAIN, "P-1");

/// Feeds the practice's record, which states the hospital's number `value`.
async fn practice(harness: &Harness, value: &str) {
    let said = json!({"identifier": [
        {"system": PRACTICE_DOMAIN, "value": "P-1"},
        {"system": BSN_SYSTEM, "value": bsn(0).expose()},
        {"system": HOSPITAL_DOMAIN, "value": value}
    ]});
    fed(harness, PRACTICE_DOMAIN, "P-1", &said).await;
}

/// Takes the record of `system` out of the hospital's person.
async fn take_out(harness: &Harness, system: &str) {
    let person = page(harness, "H-1").await;
    let mut records = person.records.iter();
    let record = records
        .find(|record| record.domain.system == system)
        .expect("the record");
    let uri = format!("/operator/persons/{}/separate", person.id);
    let (id, version) = (&record.id, record.version);
    let body = json!({"record": id, "version": version, "reason": "two patients"}).to_string();
    let taken = post(harness, &uri, &body).await;
    assert_eq!(StatusCode::OK, taken.status, "{}", taken.body);
}

/// The patients of the hospital's, the laboratory's and the practice's record.
async fn patients(harness: &Harness) -> [String; 3] {
    let mut found = Vec::new();
    for number in ["H-1", "L-1", "P-1"] {
        found.push(person_of(harness, number).await.to_string());
    }
    found.try_into().expect("three")
}

/// Three records of one patient with a pseudonym, joined by `corrected` numbers or by one, and
/// a subscriber that was sent it. Then the laboratory's leaves, and the practice's after it.
async fn two_left(corrected: bool) -> (Harness, MockServer, String) {
    let (harness, stub) = started().await;
    if corrected {
        fed(&harness, HOSPITAL_DOMAIN, "H-1", &json!({})).await;
        fed(&harness, LABORATORY_DOMAIN, "L-1", &carrying("H-1")).await;
        practice(&harness, "H-1").await;
    } else {
        for record in [HOSPITAL, LABORATORY, PRACTICE] {
            feed(&harness, record, "Ada", Some(0)).await;
        }
    }
    let [hospital, laboratory, third] = patients(&harness).await;
    assert_eq!([&hospital; 2], [&laboratory, &third], "one patient");
    let made = minted_of(&harness, HOSPITAL).await;
    subscribe(&harness.store, &stub, "/ehr", Some(EHR)).await;
    loaded(&harness, 1).await;
    if corrected {
        fed(&harness, LABORATORY_DOMAIN, "L-1", &carrying("H-2")).await;
    } else {
        take_out(&harness, LABORATORY_DOMAIN).await;
    }
    settled(&harness, 2).await;
    if corrected {
        practice(&harness, "H-3").await;
    } else {
        take_out(&harness, PRACTICE_DOMAIN).await;
    }
    settled(&harness, 3).await;
    let [hospital, laboratory, third] = patients(&harness).await;
    assert!(
        hospital != laboratory && hospital != third && laboratory != third,
        "three patients"
    );
    (harness, stub, made)
}

/// The one open question.
async fn question(harness: &Harness) -> Value {
    let list = get(harness, "/operator/pseudonyms/questions").await.json();
    assert_eq!(1, list["total"], "one question for all");
    list["rows"][0].clone()
}

/// Whom `question` names: the first patient and the others.
fn named(question: &Value) -> (Option<String>, Vec<String>) {
    let person = |one: &Value| one["person"].as_str().map(str::to_owned);
    let others = question["others"].as_array().into_iter().flatten();
    let mut others: Vec<String> = others.filter_map(person).collect();
    others.sort_unstable();
    (person(&question["first"]), others)
}

/// `one` and `two` in the order [`named`] has them.
fn both(one: &str, two: &str) -> Vec<String> {
    let mut both = vec![one.to_owned(), two.to_owned()];
    both.sort_unstable();
    both
}

/// Answers the one open question with `whose`.
async fn answered(harness: &Harness, whose: &str) -> Answer {
    let id = question(harness).await["id"].clone();
    let uri = format!(
        "/operator/pseudonyms/questions/{}/answer",
        id.as_str().expect("an id")
    );
    let body = json!({"whose": whose, "reason": "read in the record"}).to_string();
    post(harness, &uri, &body).await
}

/// Two leave, `corrected` or taken out, the question names all three, and the answer that it is
/// of the one who left last reaches each in one message.
async fn all_three_are_told(corrected: bool) {
    let (harness, stub, made) = two_left(corrected).await;
    let [hospital, laboratory, third] = patients(&harness).await;
    let sent = bodies(&stub, "/ehr").await;
    let open = each([(&hospital, "open"), (&laboratory, "open")]);
    assert_eq!(open, states(&sent[1], &made), "the first who leaves");
    let open = each([(&hospital, "open"), (&third, "open")]);
    assert_eq!(open, states(&sent[2], &made), "the second who leaves");
    let asked = named(&question(&harness).await);
    assert_eq!((Some(hospital.clone()), both(&laboratory, &third)), asked);

    let answer = answered(&harness, &third).await;
    assert_eq!(StatusCode::OK, answer.status, "{}", answer.body);
    settled(&harness, 4).await;
    let sent = bodies(&stub, "/ehr").await;
    let last = each([
        (&hospital, "other-patient"),
        (&laboratory, "other-patient"),
        (&third, "this-patient"),
    ]);
    assert_eq!(last, states(&sent[3], &made), "one answer for all three");
}

#[tokio::test]
async fn two_corrected_numbers_leave_one_question_of_three_patients() {
    if e2e_enabled() {
        all_three_are_told(true).await;
    }
}

#[tokio::test]
async fn two_records_taken_out_leave_one_question_of_three_patients() {
    if e2e_enabled() {
        all_three_are_told(false).await;
    }
}

#[tokio::test]
async fn the_answer_first_tells_the_two_others_it_is_not_theirs() {
    if !e2e_enabled() {
        return;
    }
    let (harness, stub, made) = two_left(true).await;
    let [hospital, laboratory, third] = patients(&harness).await;
    let answer = answered(&harness, "first").await;
    assert_eq!(StatusCode::OK, answer.status, "{}", answer.body);
    settled(&harness, 4).await;
    let sent = bodies(&stub, "/ehr").await;
    let last = each([
        (&hospital, "this-patient"),
        (&laboratory, "other-patient"),
        (&third, "other-patient"),
    ]);
    assert_eq!(last, states(&sent[3], &made));
}

#[tokio::test]
async fn the_answer_neither_is_told_of_all_three() {
    if !e2e_enabled() {
        return;
    }
    let (harness, stub, made) = two_left(true).await;
    let [hospital, laboratory, third] = patients(&harness).await;
    let answer = answered(&harness, "neither").await;
    assert_eq!(StatusCode::OK, answer.status, "{}", answer.body);
    settled(&harness, 4).await;
    let sent = bodies(&stub, "/ehr").await;
    let last = each([
        (&hospital, "neither"),
        (&laboratory, "neither"),
        (&third, "neither"),
    ]);
    assert_eq!(last, states(&sent[3], &made));
}

#[tokio::test]
async fn the_record_that_moves_on_takes_its_own_place_in_the_question_alone() {
    if !e2e_enabled() {
        return;
    }
    let (harness, stub, made) = two_left(true).await;
    // The hospital has a record of the third patient too, who stays when the practice leaves.
    fed(&harness, HOSPITAL_DOMAIN, "H-3", &json!({})).await;
    settled(&harness, 4).await;
    let [hospital, laboratory, before] = patients(&harness).await;
    practice(&harness, "H-4").await;
    settled(&harness, 5).await;
    let third = person_of(&harness, "P-1").await.to_string();
    assert_ne!(before, third, "it moved on");
    let sent = bodies(&stub, "/ehr").await;
    // The one those two had while they were one patient can be of either too: a second question.
    let own = minted_of(&harness, (HOSPITAL_DOMAIN, "H-3")).await;
    let said: Vec<_> = all_said(&sent[4])
        .into_iter()
        .map(|(whose, (state, _since))| (whose, state))
        .collect();
    let mut moved = [
        ((&before, &made), "other-patient"),
        ((&third, &made), "open"),
        ((&before, &own), "open"),
        ((&third, &own), "open"),
    ]
    .map(|((patient, value), state)| ((patient.clone(), value.clone()), state.to_owned()));
    moved.sort_unstable();
    assert_eq!(moved.to_vec(), said, "the last word, and the next");
    let list = get(&harness, "/operator/pseudonyms/questions").await.json();
    assert_eq!(2, list["total"], "one question for each pseudonym");
    let about = |value: &str| {
        let mut rows = list["rows"].as_array().into_iter().flatten();
        let row = rows.find(|row| {
            row["last"]
                .as_str()
                .is_some_and(|last| value.ends_with(last))
        });
        named(row.expect("a question"))
    };
    let asked = (Some(hospital), both(&laboratory, &third));
    assert_eq!(asked, about(&made), "it takes its own place alone");
    assert_eq!((Some(before), vec![third]), about(&own));
}

#[tokio::test]
async fn an_erased_first_patient_leaves_the_question_with_the_two_others() {
    if !e2e_enabled() {
        return;
    }
    let (harness, _stub, _made) = two_left(true).await;
    let [_hospital, laboratory, third] = patients(&harness).await;
    first_erased(&harness).await;
    let asked = question(&harness).await;
    assert_eq!((None, both(&laboratory, &third)), named(&asked));
    assert_eq!(true, asked["aside"], "it is at nobody meanwhile");
    let answer = answered(&harness, &laboratory).await;
    assert_eq!(StatusCode::OK, answer.status, "{}", answer.body);
}

#[tokio::test]
async fn an_answer_that_names_nobody_of_the_question_is_refused() {
    if !e2e_enabled() {
        return;
    }
    let (harness, _stub, _made) = two_left(true).await;
    let other = answered(&harness, "00000000-0000-4000-8000-000000000001").await;
    assert_eq!(StatusCode::CONFLICT, other.status, "{}", other.body);
    let wrong = answered(&harness, "second").await;
    assert_eq!(StatusCode::BAD_REQUEST, wrong.status, "{}", wrong.body);
}

#[tokio::test]
async fn the_upgrade_asks_about_all_three_patients_in_one_question() {
    if !e2e_enabled() {
        return;
    }
    let (harness, _stub) = started().await;
    for record in [HOSPITAL, LABORATORY, PRACTICE] {
        feed(&harness, record, "Ada", Some(0)).await;
    }
    minted_of(&harness, HOSPITAL).await;
    left_before(&harness, "separate", "L-1").await;
    left_before(&harness, "correct-number", "P-1").await;
    assert_eq!((1, 0), upgraded(&harness).await, "the page counts one");
    let [hospital, laboratory, third] = patients(&harness).await;
    let asked = named(&question(&harness).await);
    assert_eq!((Some(hospital), both(&laboratory, &third)), asked);
}

/// Asserts that the answer "first" reaches `route` for the laboratory's patient, although the
/// first patient and the pseudonym with them were erased before it was sent.
async fn hears_it_is_not_theirs(harness: &Harness, stub: &MockServer, route: &str, made: &str) {
    let [_hospital, laboratory, third] = patients(harness).await;
    first_erased(harness).await;
    drained(harness).await;
    for patient in [&laboratory, &third] {
        let last = last_word(stub, route, made, patient).await;
        assert_eq!("other-patient", last, "no doubt is left at {route}");
    }
}

#[tokio::test]
async fn an_answer_first_that_waits_still_reaches_the_others_when_the_first_is_erased() {
    if !e2e_enabled() {
        return;
    }
    let (harness, stub, made) = two_left(true).await;
    let answer = answered(&harness, "first").await;
    assert_eq!(StatusCode::OK, answer.status, "{}", answer.body);
    hears_it_is_not_theirs(&harness, &stub, "/ehr", &made).await;
}

#[tokio::test]
async fn an_answer_first_in_a_load_that_waits_still_reaches_the_others_when_the_first_is_erased() {
    if !e2e_enabled() {
        return;
    }
    let (harness, stub, made) = two_left(true).await;
    let answer = answered(&harness, "first").await;
    assert_eq!(StatusCode::OK, answer.status, "{}", answer.body);
    settled(&harness, 4).await;
    subscribe(&harness.store, &stub, "/later", Some(EHR)).await;
    hears_it_is_not_theirs(&harness, &stub, "/later", &made).await;
}
