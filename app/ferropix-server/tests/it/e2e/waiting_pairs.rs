// SPDX-FileCopyrightText: Cadasto B.V.
// SPDX-License-Identifier: BUSL-1.1

//! Pairs that wait while their records change, over PostgreSQL 19 (#1231,
//! #1232, #1233, #1234), behind `FERROPIX_E2E`: an open and a deferred pair
//! whose record changed are shown and scored on what the records state now
//! and decided on it, a removed record is never linked, the overview counts
//! a deferred pair that is back, a page past the end of the queue still
//! answers its total, and a pair whose two records a Source merged leaves the
//! queue (#1385).
//!
//! Every name, date and identifier is synthetic.

use ferropix_operator_api::candidate::{Candidate, CandidateRecord, Decided, Status};
use ferropix_operator_api::merge::MergeRecord;
use ferropix_operator_api::overview::Overview;
use ferropix_operator_api::patient::Grade;
use ferropix_testkit::containers::e2e_enabled;
use ferropix_testkit::synthetic::{HOSPITAL_DOMAIN, LABORATORY_DOMAIN};
use http::{Method, StatusCode};

use super::decisions::{body, candidate, decide, fed, pair, patient, queue};
use super::feeds::condition;
use super::operator::{document, get};
use super::pixm::{Harness, carrying, synthetic_seeds};
use super::undone::{merge_of, owner, resolved, undo};
use super::{BSN_SYSTEM, bsn};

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

/// Feeds the laboratory's `L-{n}` with another name and then another birth date, so
/// it shares no blocking key with the hospital's record any more. Both in one message
/// would wait for a steward, as one about another person (#1428).
async fn another_patient(harness: &Harness, n: usize) {
    let value = format!("L-{n}");
    let first = format!("1971-03-{:02}", n + 1);
    for birth in [first.as_str(), "1949-11-23"] {
        let named = patient(LABORATORY_DOMAIN, &value, "Quaadvliet", "Bram", birth);
        fed(harness, LABORATORY_DOMAIN, &value, &named).await;
    }
}

/// The side of `read` that shows the laboratory's record, with its version.
fn laboratory(read: &Candidate) -> &CandidateRecord {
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

/// The birth date of the patients who carry one number.
const BORN: &str = "1971-03-05";

/// Feeds `value` of `system` as Ada `family`, who carries the one number typed for all.
async fn numbered(harness: &Harness, system: &str, value: &str, family: &str) {
    let ada = patient(system, value, family, "Ada", BORN);
    let ada = carrying(&ada, BSN_SYSTEM, bsn(0).expose());
    fed(harness, system, value, &ada).await;
}

/// A harness in which the hospital's H-1 and `other` share a number under two family
/// names, with the pair that waits.
async fn waiting(other: (&str, &str)) -> (Harness, String) {
    let harness = Harness::start(synthetic_seeds()).await;
    numbered(&harness, HOSPITAL_DOMAIN, "H-1", "Vosterdijk").await;
    numbered(&harness, other.0, other.1, "Wolderink").await;
    let listed = queue(&harness, "").await;
    assert_eq!(1, listed.total, "the pair waits");
    let id = listed.rows[0].id.clone();
    (harness, id)
}

/// The latest merge that took the person `owner` answered for a number.
async fn merge_that_took(harness: &Harness, person: &[String]) -> String {
    let id = person[0].strip_prefix("Patient/").expect("a reference");
    merge_of(harness, id).await
}

/// The pairs the page of `merge` names as closed by it.
async fn closed_by(harness: &Harness, merge: &str) -> Vec<String> {
    let read = get(harness, &format!("/operator/merges/{merge}")).await;
    document::<MergeRecord>(&read, "the merge").closed
}

#[tokio::test]
async fn the_merge_a_source_sends_closes_the_pair_of_its_two_records() {
    if !e2e_enabled() {
        return;
    }
    for deferred in [false, true] {
        let (harness, id) = waiting((HOSPITAL_DOMAIN, "H-2")).await;
        if deferred {
            deferred_and_back(&harness, &id).await;
        }
        let former = owner(&harness, HOSPITAL_DOMAIN, "H-1").await;
        resolved(&harness, "H-1", "H-2", "Vosterdijk", BORN).await;
        assert_eq!(0, queue(&harness, "").await.total, "deferred: {deferred}");
        assert_eq!(Status::Linked, candidate(&harness, &id).await.status);
        let merge = merge_that_took(&harness, &former).await;
        assert_eq!(vec![id], closed_by(&harness, &merge).await);
    }
}

#[tokio::test]
async fn a_pair_of_a_replaced_record_waits_until_its_survivor_is_linked() {
    if !e2e_enabled() {
        return;
    }
    let (harness, id) = waiting((LABORATORY_DOMAIN, "L-1")).await;
    let other = patient(HOSPITAL_DOMAIN, "H-2", "Quaadvliet", "Mira", "1962-05-06");
    fed(&harness, HOSPITAL_DOMAIN, "H-2", &other).await;
    resolved(&harness, "H-1", "H-2", "Vosterdijk", BORN).await;
    let listed = queue(&harness, "").await;
    assert_eq!(2, listed.total, "the survivor is asked about beside it");
    assert_eq!(Status::Open, candidate(&harness, &id).await.status);
    let survivor = listed.rows.iter().find(|row| row.id != id).expect("a pair");
    let read = candidate(&harness, &survivor.id).await;
    let answer = decide(&harness, &survivor.id, &body("link", &read, "")).await;
    let decided: Decided = document(&answer, "the link");
    assert_eq!(0, queue(&harness, "").await.total, "one answer for both");
    assert_eq!(Status::Linked, candidate(&harness, &id).await.status);
    let merge = decided.merge.expect("two persons merged");
    assert_eq!(vec![id], closed_by(&harness, &merge).await);
}

#[tokio::test]
async fn the_undo_of_a_source_s_merge_asks_again_once_the_source_sends_the_patient() {
    if !e2e_enabled() {
        return;
    }
    let (harness, id) = waiting((HOSPITAL_DOMAIN, "H-2")).await;
    let former = owner(&harness, HOSPITAL_DOMAIN, "H-1").await;
    resolved(&harness, "H-1", "H-2", "Vosterdijk", BORN).await;
    let merge = merge_that_took(&harness, &former).await;
    undo(&harness, &merge).await;
    assert_eq!(former, owner(&harness, HOSPITAL_DOMAIN, "H-1").await);
    assert_eq!(0, queue(&harness, "").await.total, "the steward said it");
    numbered(&harness, HOSPITAL_DOMAIN, "H-1", "Vosterdijks").await;
    let again = queue(&harness, "").await;
    assert_eq!(1, again.total, "a new pair waits");
    assert_ne!(id, again.rows[0].id);
    assert_eq!(former, owner(&harness, HOSPITAL_DOMAIN, "H-1").await);
}
