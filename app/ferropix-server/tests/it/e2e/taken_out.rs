// SPDX-FileCopyrightText: Cadasto B.V.
// SPDX-License-Identifier: BUSL-1.1

//! Whose a pseudonym is once a steward takes a record out (#1466), over PostgreSQL 18 and 19.
//!
//! Behind `FERROPIX_E2E`: a pseudonym belongs to the records its person held when it was
//! made. The current one was in use while both patients were one, so it stays with the person
//! the record leaves and a steward is asked whose it is (#1472). A real ITI-83 answer shows it. Every name, date and identifier is synthetic.

use ferropix_operator_api::pseudonym::{Place, PseudonymQuestion, PseudonymQuestions};
use ferropix_testkit::containers::e2e_enabled;
use ferropix_testkit::synthetic::HOSPITAL_DOMAIN;
use http::{Method, StatusCode, header};

use super::apart::{HOSPITAL, LABORATORY, feed, page, person_of, separate};
use super::operator::{document, get};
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
    let asked_of = asked_about(&harness, &taken).await;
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
    let places: Vec<_> = asked_of
        .iter()
        .map(|row| (row.aside, row.made_for.clone()))
        .collect();
    assert_eq!(
        vec![(false, Some(Place::First)); 2],
        places,
        "each has their own, and results of the other can stand under it"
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

/// The questions `taken` says are open, as the list a steward reads names them.
pub(super) async fn asked_about(harness: &Harness, taken: &Answer) -> Vec<PseudonymQuestion> {
    let ids: Vec<String> =
        serde_json::from_value(taken.json()["questions"].clone()).unwrap_or_default();
    let list = get(harness, "/operator/pseudonyms/questions").await;
    let list: PseudonymQuestions = document(&list, "the list");
    let mut open: Vec<&str> = list.rows.iter().map(|row| row.id.as_str()).collect();
    let mut told: Vec<&str> = ids.iter().map(String::as_str).collect();
    open.sort_unstable();
    told.sort_unstable();
    assert_eq!(open, told, "the steward is told of each question at once");
    list.rows
}

/// Asserts that `taken` left the current pseudonym `made` with the hospital's patient, gave the
/// laboratory's one of their own, and asks whose it is, with the hint `made_for`.
pub(super) async fn stays_and_is_asked(
    harness: &Harness,
    taken: &Answer,
    (made, made_for): (&str, Option<&str>),
) {
    assert_eq!(StatusCode::OK, taken.status, "{}", taken.body);
    assert_eq!(made, only(harness, HOSPITAL).await, "no record is emptied");
    assert_ne!(made, only(harness, LABORATORY).await, "a new one");
    let rows = asked_about(harness, taken).await;
    assert_eq!(1, rows.len(), "results of either can stand under it");
    assert!(!rows[0].aside, "the first patient has it meanwhile");
    let hint = match made_for {
        None => None,
        Some("H-1") => Some(Place::First),
        Some(other) => Some(Place::Other(person_of(harness, other).await.to_string())),
    };
    assert_eq!(hint, rows[0].made_for, "a hint, and no answer");
    let named =
        [rows[0].first.as_ref(), rows[0].others.first()].map(|one| one.map(|one| &one.person));
    let patients = [
        person_of(harness, "H-1").await.to_string(),
        person_of(harness, "L-1").await.to_string(),
    ];
    assert_eq!(patients.each_ref().map(Some), named);
}

/// Feeds the records of `order`, the first with a pseudonym before the second joined it, takes
/// the laboratory's out, and asserts that the pseudonym stays and is asked about.
async fn made_for_one(order: [(&str, &str); 2], made_for: &str) {
    let harness = started().await;
    let [first, second] = order;
    feed(&harness, first, "Ada", Some(0)).await;
    let made = only(&harness, first).await;
    feed(&harness, second, "Ada", Some(0)).await;
    assert_eq!(made, only(&harness, second).await, "one person");
    let taken = taken_out(&harness).await;
    stays_and_is_asked(&harness, &taken, (&made, Some(made_for))).await;
}

#[tokio::test]
async fn a_pseudonym_made_before_the_record_joined_stays_and_is_asked_about() {
    if e2e_enabled() {
        made_for_one(HOSPITAL_FIRST, "H-1").await;
    }
}

#[tokio::test]
async fn a_pseudonym_made_for_the_record_taken_out_stays_and_is_asked_about() {
    if e2e_enabled() {
        made_for_one(LABORATORY_FIRST, "L-1").await;
    }
}

#[tokio::test]
async fn a_pseudonym_made_while_both_were_one_stays_and_is_asked_about() {
    if !e2e_enabled() {
        return;
    }
    for order in [HOSPITAL_FIRST, LABORATORY_FIRST] {
        let (harness, made) = made_while_one(order).await;
        let taken = taken_out(&harness).await;
        stays_and_is_asked(&harness, &taken, (&made, None)).await;
    }
}

/// Takes the laboratory's record out of the hospital's person.
pub(super) async fn taken_out(harness: &Harness) -> Answer {
    let before = page(harness, "H-1").await;
    let record = before
        .records
        .iter()
        .find(|record| record.domain.system != HOSPITAL_DOMAIN)
        .expect("the laboratory's record");
    separate(harness, &before, record.version, "two patients").await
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
