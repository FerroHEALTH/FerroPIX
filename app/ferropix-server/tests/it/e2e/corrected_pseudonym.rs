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

use ferropix_operator_api::overview::Overview;
use ferropix_operator_api::pseudonym::{Place, PseudonymQuestions};
use ferropix_testkit::containers::e2e_enabled;
use ferropix_testkit::synthetic::{HOSPITAL_DOMAIN, LABORATORY_DOMAIN};
use serde_json::json;

use super::apart::{HOSPITAL, LABORATORY, person_of};
use super::operator::{document, get};
use super::pixm::Harness;
use super::pseudonyms::{current_and_old, mint_records, started};
use super::silent::carrying;
use super::taken_out::{asked, only, open_questions};
use super::unread::fed;
use super::{BSN_SYSTEM, bsn};

/// Feeds the hospital's record `value`.
pub(super) async fn hospital_as(harness: &Harness, value: &str) {
    fed(harness, HOSPITAL_DOMAIN, value, &json!({})).await;
}

/// Feeds the hospital's H-1.
async fn hospital(harness: &Harness) {
    hospital_as(harness, "H-1").await;
}

/// Feeds the laboratory's record, which states the hospital's number `value`.
pub(super) async fn laboratory(harness: &Harness, value: &str) {
    fed(harness, LABORATORY_DOMAIN, "L-1", &carrying(value)).await;
}

/// Asserts that the two records are of two patients now.
pub(super) async fn are_two(harness: &Harness) {
    let (first, second) = (
        person_of(harness, "H-1").await,
        person_of(harness, "L-1").await,
    );
    assert_ne!(first, second, "the laboratory took its word back");
}

/// Asserts that the corrected number left the current pseudonym `made` at the hospital's
/// patient, gave the other one of their own, and asks a steward whose it is, with a hint that it was made for the
/// patient of the record `made_for`.
async fn stays_and_is_asked_about(harness: &Harness, made: &str, made_for: &str) {
    are_two(harness).await;
    assert_eq!(made, only(harness, HOSPITAL).await, "no record is emptied");
    assert_ne!(made, only(harness, LABORATORY).await, "their own");
    let list = listed(harness).await;
    assert_eq!(1, list.total, "results of either can stand under it");
    let row = &list.rows[0];
    assert!(!row.aside, "the first patient has it meanwhile");
    let hint = match made_for {
        "H-1" => Place::First,
        other => Place::Other(person_of(harness, other).await.to_string()),
    };
    assert_eq!(Some(hint), row.made_for, "a hint, and no answer");
    let named =
        [row.first.as_ref(), row.others.first()].map(|one| one.map(|one| one.person.clone()));
    let patients = [
        person_of(harness, "H-1").await.to_string(),
        person_of(harness, "L-1").await.to_string(),
    ];
    assert_eq!(patients.map(Some), named);
}

#[tokio::test]
async fn a_pseudonym_made_for_the_first_patient_alone_stays_and_is_asked_about() {
    if !e2e_enabled() {
        return;
    }
    let harness = started().await;
    hospital(&harness).await;
    let made = only(&harness, HOSPITAL).await;
    laboratory(&harness, "H-1").await;
    assert_eq!(made, only(&harness, LABORATORY).await, "one person");
    laboratory(&harness, "H-2").await;
    stays_and_is_asked_about(&harness, &made, "H-1").await;
}

#[tokio::test]
async fn a_pseudonym_made_for_the_record_that_leaves_stays_and_is_asked_about() {
    if !e2e_enabled() {
        return;
    }
    let harness = started().await;
    laboratory(&harness, "H-1").await;
    let made = only(&harness, LABORATORY).await;
    hospital(&harness).await;
    assert_eq!(made, only(&harness, HOSPITAL).await, "one person");
    laboratory(&harness, "H-2").await;
    stays_and_is_asked_about(&harness, &made, "L-1").await;
}

#[tokio::test]
async fn a_record_whose_new_numbers_nobody_has_leaves_the_pseudonym_and_a_steward_is_asked() {
    if !e2e_enabled() {
        return;
    }
    let harness = started().await;
    hospital(&harness).await;
    let made = only(&harness, HOSPITAL).await;
    laboratory(&harness, "H-1").await;
    assert_eq!(made, only(&harness, LABORATORY).await, "one person");
    let nobodys = json!({"identifier": [
        {"system": LABORATORY_DOMAIN, "value": "L-1"},
        {"system": BSN_SYSTEM, "value": bsn(1).expose()},
        {"system": HOSPITAL_DOMAIN, "value": "H-7"}
    ]});
    fed(&harness, LABORATORY_DOMAIN, "L-1", &nobodys).await;
    stays_and_is_asked_about(&harness, &made, "H-1").await;
    laboratory(&harness, "H-1").await;
    let (current, _old) = current_and_old(&asked(&harness, LABORATORY).await);
    assert_eq!(vec![made], current, "the right numbers bring it back");
    assert_eq!(0, open_questions(&harness).await, "nobody has to answer");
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
    assert_eq!(None, row.made_for, "it was made for both");
    let named = row.others.first().expect("whose record left");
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

/// The questions as the steward's list reads them.
async fn listed(harness: &Harness) -> PseudonymQuestions {
    let list = get(harness, "/operator/pseudonyms/questions").await;
    document(&list, "the list")
}

#[tokio::test]
async fn a_former_pseudonym_of_either_is_named_at_nobody_and_asked_about_below_the_current_one() {
    if !e2e_enabled() {
        return;
    }
    let harness = started().await;
    hospital(&harness).await;
    laboratory(&harness, "H-1").await;
    let made = only(&harness, HOSPITAL).await;
    let person = person_of(&harness, "H-1").await;
    // One more that both records were there for, given to the person as a merge leaves it.
    let former: String = sqlx::query_scalar(
        "WITH merged AS (
             INSERT INTO pix.person (status, merged_into) VALUES ('merged', $1) RETURNING id
         )
         INSERT INTO pix.pseudonym (domain_id, person_id, value, minted_for)
         SELECT s.domain_id, m.id, gen_random_uuid(), $1 FROM pix.pseudonym s, merged m WHERE s.person_id = $1
         RETURNING value::text",
    )
    .bind(person)
    .fetch_one(harness.store.pool())
    .await
    .expect("a former one");
    laboratory(&harness, "H-2").await;
    are_two(&harness).await;
    assert_eq!(
        made,
        only(&harness, HOSPITAL).await,
        "the current one stays"
    );
    assert_ne!(former, only(&harness, LABORATORY).await);
    let asides: Vec<bool> = listed(&harness)
        .await
        .rows
        .iter()
        .map(|row| row.aside)
        .collect();
    assert_eq!(vec![false, true], asides);
    let overview = get(&harness, "/operator/overview").await;
    let overview: Overview = document(&overview, "the overview");
    let questions = overview.questions;
    assert_eq!((2, 1), (questions.open, questions.current_pseudonyms));
}

#[tokio::test]
async fn a_question_follows_the_record_to_the_patient_it_goes_to_next() {
    if !e2e_enabled() {
        return;
    }
    let harness = started().await;
    hospital(&harness).await;
    laboratory(&harness, "H-1").await;
    let made = only(&harness, HOSPITAL).await;
    fed(&harness, HOSPITAL_DOMAIN, "H-2", &json!({})).await;
    fed(&harness, HOSPITAL_DOMAIN, "H-3", &json!({})).await;
    laboratory(&harness, "H-2").await;
    laboratory(&harness, "H-3").await;
    let third = person_of(&harness, "L-1").await;
    let list = listed(&harness).await;
    let row = list
        .rows
        .iter()
        .find(|row| {
            row.first
                .as_ref()
                .is_some_and(|first| first.summary.name.is_some())
                && !row.aside
        })
        .expect("the question is open");
    let second = row.others.first().expect("whom the record is of now");
    assert_eq!(third.to_string(), second.person);
    assert_eq!(made, only(&harness, HOSPITAL).await, "it stays meanwhile");
}

/// The other patient of each question about a current pseudonym of the patient of H-1.
async fn asked_beside_the_first(harness: &Harness) -> Vec<Option<String>> {
    let first = person_of(harness, "H-1").await.to_string();
    let rows = listed(harness).await.rows.into_iter();
    rows.filter(|row| !row.aside && row.first.as_ref().is_some_and(|one| one.person == first))
        .map(|row| row.others.into_iter().next().map(|one| one.person))
        .collect()
}

/// The hospital's patients `values`, and the pseudonym of the one of H-1, which nobody joined
/// yet.
async fn older_pseudonym(values: &[&str]) -> (Harness, String) {
    let harness = started().await;
    for value in values {
        hospital_as(&harness, value).await;
    }
    let made = only(&harness, HOSPITAL).await;
    (harness, made)
}

#[tokio::test]
async fn the_question_about_an_older_pseudonym_follows_the_record_to_a_third_patient() {
    if !e2e_enabled() {
        return;
    }
    let (harness, made) = older_pseudonym(&["H-1", "H-2", "H-3"]).await;
    for number in ["H-1", "H-2", "H-3"] {
        laboratory(&harness, number).await;
    }
    let third = person_of(&harness, "L-1").await.to_string();
    assert_eq!(person_of(&harness, "H-3").await.to_string(), third);
    assert_eq!(
        vec![Some(third)],
        asked_beside_the_first(&harness).await,
        "the patient whose results can stand there"
    );
    assert_eq!(made, only(&harness, HOSPITAL).await, "it stays meanwhile");
}

#[tokio::test]
async fn the_question_about_an_older_pseudonym_closes_when_the_record_comes_back() {
    if !e2e_enabled() {
        return;
    }
    let (harness, made) = older_pseudonym(&["H-1", "H-2"]).await;
    laboratory(&harness, "H-1").await;
    laboratory(&harness, "H-2").await;
    let second = person_of(&harness, "H-2").await.to_string();
    assert_eq!(vec![Some(second)], asked_beside_the_first(&harness).await);
    laboratory(&harness, "H-1").await;
    let left = asked_beside_the_first(&harness).await;
    assert_eq!(Vec::<Option<String>>::new(), left, "nothing is in doubt");
    let (current, _old) = current_and_old(&asked(&harness, HOSPITAL).await);
    assert_eq!(vec![made], current, "it stays");
}

#[tokio::test]
async fn a_corrected_number_records_the_pseudonym_it_made() {
    if !e2e_enabled() {
        return;
    }
    let harness = started().await;
    hospital(&harness).await;
    laboratory(&harness, "H-1").await;
    let _made = only(&harness, HOSPITAL).await;
    let before = mint_records(&harness).await;
    laboratory(&harness, "H-2").await;
    assert_eq!(before + 1, mint_records(&harness).await);
}
