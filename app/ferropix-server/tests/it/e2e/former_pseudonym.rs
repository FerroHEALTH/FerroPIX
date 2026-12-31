// SPDX-FileCopyrightText: Cadasto B.V.
// SPDX-License-Identifier: BUSL-1.1

//! Whose a former pseudonym is once two persons are taken apart (#1472), over PostgreSQL 18
//! and 19.
//!
//! Behind `FERROPIX_E2E`, by real ITI-83 answers. The undo of a merge gives back what the
//! patient had, whichever person was the survivor, and every record that was there since a
//! pseudonym was made says whose it can be. A steward is asked about each. Every name, number
//! and pseudonym is synthetic.
#![expect(
    clippy::disallowed_types,
    reason = "the test seam: the bodies are JSON values"
)]

use ferropix_operator_api::pseudonym::PseudonymQuestion;
use ferropix_testkit::containers::e2e_enabled;
use ferropix_testkit::synthetic::{HOSPITAL_DOMAIN, LABORATORY_DOMAIN, PRACTICE_DOMAIN};
use http::StatusCode;
use serde_json::json;

use super::apart::{HOSPITAL, LABORATORY, feed, latest_merge, page, person_of};
use super::corrected_pseudonym::{hospital_as, laboratory};
use super::erase;
use super::merges::{merge, preview, revert, revert_preview};
use super::operator::post;
use super::pixm::{Answer, Harness};
use super::placed::{answered, listed, named_at};
use super::pseudonyms::{current_and_old, started};
use super::returned::given_to;
use super::taken_out::{
    HOSPITAL_FIRST, LABORATORY_FIRST, asked, asked_about, made_while_one, only, open_questions,
};
use super::unread::fed;
use super::{BSN_SYSTEM, bsn};

/// The practice's record.
const PRACTICE: (&str, &str) = (PRACTICE_DOMAIN, "P-1");

/// Takes the record `value` of `system` out of its person.
async fn take_out(harness: &Harness, (system, value): (&str, &str)) -> Answer {
    let person = page(harness, value).await;
    let mut records = person.records.iter();
    let record = records
        .find(|record| record.domain.system == system)
        .expect("the record");
    let uri = format!("/operator/persons/{}/separate", person.id);
    let (id, version) = (&record.id, record.version);
    let body = json!({"record": id, "version": version, "reason": "two patients"}).to_string();
    let taken = post(harness, &uri, &body).await;
    assert_eq!(StatusCode::OK, taken.status, "{}", taken.body);
    taken
}

/// Merges the patient of the record `merged` into the one of `survivor`, as a steward.
async fn merged_into(harness: &Harness, merged: &str, survivor: &str) {
    let survivor = person_of(harness, survivor).await.to_string();
    let merged = person_of(harness, merged).await.to_string();
    let seen = preview(harness, &survivor, &merged).await;
    let done = merge(harness, &seen).await;
    assert_eq!(StatusCode::OK, done.status, "{}", done.body);
}

/// Answers every open question with `whose`.
async fn all_answered(harness: &Harness, whose: &str) {
    for row in listed(harness).await.rows {
        let answer = answered(harness, &row.id, whose).await;
        assert_eq!(StatusCode::OK, answer.status, "{}", answer.body);
    }
}

/// The patients a question names, the first one first, the others in the order of their ids.
fn named(row: &PseudonymQuestion) -> Vec<String> {
    let first = row.first.iter().map(|one| one.person.clone());
    let mut others: Vec<String> = row.others.iter().map(|one| one.person.clone()).collect();
    others.sort_unstable();
    first.chain(others).collect()
}

/// The patients of the records `values`, the first one first, the others in the order of their
/// ids.
async fn patients(harness: &Harness, values: &[&str]) -> Vec<String> {
    let mut found = Vec::new();
    for value in values {
        found.push(person_of(harness, value).await.to_string());
    }
    if let Some((_first, others)) = found.split_first_mut() {
        others.sort_unstable();
    }
    found
}

/// Takes the laboratory's record out of the patient who has the pseudonym `made`, merges the
/// two with the laboratory's patient as the survivor, undoes that, and asserts that each has
/// their own pseudonym and a steward is asked about both.
async fn the_other_survives((harness, made): (Harness, String), answer_first: bool) {
    take_out(&harness, LABORATORY).await;
    if answer_first {
        all_answered(&harness, "first").await;
    }
    let own = only(&harness, LABORATORY).await;
    merged_into(&harness, "H-1", "L-1").await;
    let (current, old) = current_and_old(&asked(&harness, HOSPITAL).await);
    assert_eq!((vec![own.clone()], vec![made.clone()]), (current, old));
    assert_eq!(0, open_questions(&harness).await, "nothing is in doubt");

    let last = latest_merge(&harness).await;
    let seen = revert_preview(&harness, &last).await;
    let undone = revert(&harness, &last, &seen).await;
    assert_eq!(StatusCode::OK, undone.status, "{}", undone.body);
    assert_eq!(made, only(&harness, HOSPITAL).await, "no record is emptied");
    assert_eq!(own, only(&harness, LABORATORY).await, "their own");
    let rows = asked_about(&harness, &undone).await;
    assert!(rows.iter().all(|row| !row.aside), "each stays meanwhile");
    let mut asked_of: Vec<_> = rows.iter().map(named).collect();
    asked_of.sort_unstable();
    let mut both = vec![
        patients(&harness, &["H-1", "L-1"]).await,
        patients(&harness, &["L-1", "H-1"]).await,
    ];
    both.sort_unstable();
    assert_eq!(both, asked_of, "one question about each");
}

/// The laboratory's patient with a pseudonym, whom the hospital's record joined since.
async fn made_for_the_laboratory() -> (Harness, String) {
    let harness = started().await;
    let [first, second] = LABORATORY_FIRST;
    feed(&harness, first, "Ada", Some(0)).await;
    let made = only(&harness, first).await;
    feed(&harness, second, "Ada", Some(0)).await;
    assert_eq!(made, only(&harness, second).await, "one person");
    (harness, made)
}

#[tokio::test]
async fn an_undo_gives_back_a_pseudonym_that_was_made_for_the_other_patient() {
    if e2e_enabled() {
        the_other_survives(made_for_the_laboratory().await, true).await;
    }
}

#[tokio::test]
async fn an_undo_gives_back_a_pseudonym_that_was_made_while_both_were_one() {
    if e2e_enabled() {
        the_other_survives(made_while_one(HOSPITAL_FIRST).await, true).await;
    }
}

#[tokio::test]
async fn a_question_that_a_merge_closed_is_asked_again_after_its_undo() {
    if e2e_enabled() {
        the_other_survives(made_for_the_laboratory().await, false).await;
    }
}

#[tokio::test]
async fn a_pseudonym_given_by_an_answer_is_asked_about_when_the_record_leaves() {
    if !e2e_enabled() {
        return;
    }
    let harness = started().await;
    hospital_as(&harness, "H-1").await;
    let made = only(&harness, HOSPITAL).await;
    laboratory(&harness, "H-1").await;
    assert_eq!(made, only(&harness, LABORATORY).await, "one patient");
    take_out(&harness, LABORATORY).await;
    all_answered(&harness, "other").await;
    assert_eq!((false, true), named_at(&harness, &made).await);
    // Two more records of that patient: with one, taking out the other would undo its merge.
    for (record, given) in [(PRACTICE, "Bea"), ((HOSPITAL_DOMAIN, "H-7"), "Cleo")] {
        feed(&harness, record, given, None).await;
        merged_into(&harness, record.1, "L-1").await;
    }
    let (current, old) = current_and_old(&asked(&harness, PRACTICE).await);
    assert_eq!(vec![made.clone()], old, "the one of the answer");

    let taken = take_out(&harness, LABORATORY).await;
    assert_eq!(
        current,
        vec![only(&harness, PRACTICE).await],
        "theirs stays"
    );
    let (_current, old) = current_and_old(&asked(&harness, PRACTICE).await);
    assert_eq!(vec![made], old, "it stays at the first patient meanwhile");
    let rows = asked_about(&harness, &taken).await;
    let two = patients(&harness, &["P-1", "L-1"]).await;
    let mut asked_of: Vec<_> = rows.iter().map(|row| (row.aside, named(row))).collect();
    asked_of.sort_unstable();
    assert_eq!(vec![(false, two.clone()), (false, two)], asked_of);
}

#[tokio::test]
async fn a_corrected_number_after_an_automatic_merge_gives_the_patient_their_pseudonym_back() {
    if !e2e_enabled() {
        return;
    }
    let harness = started().await;
    hospital_as(&harness, "H-5").await;
    let older = only(&harness, (HOSPITAL_DOMAIN, "H-5")).await;
    hospital_as(&harness, "H-1").await;
    let made = only(&harness, HOSPITAL).await;
    laboratory(&harness, "H-1").await;
    assert_eq!(made, only(&harness, LABORATORY).await, "one patient");
    // The record it was made for leaves, and the pseudonym stays with the laboratory's.
    take_out(&harness, HOSPITAL).await;
    all_answered(&harness, "first").await;
    assert_eq!(made, only(&harness, LABORATORY).await, "it stays");

    laboratory(&harness, "H-5").await;
    let (current, old) = current_and_old(&asked(&harness, LABORATORY).await);
    assert_eq!((vec![older.clone()], vec![made.clone()]), (current, old));
    laboratory(&harness, "H-6").await;
    assert_eq!(
        made,
        only(&harness, LABORATORY).await,
        "no record is emptied"
    );
    assert_eq!(older, only(&harness, (HOSPITAL_DOMAIN, "H-5")).await);
    let rows = listed(&harness).await.rows;
    assert!(rows.iter().all(|row| !row.aside), "each has their own");
    let mut asked_of: Vec<_> = rows.iter().map(named).collect();
    asked_of.sort_unstable();
    let mut both = vec![
        patients(&harness, &["L-1", "H-5"]).await,
        patients(&harness, &["H-5", "L-1"]).await,
    ];
    both.sort_unstable();
    assert_eq!(both, asked_of, "one question about each");
}

#[tokio::test]
async fn every_record_that_was_there_counts_and_the_next_one_that_leaves_is_named_too() {
    if !e2e_enabled() {
        return;
    }
    let (harness, made) = made_for_the_laboratory().await;
    feed(&harness, PRACTICE, "Bea", None).await;
    only(&harness, PRACTICE).await;
    merged_into(&harness, "H-1", "P-1").await;
    let taken = take_out(&harness, LABORATORY).await;
    let (_current, old) = current_and_old(&asked(&harness, LABORATORY).await);
    assert_eq!(Vec::<String>::new(), old, "a new one alone");
    assert_eq!((true, false), named_at(&harness, &made).await, "it stays");
    let rows = asked_about(&harness, &taken).await;
    let about = rows.iter().find(|row| made.ends_with(&row.last.0));
    let about = about.expect("a question");
    assert!(!about.aside, "at the first patient meanwhile");
    assert_eq!(patients(&harness, &["P-1", "L-1"]).await, named(about));

    take_out(&harness, HOSPITAL).await;
    assert_eq!((true, false), named_at(&harness, &made).await, "it follows");
    let rows = listed(&harness).await.rows;
    let about = rows.iter().find(|row| made.ends_with(&row.last.0));
    let about = about.expect("a question still");
    assert!(!about.aside, "at the hospital's patient meanwhile");
    assert_eq!(
        patients(&harness, &["H-1", "L-1", "P-1"]).await,
        named(about),
        "it can be of each of the three"
    );
}

#[tokio::test]
async fn a_pseudonym_given_back_stays_with_the_record_it_was_given_by_and_is_asked_about() {
    if !e2e_enabled() {
        return;
    }
    let (harness, made) = made_while_one(HOSPITAL_FIRST).await;
    let had = "5f0c2a9e-0000-4000-8000-000000001472";
    let given = given_to(&harness, HOSPITAL, had).await;
    assert_eq!(StatusCode::OK, given.status, "{}", given.body);
    let taken = take_out(&harness, LABORATORY).await;
    let (current, old) = current_and_old(&asked(&harness, HOSPITAL).await);
    assert_eq!((vec![made], vec![had.to_owned()]), (current, old));
    let rows = asked_about(&harness, &taken).await;
    let asides: Vec<bool> = rows.iter().map(|row| row.aside).collect();
    assert_eq!(vec![false; 2], asides, "results of either are under each");
}

#[tokio::test]
async fn a_former_pseudonym_made_for_one_stays_and_is_asked_about_after_a_corrected_number() {
    if !e2e_enabled() {
        return;
    }
    let harness = started().await;
    fed(&harness, PRACTICE_DOMAIN, "P-1", &json!({})).await;
    let older = only(&harness, PRACTICE).await;
    hospital_as(&harness, "H-1").await;
    let made = only(&harness, HOSPITAL).await;
    laboratory(&harness, "H-1").await;
    let said = json!({"identifier": [
        {"system": PRACTICE_DOMAIN, "value": "P-1"},
        {"system": BSN_SYSTEM, "value": bsn(0).expose()},
        {"system": HOSPITAL_DOMAIN, "value": "H-1"}
    ]});
    fed(&harness, PRACTICE_DOMAIN, "P-1", &said).await;
    let (current, old) = current_and_old(&asked(&harness, HOSPITAL).await);
    assert_eq!((vec![older.clone()], vec![made.clone()]), (current, old));

    laboratory(&harness, "H-2").await;
    let (current, old) = current_and_old(&asked(&harness, HOSPITAL).await);
    assert_eq!(
        (vec![older], vec![made.clone()]),
        (current, old),
        "no earlier result is taken from the first patient"
    );
    let own = only(&harness, LABORATORY).await;
    assert_ne!(made, own, "their own");
    let rows = listed(&harness).await.rows;
    let mut asked_of: Vec<_> = rows.iter().map(|row| (row.aside, named(row))).collect();
    asked_of.sort_unstable();
    let two = patients(&harness, &["H-1", "L-1"]).await;
    assert_eq!(vec![(false, two.clone()), (false, two)], asked_of);
}

#[tokio::test]
async fn a_former_pseudonym_with_no_record_left_that_was_there_stays_and_is_asked_about() {
    if !e2e_enabled() {
        return;
    }
    let (harness, made) = made_while_one(HOSPITAL_FIRST).await;
    take_out(&harness, LABORATORY).await;
    all_answered(&harness, "first").await;
    let another = (LABORATORY_DOMAIN, "L-7");
    for (record, given) in [(another, "Bea"), (PRACTICE, "Cleo")] {
        feed(&harness, record, given, None).await;
    }
    only(&harness, another).await;
    for record in ["H-1", "P-1"] {
        merged_into(&harness, record, "L-7").await;
    }
    let mut gone = erase::asked(&harness.store, (HOSPITAL.0, HOSPITAL.1, "")).await;
    gone.pseudonyms_settled = true;
    let done = erase::erased(&harness.store, &gone).await;
    done.expect("the hospital's record goes");
    let (_current, old) = current_and_old(&asked(&harness, another).await);
    assert_eq!(vec![made.clone()], old, "the patient has other records");

    let taken = take_out(&harness, PRACTICE).await;
    let (_current, old) = current_and_old(&asked(&harness, another).await);
    assert_eq!(vec![made.clone()], old, "it stays meanwhile");
    let rows = asked_about(&harness, &taken).await;
    let about = rows.iter().find(|row| made.ends_with(&row.last.0));
    let about = about.expect("a question");
    assert!(!about.aside, "at the first patient");
    assert_eq!(patients(&harness, &["L-7", "P-1"]).await, named(about));
}

#[tokio::test]
async fn an_undo_gives_back_the_only_pseudonym_the_two_had_after_a_record_was_taken_out() {
    if !e2e_enabled() {
        return;
    }
    let harness = started().await;
    for record in HOSPITAL_FIRST {
        feed(&harness, record, "Ada", Some(0)).await;
    }
    feed(&harness, PRACTICE, "Bea", None).await;
    let theirs = only(&harness, PRACTICE).await;
    merged_into(&harness, "P-1", "H-1").await;
    take_out(&harness, LABORATORY).await;
    let (current, old) = current_and_old(&asked(&harness, HOSPITAL).await);
    assert_ne!(vec![theirs.clone()], current, "a new one of their own");
    assert_eq!(vec![theirs.clone()], old, "it stays with who had it");

    let last = latest_merge(&harness).await;
    let seen = revert_preview(&harness, &last).await;
    let undone = revert(&harness, &last, &seen).await;
    assert_eq!(StatusCode::OK, undone.status, "{}", undone.body);
    assert_eq!(theirs, only(&harness, PRACTICE).await, "what they had");
    assert_eq!(current, vec![only(&harness, HOSPITAL).await], "their own");
}
