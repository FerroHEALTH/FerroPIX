// SPDX-FileCopyrightText: Cadasto B.V.
// SPDX-License-Identifier: BUSL-1.1

//! Pairs that wait while their records change, over PostgreSQL 19 (#1231,
//! #1232, #1233, #1234), behind `FERROPIX_E2E`: an open and a deferred pair
//! whose record changed are shown and scored on what the records state now
//! and decided on it, a removed record is never linked, the overview counts
//! a deferred pair that is back, and a page past the end of the queue still
//! answers its total.
//!
//! Every name, date and identifier is synthetic.

use ferropix_operator_api::candidate::{Candidate, Decided, Status};
use ferropix_operator_api::overview::Overview;
use ferropix_operator_api::patient::Grade;
use ferropix_testkit::containers::e2e_enabled;
use ferropix_testkit::synthetic::LABORATORY_DOMAIN;
use http::{Method, StatusCode};

use super::decisions::{body, candidate, decide, fed, pair, patient, queue};
use super::feeds::condition;
use super::operator::{document, get};
use super::pixm::{Harness, synthetic_seeds};

/// Puts the pair `id` off to a day that has come already.
async fn deferred_and_back(harness: &Harness, id: &str) {
    let read = candidate(harness, id).await;
    let answer = decide(
        harness,
        id,
        &body("defer", &read, r#","until":"2999-01-01""#),
    )
    .await;
    assert_eq!(StatusCode::OK, answer.status, "{}", answer.body);
    sqlx::query(
        "UPDATE pix.candidate SET deferred_until = now() - interval '1 day' WHERE id = $1::uuid",
    )
    .bind(id)
    .execute(harness.store.pool())
    .await
    .expect("the day comes");
}

/// Feeds the laboratory's `L-{n}` with another family name and birth date, so
/// it shares no blocking key with the hospital's record any more.
async fn another_patient(harness: &Harness, n: usize) {
    let value = format!("L-{n}");
    fed(
        harness,
        LABORATORY_DOMAIN,
        &value,
        &patient(
            LABORATORY_DOMAIN,
            &value,
            "Quaadvliet",
            "Bram",
            "1949-11-23",
        ),
    )
    .await;
}

/// The side of `read` that shows the laboratory's record, with its version.
fn laboratory(read: &Candidate) -> &ferropix_operator_api::candidate::CandidateRecord {
    [&read.a, &read.b]
        .into_iter()
        .find(|record| record.domain.system == LABORATORY_DOMAIN)
        .expect("the laboratory's record")
}

/// Asserts that the pair `id` shows the laboratory's current record, scored on
/// it, and that a not-a-match on what it shows is taken.
async fn shown_as_it_is_now(harness: &Harness, id: &str) {
    let listed = queue(harness, "").await;
    assert_eq!(1, listed.total, "the pair waits");
    let row = &listed.rows[0];
    assert!(row.changed, "the list says that it changed");
    assert!(
        [&row.a, &row.b]
            .iter()
            .any(|side| side.summary.name.as_deref() == Some("Bram Quaadvliet")),
        "the list shows the current name"
    );
    let read = candidate(harness, id).await;
    assert!(read.changed, "the page says that it changed");
    let record = laboratory(&read);
    assert_eq!(record.head_version, record.version, "the current version");
    assert_eq!(
        Some("1949-11-23"),
        record.demographics.birth_date.as_deref()
    );
    assert!(
        read.score < 0.01,
        "scored on the two as they are: {}",
        read.score
    );
    assert_eq!(
        Grade::Possible,
        read.grade,
        "the least a waiting pair grades"
    );
    let decided: Decided = document(
        &decide(harness, id, &body("not-a-match", &read, "")).await,
        "a decision on the current records",
    );
    assert_eq!(Status::NotAMatch, decided.status);
    let after = candidate(harness, id).await;
    assert_eq!(
        (read.a.version, read.b.version),
        (after.a.version, after.b.version),
        "the decision is held against the versions the steward read"
    );
    assert_eq!(read.evidence, after.evidence, "with the evidence they saw");
}

#[tokio::test]
async fn an_open_pair_whose_record_changed_is_shown_and_decided_as_it_is_now() {
    if !e2e_enabled() {
        return;
    }
    let harness = Harness::start(synthetic_seeds()).await;
    pair(&harness, 1, "Vosterdijk").await;
    let id = queue(&harness, "").await.rows[0].id.clone();
    let before = candidate(&harness, &id).await;
    assert!(!before.changed && !before.gone);
    another_patient(&harness, 1).await;
    let stale = decide(&harness, &id, &body("link", &before, "")).await;
    assert_eq!(
        StatusCode::CONFLICT,
        stale.status,
        "a decision on what was read before the change is refused: {}",
        stale.body
    );
    shown_as_it_is_now(&harness, &id).await;
}

#[tokio::test]
async fn a_deferred_pair_whose_record_changed_is_shown_and_decided_as_it_is_now() {
    if !e2e_enabled() {
        return;
    }
    let harness = Harness::start(synthetic_seeds()).await;
    pair(&harness, 2, "Hollemink").await;
    let id = queue(&harness, "").await.rows[0].id.clone();
    deferred_and_back(&harness, &id).await;
    another_patient(&harness, 2).await;
    shown_as_it_is_now(&harness, &id).await;
}

#[tokio::test]
async fn a_not_a_match_on_a_changed_pair_holds_until_a_record_changes_again() {
    if !e2e_enabled() {
        return;
    }
    let harness = Harness::start(synthetic_seeds()).await;
    pair(&harness, 3, "Terwolde").await;
    let id = queue(&harness, "").await.rows[0].id.clone();
    deferred_and_back(&harness, &id).await;
    let renamed = patient(LABORATORY_DOMAIN, "L-3", "Terwolde", "Adah", "1971-03-04");
    fed(&harness, LABORATORY_DOMAIN, "L-3", &renamed).await;
    let read = candidate(&harness, &id).await;
    assert!(read.changed);
    let answer = decide(&harness, &id, &body("not-a-match", &read, "")).await;
    assert_eq!(StatusCode::OK, answer.status, "{}", answer.body);
    fed(&harness, LABORATORY_DOMAIN, "L-3", &renamed).await;
    assert_eq!(
        0,
        queue(&harness, "").await.total,
        "the same record again leaves the decision standing"
    );
}

#[tokio::test]
async fn a_pair_whose_record_was_removed_is_held_apart_and_never_linked() {
    if !e2e_enabled() {
        return;
    }
    let harness = Harness::start(synthetic_seeds()).await;
    pair(&harness, 4, "Brakelinga").await;
    let id = queue(&harness, "").await.rows[0].id.clone();
    let removal = format!("/fhir/Patient?{}", condition(LABORATORY_DOMAIN, "L-4"));
    let removed = harness
        .send(Method::DELETE, &removal, Some(&harness.source()), &[], None)
        .await;
    assert!(removed.status.is_success(), "{}", removed.body);
    let read = candidate(&harness, &id).await;
    assert!(read.gone, "the page says that a record is gone");
    let link = decide(&harness, &id, &body("link", &read, "")).await;
    assert_eq!(StatusCode::CONFLICT, link.status, "{}", link.body);
    let apart = decide(&harness, &id, &body("not-a-match", &read, "")).await;
    assert_eq!(StatusCode::OK, apart.status, "{}", apart.body);
    assert_eq!(0, queue(&harness, "").await.total, "out of the queue");
}

#[tokio::test]
async fn the_overview_counts_a_deferred_pair_once_its_day_has_come() {
    if !e2e_enabled() {
        return;
    }
    let harness = Harness::start(synthetic_seeds()).await;
    pair(&harness, 5, "Oldenzijl").await;
    let id = queue(&harness, "").await.rows[0].id.clone();
    deferred_and_back(&harness, &id).await;
    let back: Overview = document(&get(&harness, "/operator/overview").await, "the overview");
    assert_eq!((1, 0), (back.queue.open, back.queue.deferred));
    assert_eq!(1, back.oldest.len(), "and lists it");
}

#[tokio::test]
async fn a_page_past_the_end_of_the_queue_answers_the_total() {
    if !e2e_enabled() {
        return;
    }
    let harness = Harness::start(synthetic_seeds()).await;
    pair(&harness, 6, "Zandvoorde").await;
    let past = queue(&harness, "?offset=50").await;
    assert_eq!(0, past.rows.len(), "no pair on the page");
    assert_eq!(1, past.total, "a pair waits on the first page");
    assert_eq!(None, past.next);
}
