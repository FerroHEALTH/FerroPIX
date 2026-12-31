// SPDX-FileCopyrightText: Cadasto B.V.
// SPDX-License-Identifier: BUSL-1.1

//! The erasure of a patient while it is open whose a pseudonym is (#1466).

use ferropix_testkit::containers::e2e_enabled;
use http::StatusCode;
use uuid::Uuid;

use super::super::corrected_pseudonym::{hospital_as, laboratory};
use super::super::operator::post;
use super::super::pixm::{Harness, synthetic_seeds};
use super::super::placed::set_aside;
use super::super::pseudonyms::started;
use super::super::taken_out::only;
use super::{HOSPITAL, LABORATORY, asked, both, count, erased, holding, person_of, record};

/// The laboratory's record taken out of the person of both, who had one pseudonym, and
/// the pseudonym.
async fn taken_out() -> (Harness, Uuid) {
    let harness = Harness::start(synthetic_seeds()).await;
    both(&harness).await;
    let person = person_of(&harness, HOSPITAL).await;
    let value: Uuid = sqlx::query_scalar(
        "WITH d AS (
             INSERT INTO pix.pseudonym_domain (namespace, name)
             VALUES ('urn:oid:2.999.77', 'Research') RETURNING id
         )
         INSERT INTO pix.pseudonym (person_id, domain_id, value)
         SELECT $1::uuid, d.id, uuidv4() FROM d RETURNING value",
    )
    .bind(&person)
    .fetch_one(harness.store.pool())
    .await
    .expect("a pseudonym");
    let (id, version) = record(&harness.store, LABORATORY.1).await;
    let body = format!(r#"{{"record":"{id}","version":{version},"reason":"two patients"}}"#);
    let taken = post(
        &harness,
        &format!("/operator/persons/{person}/separate"),
        &body,
    )
    .await;
    assert_eq!(StatusCode::OK, taken.status, "{}", taken.body);
    (harness, value)
}

/// The patients the open questions name, those erased left out.
async fn named(harness: &Harness) -> Vec<Vec<String>> {
    sqlx::query_scalar(
        "SELECT array_remove(first_person || ARRAY(
                    SELECT o.person FROM pix.pseudonym_question_other o
                    WHERE o.question = pseudonym_question.id), NULL)::text[]
         FROM pix.pseudonym_question WHERE state = 'open'",
    )
    .fetch_all(harness.store.pool())
    .await
    .expect("the questions")
}

/// Erases both patients, the hospital's first, and asserts that the question stays for the
/// other one alone, and that nothing is left of either, the pseudonym `value` included.
async fn both_erased(harness: &Harness, value: Uuid) {
    let value = value.to_string();
    let (first, second) = (
        person_of(harness, HOSPITAL).await,
        person_of(harness, LABORATORY).await,
    );
    let mut one = asked(&harness.store, HOSPITAL).await;
    one.pseudonyms_settled = true;
    erased(&harness.store, &one).await.expect("the first goes");
    assert_eq!(vec![vec![second.clone()]], named(harness).await);
    assert_eq!(Vec::<String>::new(), holding(harness, &[&first]).await);
    assert!(
        !holding(harness, &[&value]).await.is_empty(),
        "it can be theirs"
    );

    let mut other = asked(&harness.store, LABORATORY).await;
    other.pseudonyms_settled = true;
    erased(&harness.store, &other)
        .await
        .expect("the other goes");
    assert_eq!(0, count(&harness.store, "pseudonym_question").await);
    let left = holding(harness, &[&first, &second, &value]).await;
    assert_eq!(Vec::<String>::new(), left);
    assert_eq!(0, count(&harness.store, "person").await, "nor a person");
}

#[tokio::test]
async fn a_question_stays_for_the_other_patient_and_goes_with_the_last() {
    if !e2e_enabled() {
        return;
    }
    let (harness, value) = taken_out().await;
    set_aside(&harness).await;
    both_erased(&harness, value).await;
}

#[tokio::test]
async fn a_pseudonym_the_erased_patient_still_had_is_kept_for_the_other_one() {
    if !e2e_enabled() {
        return;
    }
    let (harness, value) = taken_out().await;
    both_erased(&harness, value).await;
}

#[tokio::test]
async fn a_pseudonym_that_can_be_of_a_third_patient_now_outlives_the_two_of_the_question_before() {
    if !e2e_enabled() {
        return;
    }
    let (harness, value) = taken_out().await;
    set_aside(&harness).await;
    // As a question follows the record to the next patient it goes to (#1470).
    for statement in [
        "UPDATE pix.pseudonym_question SET state = 'first', answered_at = now() WHERE value = $1",
        "WITH third AS (INSERT INTO pix.person DEFAULT VALUES RETURNING id), asked AS (
             INSERT INTO pix.pseudonym_question (value, first_person, aside)
             SELECT q.value, q.first_person, true
             FROM pix.pseudonym_question q WHERE q.value = $1 RETURNING id
         )
         INSERT INTO pix.pseudonym_question_other (question, person)
         SELECT a.id, t.id FROM asked a, third t",
    ] {
        sqlx::query(statement)
            .bind(value)
            .execute(harness.store.pool())
            .await
            .expect("the question is about a third patient");
    }
    for record in [HOSPITAL, LABORATORY] {
        let mut one = asked(&harness.store, record).await;
        one.pseudonyms_settled = true;
        erased(&harness.store, &one).await.expect("one goes");
    }
    let left = holding(&harness, &[&value.to_string()]).await;
    assert!(!left.is_empty(), "it can be the third patient's");
    assert_eq!(1, named(&harness).await.len(), "who is still asked about");
}

/// What was last said of each question about `value` that is closed.
async fn closed(harness: &Harness, value: Uuid) -> Vec<(bool, String)> {
    sqlx::query_as(
        "SELECT aside, stated_at::text FROM pix.pseudonym_question
         WHERE value = $1 AND state <> 'open' ORDER BY id",
    )
    .bind(value)
    .fetch_all(harness.store.pool())
    .await
    .expect("the closed questions")
}

#[tokio::test]
async fn a_current_pseudonym_that_moved_on_to_a_third_patient_outlives_the_first_two() {
    if !e2e_enabled() {
        return;
    }
    let harness = started().await;
    for number in ["H-1", "H-2", "H-3"] {
        hospital_as(&harness, number).await;
    }
    laboratory(&harness, "H-1").await;
    let made = only(&harness, (HOSPITAL.0, "H-1")).await;
    let value: Uuid = made.parse().expect("a pseudonym");
    laboratory(&harness, "H-2").await;
    laboratory(&harness, "H-3").await;
    let third = person_of(&harness, (LABORATORY.0, "L-1", "")).await;
    let before = closed(&harness, value).await;
    assert_eq!(1, before.len(), "the second patient is out of the question");

    let mut one = asked(&harness.store, (HOSPITAL.0, "H-1", "")).await;
    one.pseudonyms_settled = true;
    erased(&harness.store, &one).await.expect("the first goes");
    let after = closed(&harness, value).await;
    assert_eq!(before, after, "a closed question is not stated anew");

    let mut one = asked(&harness.store, (HOSPITAL.0, "H-2", "")).await;
    one.pseudonyms_settled = true;
    erased(&harness.store, &one).await.expect("the second goes");
    let left = holding(&harness, &[&made]).await;
    assert!(!left.is_empty(), "it can be the third patient's");
    let named = named(&harness).await;
    assert!(!named.is_empty(), "a steward is asked");
    assert!(named.iter().all(|one| *one == [third.clone()]));
}
