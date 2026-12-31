// SPDX-FileCopyrightText: Cadasto B.V.
// SPDX-License-Identifier: BUSL-1.1

//! Whose a pseudonym is once a Source corrects the number that put its record into a person
//! (#1470), over PostgreSQL 18 and 19.
//!
//! Behind `FERROPIX_E2E`, by real ITI-83 answers. No steward is present: a current pseudonym
//! that can be of either stays with the first patient until one answers. Every number is
//! synthetic.
#![expect(
    clippy::disallowed_types,
    reason = "the test seam: the bodies are JSON values"
)]

use ferropix_operator_api::pseudonym::PseudonymQuestions;
use ferropix_testkit::containers::e2e_enabled;
use ferropix_testkit::synthetic::{HOSPITAL_DOMAIN, LABORATORY_DOMAIN};
use serde_json::json;

use super::apart::{HOSPITAL, LABORATORY, person_of};
use super::operator::{document, get};
use super::pixm::Harness;
use super::pseudonyms::{current_and_old, started};
use super::silent::carrying;
use super::taken_out::{asked, only, open_questions};
use super::unread::fed;

/// Feeds the hospital's H-1.
async fn hospital(harness: &Harness) {
    fed(harness, HOSPITAL_DOMAIN, "H-1", &json!({})).await;
}

/// Feeds the laboratory's record, which states the hospital's number `value`.
async fn laboratory(harness: &Harness, value: &str) {
    fed(harness, LABORATORY_DOMAIN, "L-1", &carrying(value)).await;
}

/// Asserts that the two records are of two patients now.
async fn are_two(harness: &Harness) {
    let (first, second) = (
        person_of(harness, "H-1").await,
        person_of(harness, "L-1").await,
    );
    assert_ne!(first, second, "the laboratory took its word back");
}

#[tokio::test]
async fn a_pseudonym_made_for_the_first_patient_alone_stays_with_them() {
    if !e2e_enabled() {
        return;
    }
    let harness = started().await;
    hospital(&harness).await;
    let made = only(&harness, HOSPITAL).await;
    laboratory(&harness, "H-1").await;
    assert_eq!(made, only(&harness, LABORATORY).await, "one person");
    laboratory(&harness, "H-2").await;
    are_two(&harness).await;
    assert_eq!(made, only(&harness, HOSPITAL).await);
    assert_ne!(made, only(&harness, LABORATORY).await, "their own");
    assert_eq!(0, open_questions(&harness).await, "nothing is in doubt");
}

#[tokio::test]
async fn a_pseudonym_made_for_the_record_that_leaves_goes_with_it() {
    if !e2e_enabled() {
        return;
    }
    let harness = started().await;
    laboratory(&harness, "H-1").await;
    let made = only(&harness, LABORATORY).await;
    hospital(&harness).await;
    assert_eq!(made, only(&harness, HOSPITAL).await, "one person");
    laboratory(&harness, "H-2").await;
    are_two(&harness).await;
    assert_eq!(made, only(&harness, LABORATORY).await, "it was made for it");
    assert_ne!(made, only(&harness, HOSPITAL).await, "their own");
    assert_eq!(0, open_questions(&harness).await, "nothing is in doubt");
}

#[tokio::test]
async fn a_current_pseudonym_of_either_stays_with_the_first_patient_and_a_steward_is_asked() {
    if !e2e_enabled() {
        return;
    }
    let harness = started().await;
    hospital(&harness).await;
    laboratory(&harness, "H-1").await;
    let made = only(&harness, HOSPITAL).await;
    laboratory(&harness, "H-2").await;
    are_two(&harness).await;
    let second = person_of(&harness, "L-1").await;
    let held: i64 = sqlx::query_scalar("SELECT count(*) FROM pix.pseudonym WHERE person_id = $1")
        .bind(second)
        .fetch_one(harness.store.pool())
        .await
        .expect("the pseudonyms of the second patient");
    assert_eq!(1, held, "they have one of their own before anybody asks");
    assert_eq!(made, only(&harness, HOSPITAL).await, "no record is emptied");
    assert_ne!(made, only(&harness, LABORATORY).await);
    let list = get(&harness, "/operator/pseudonyms/questions").await;
    let list: PseudonymQuestions = document(&list, "the list");
    assert_eq!(1, list.total, "a steward is asked");
    let row = &list.rows[0];
    assert!(!row.aside, "the first patient has it meanwhile");
    let named = row.second.as_ref().expect("whose record left");
    assert_eq!(second.to_string(), named.person);
}

#[tokio::test]
async fn a_number_corrected_back_closes_the_question_and_leaves_the_pseudonym() {
    if !e2e_enabled() {
        return;
    }
    let harness = started().await;
    hospital(&harness).await;
    laboratory(&harness, "H-1").await;
    let made = only(&harness, HOSPITAL).await;
    laboratory(&harness, "H-2").await;
    assert_eq!(1, open_questions(&harness).await, "a steward is asked");
    laboratory(&harness, "H-1").await;
    let (current, _old) = current_and_old(&asked(&harness, LABORATORY).await);
    assert_eq!(vec![made], current, "one person again");
    assert_eq!(0, open_questions(&harness).await, "nobody has to answer");
}
