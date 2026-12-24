// SPDX-FileCopyrightText: Cadasto B.V.
// SPDX-License-Identifier: BUSL-1.1

//! What a person's page leaves nothing out of, over PostgreSQL 19 (#1238),
//! behind `FERROPIX_E2E`: a decision that keeps two persons apart is in the
//! history and the trail of both, the merge an undo may take back is named
//! after a later one was undone, and a record of a retired domain stays on
//! the page and in the count.
//!
//! Every name, date and identifier is synthetic.

use ferropix_operator_api::actions::Actions;
use ferropix_operator_api::candidate::Decided;
use ferropix_operator_api::merge::Outcome;
use ferropix_operator_api::person::{HistoryEvent, Person};
use ferropix_operator_api::persons::Persons;
use ferropix_testkit::containers::e2e_enabled;
use ferropix_testkit::synthetic::{HOSPITAL_DOMAIN, LABORATORY_DOMAIN, PRACTICE_DOMAIN};

use super::decisions::{body, candidate, decide, pair, queue};
use super::merges::{merge, person, preview, revert, revert_preview};
use super::operator::{document, get};
use super::pixm::{Harness, synthetic_seeds};

/// Reads the page of the person `id`.
async fn page(harness: &Harness, id: &str) -> Person {
    document(
        &get(harness, &format!("/operator/persons/{id}")).await,
        "the person",
    )
}

/// Merges the person `merged` into `survivor` and returns the merge.
async fn merged(harness: &Harness, survivor: &str, merged: &str) -> String {
    let seen = preview(harness, survivor, merged).await;
    document::<Outcome>(&merge(harness, &seen).await, "the merge").merge
}

#[tokio::test]
async fn a_decision_that_keeps_two_persons_apart_is_in_the_history_of_both() {
    if !e2e_enabled() {
        return;
    }
    let harness = Harness::start(synthetic_seeds()).await;
    pair(&harness, 1, "Vosterdijk").await;
    let id = queue(&harness, "").await.rows[0].id.clone();
    let read = candidate(&harness, &id).await;
    let until = r#","until":"2999-01-01""#;
    for (verdict, extra) in [("defer", until), ("not-a-match", "")] {
        let _decided: Decided = document(
            &decide(&harness, &id, &body(verdict, &read, extra)).await,
            verdict,
        );
        for person in [&read.a.person, &read.b.person] {
            let shown = page(&harness, person).await;
            assert!(
                shown.history.iter().any(|entry| matches!(
                    &entry.event,
                    HistoryEvent::Action { kind, .. } if kind == verdict
                )),
                "{verdict} is in the history of each person"
            );
            let trail: Actions = document(
                &get(
                    &harness,
                    &format!("/operator/actions?kind={verdict}&person={person}"),
                )
                .await,
                "the trail of the person",
            );
            assert_eq!(1, trail.total, "{verdict} is in the trail of each person");
        }
    }
}

#[tokio::test]
async fn the_merge_before_an_undone_one_can_be_undone_from_the_page() {
    if !e2e_enabled() {
        return;
    }
    let harness = Harness::start(synthetic_seeds()).await;
    let a = person(&harness, HOSPITAL_DOMAIN, "H-1", "Ostendorp", "1950-01-02").await;
    let b = person(
        &harness,
        LABORATORY_DOMAIN,
        "L-1",
        "Quaadvliet",
        "1962-05-06",
    )
    .await;
    let c = person(&harness, PRACTICE_DOMAIN, "P-1", "Ruwhorst", "1977-09-10").await;
    assert_eq!(None, page(&harness, &a).await.undo, "nothing to undo yet");
    let first = merged(&harness, &a, &b).await;
    let second = merged(&harness, &a, &c).await;
    assert_eq!(Some(&second), page(&harness, &a).await.undo.as_ref());
    let seen = revert_preview(&harness, &second).await;
    document::<Outcome>(&revert(&harness, &second, &seen).await, "the undo");
    assert_eq!(
        Some(&first),
        page(&harness, &a).await.undo.as_ref(),
        "the merge before the undone one is next"
    );
    assert_eq!(
        None,
        page(&harness, &b).await.undo,
        "none for a merged person"
    );
}

#[tokio::test]
async fn a_record_of_a_retired_domain_stays_on_the_page_and_in_the_count() {
    if !e2e_enabled() {
        return;
    }
    let harness = Harness::start(synthetic_seeds()).await;
    let a = person(
        &harness,
        HOSPITAL_DOMAIN,
        "H-1",
        "Steenwijkel",
        "1981-02-03",
    )
    .await;
    let b = person(
        &harness,
        LABORATORY_DOMAIN,
        "L-1",
        "Grevelink",
        "1944-11-12",
    )
    .await;
    merged(&harness, &a, &b).await;
    sqlx::query("UPDATE pix.identifier_domain SET retired_at = now() WHERE system = $1")
        .bind(LABORATORY_DOMAIN)
        .execute(harness.store.pool())
        .await
        .expect("the domain is retired");
    let shown = page(&harness, &a).await;
    let retired: Vec<(&str, bool)> = shown
        .records
        .iter()
        .map(|record| (record.domain.system.as_str(), record.retired))
        .collect();
    assert_eq!(2, retired.len(), "both records: {retired:?}");
    assert!(retired.contains(&(LABORATORY_DOMAIN, true)));
    assert!(retired.contains(&(HOSPITAL_DOMAIN, false)));
    assert_eq!(2, shown.identifiers.len(), "and both identifiers");
    let listed: Persons = document(&get(&harness, "/operator/persons").await, "the persons");
    let row = listed
        .rows
        .iter()
        .find(|row| row.id == a)
        .expect("the person is listed");
    assert_eq!(2, row.records, "the list counts what the page shows");
}
