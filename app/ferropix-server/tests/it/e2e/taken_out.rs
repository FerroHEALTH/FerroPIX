// SPDX-FileCopyrightText: Cadasto B.V.
// SPDX-License-Identifier: BUSL-1.1

//! Whose a pseudonym is once a steward takes a record out (#1466), over PostgreSQL 18 and 19.
//!
//! Behind `FERROPIX_E2E`: a pseudonym belongs to the records its person held when it was
//! made, so after "Take out" a real ITI-83 answer names it at that patient alone, whichever
//! of the two is the older. Every name, date and identifier is synthetic.

use ferropix_testkit::containers::e2e_enabled;
use ferropix_testkit::synthetic::HOSPITAL_DOMAIN;
use http::{Method, StatusCode, header};

use super::apart::{HOSPITAL, LABORATORY, feed, page, separate};
use super::operator::post;
use super::pixm::{Answer, Harness, pix_uri};
use super::pseudonyms::{EHR, NAMESPACE, current_and_old, started, token};

/// The hospital's record, then the laboratory's: the hospital's patient is the older.
pub(super) const HOSPITAL_FIRST: [(&str, &str); 2] = [HOSPITAL, LABORATORY];

/// The laboratory's patient is the older.
pub(super) const LABORATORY_FIRST: [(&str, &str); 2] = [LABORATORY, HOSPITAL];

/// ITI-83 from `record` for its clinical pseudonym, as the clinical record asks it.
pub(super) async fn asked(harness: &Harness, (system, value): (&str, &str)) -> Answer {
    harness
        .send(
            Method::GET,
            &pix_uri(system, value, &[NAMESPACE]),
            Some(&token(harness, EHR)),
            &[(header::ACCEPT, "application/fhir+json")],
            None,
        )
        .await
}

/// The one pseudonym of `record`, which has no other.
pub(super) async fn only(harness: &Harness, record: (&str, &str)) -> String {
    let (current, old) = current_and_old(&asked(harness, record).await);
    assert_eq!((1, 0), (current.len(), old.len()), "{record:?} has one");
    current[0].clone()
}

/// Two persons with a pseudonym each, made in `order`, that one number then joins, and the
/// pseudonyms of the hospital's and of the laboratory's.
pub(super) async fn merged(order: [(&str, &str); 2]) -> (Harness, String, String) {
    let harness = started().await;
    for (record, given) in order.into_iter().zip(["Ada", "Bea"]) {
        feed(&harness, record, given, None).await;
    }
    let hospital = only(&harness, HOSPITAL).await;
    let laboratory = only(&harness, LABORATORY).await;
    assert_ne!(hospital, laboratory, "two persons");
    for record in order {
        feed(&harness, record, "Ada", Some(0)).await;
    }
    let (current, old) = current_and_old(&asked(&harness, HOSPITAL).await);
    assert_eq!((1, 1), (current.len(), old.len()), "one person with both");
    (harness, hospital, laboratory)
}

/// Asserts that the laboratory's record is taken out and each patient has the one pseudonym
/// they had before the merge.
async fn each_has_their_own(order: [(&str, &str); 2]) {
    let (harness, hospital, laboratory) = merged(order).await;
    let before = page(&harness, "H-1").await;
    let version = before
        .records
        .iter()
        .find(|record| record.domain.system != HOSPITAL_DOMAIN)
        .expect("the laboratory's record")
        .version;
    let taken = separate(&harness, &before, version, "two patients").await;
    assert_eq!(StatusCode::OK, taken.status, "{}", taken.body);
    let told = |answer: &Answer| current_and_old(answer);
    assert_eq!(
        (vec![hospital], Vec::new()),
        told(&asked(&harness, HOSPITAL).await),
        "the hospital's patient has their own alone"
    );
    assert_eq!(
        (vec![laboratory], Vec::new()),
        told(&asked(&harness, LABORATORY).await),
        "the laboratory's patient has theirs back"
    );
}

#[tokio::test]
async fn taking_out_the_younger_of_two_merged_gives_each_their_pseudonym_back() {
    if e2e_enabled() {
        each_has_their_own(HOSPITAL_FIRST).await;
    }
}

#[tokio::test]
async fn taking_out_the_older_of_two_merged_gives_each_their_pseudonym_back() {
    if e2e_enabled() {
        each_has_their_own(LABORATORY_FIRST).await;
    }
}

/// Feeds the records of `order`, the first with a pseudonym before the second joined it, takes
/// the laboratory's out, and asserts that the first alone keeps it.
async fn the_first_keeps_it(order: [(&str, &str); 2]) {
    let harness = started().await;
    let [first, second] = order;
    feed(&harness, first, "Ada", Some(0)).await;
    let made = only(&harness, first).await;
    feed(&harness, second, "Ada", Some(0)).await;
    assert_eq!(made, only(&harness, second).await, "one person");
    let before = page(&harness, "H-1").await;
    let taken = separate(&harness, &before, 1, "two patients").await;
    assert_eq!(StatusCode::OK, taken.status, "{}", taken.body);
    assert_eq!(made, only(&harness, first).await, "it was made for them");
    assert_ne!(made, only(&harness, second).await, "a new one of their own");
}

#[tokio::test]
async fn a_pseudonym_made_before_the_record_joined_stays_with_the_patient_it_was_made_for() {
    if e2e_enabled() {
        the_first_keeps_it(HOSPITAL_FIRST).await;
    }
}

#[tokio::test]
async fn a_pseudonym_made_for_the_record_taken_out_goes_with_it() {
    if e2e_enabled() {
        the_first_keeps_it(LABORATORY_FIRST).await;
    }
}

#[tokio::test]
async fn a_pseudonym_made_while_both_were_one_is_asked_about() {
    if !e2e_enabled() {
        return;
    }
    let harness = started().await;
    feed(&harness, HOSPITAL, "Ada", Some(0)).await;
    feed(&harness, LABORATORY, "Ada", Some(0)).await;
    let made = only(&harness, HOSPITAL).await;
    let before = page(&harness, "H-1").await;
    let taken = separate(&harness, &before, 1, "two patients").await;
    assert_eq!(StatusCode::CONFLICT, taken.status, "{}", taken.body);
    assert!(!taken.body.contains(&made), "no refusal names it");
    assert_eq!(made, only(&harness, LABORATORY).await, "nothing changed");
}

/// Takes the laboratory's record out of the hospital's person and says `whose` a pseudonym is.
pub(super) async fn taken_out_as(harness: &Harness, whose: &str) -> Answer {
    let before = page(harness, "H-1").await;
    let record = before
        .records
        .iter()
        .find(|record| record.domain.system != HOSPITAL_DOMAIN)
        .expect("the laboratory's record");
    post(
        harness,
        &format!("/operator/persons/{}/separate", before.id),
        &format!(
            r#"{{"record":"{}","version":{},"pseudonyms":"{whose}","reason":"two patients"}}"#,
            record.id, record.version
        ),
    )
    .await
}

/// One person of both records, with a pseudonym made since, and the pseudonym.
pub(super) async fn made_while_one(order: [(&str, &str); 2]) -> (Harness, String) {
    let harness = started().await;
    for record in order {
        feed(&harness, record, "Ada", Some(0)).await;
    }
    let made = only(&harness, HOSPITAL).await;
    (harness, made)
}

/// How many questions about a pseudonym are open.
pub(super) async fn open_questions(harness: &Harness) -> i64 {
    sqlx::query_scalar("SELECT count(*) FROM pix.pseudonym_question WHERE state = 'open'")
        .fetch_one(harness.store.pool())
        .await
        .expect("the questions")
}

#[tokio::test]
async fn a_pseudonym_nobody_can_place_is_named_at_nobody_and_both_get_a_new_one() {
    if !e2e_enabled() {
        return;
    }
    for order in [HOSPITAL_FIRST, LABORATORY_FIRST] {
        let (harness, made) = made_while_one(order).await;
        let taken = taken_out_as(&harness, "unknown").await;
        assert_eq!(StatusCode::OK, taken.status, "{}", taken.body);
        let hospital = only(&harness, HOSPITAL).await;
        let laboratory = only(&harness, LABORATORY).await;
        assert_ne!(hospital, laboratory, "each has their own");
        assert!(
            ![&hospital, &laboratory].contains(&&made),
            "named at nobody"
        );
        assert_eq!(1, open_questions(&harness).await, "a steward is asked");
    }
}

#[tokio::test]
async fn a_pseudonym_goes_to_the_patient_the_steward_says() {
    if !e2e_enabled() {
        return;
    }
    for (whose, theirs, other) in [
        ("this-patient", HOSPITAL, LABORATORY),
        ("other-patient", LABORATORY, HOSPITAL),
    ] {
        let (harness, made) = made_while_one(HOSPITAL_FIRST).await;
        let taken = taken_out_as(&harness, whose).await;
        assert_eq!(StatusCode::OK, taken.status, "{}", taken.body);
        assert_eq!(made, only(&harness, theirs).await, "{whose}");
        assert_ne!(made, only(&harness, other).await, "{whose}: a new one");
        assert_eq!(0, open_questions(&harness).await, "nothing is left to ask");
    }
}
