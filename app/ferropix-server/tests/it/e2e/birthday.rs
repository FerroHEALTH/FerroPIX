// SPDX-FileCopyrightText: Cadasto B.V.
// SPDX-License-Identifier: BUSL-1.1

//! Two children who wait for a steward still wait after their fifth birthday (#1421), behind
//! `FERROPIX_E2E`. Every name, date and identifier is synthetic.
#![expect(
    clippy::disallowed_types,
    reason = "the test seam: the bodies and answers are JSON values"
)]

use ferropix_testkit::containers::e2e_enabled;
use ferropix_testkit::synthetic::{HOSPITAL_DOMAIN, LABORATORY_DOMAIN, PRACTICE_DOMAIN};
use serde_json::{Value, json};
use sqlx::AssertSqlSafe;

use super::decisions::{candidate, queue};
use super::numbers_at_upgrade::queries;
use super::pixm::{Harness, synthetic_seeds};
use super::silent::{ago, carrying, of};
use super::undone::owner;
use super::unread::{fed, joined};

/// The age in days of a child under five, and the one the same child has later.
pub(super) const AGES: [i64; 2] = [1700, 2200];

/// A record: the domain and the number it is fed under, and what it states at an age in days.
type Record<'r> = ((&'r str, &'r str), &'r dyn Fn(i64) -> Value);

/// The birth date `days` ago as the stored features hold it, after the tag of a full date.
fn packed(days: i64) -> Vec<u8> {
    let date: jiff::civil::Date = ago(days).parse().expect("a date");
    let year = u16::try_from(date.year()).expect("a year");
    let part = |part: i8| u8::try_from(part).expect("a part of a date");
    let mut bytes = vec![2];
    bytes.extend(year.to_le_bytes());
    bytes.extend([part(date.month()), part(date.day())]);
    bytes
}

/// Lets the time pass in which each child of the first of [`AGES`] comes to the second: the
/// stored birth dates move back.
pub(super) async fn grown(harness: &Harness) {
    let moved = sqlx::query(
        "UPDATE pix.record_block
         SET features = decode(replace(encode(features, 'hex'), encode($1, 'hex'),
                                       encode($2, 'hex')), 'hex')
         WHERE position($1 IN features) > 0",
    )
    .bind(packed(AGES[0]))
    .bind(packed(AGES[1]))
    .execute(harness.store.pool())
    .await
    .expect("the birth dates");
    assert!(moved.rows_affected() > 1, "the children are older");
}

/// The patient of each of `records`.
async fn patients(harness: &Harness, records: &[Record<'_>]) -> Vec<Vec<String>> {
    let mut found = Vec::new();
    for ((system, value), _) in records {
        found.push(owner(harness, system, value).await);
    }
    found
}

/// Asserts that the two `records` are two patients and that their pair waits with `conflict`.
async fn waits(harness: &Harness, records: &[Record<'_>; 2], conflict: &str, when: &str) {
    let found = patients(harness, records).await;
    assert_ne!(found[0], found[1], "{conflict}, {when}: nobody was asked");
    let rows = queue(harness, "").await.rows;
    assert_eq!(1, rows.len(), "{conflict}, {when}: the pair waits");
    let read = candidate(harness, &rows[0].id).await;
    assert_eq!(vec![conflict], read.evidence.conflicts, "{when}");
}

/// Feeds `records` at the age under five, and again in both orders at the later one, and asserts
/// that their pair waits with `conflict` all the time.
async fn waiting_through(records: &[Record<'_>; 2], conflict: &str) -> Harness {
    let harness = Harness::start(synthetic_seeds()).await;
    for ((system, value), said) in records {
        fed(&harness, system, value, &said(AGES[0])).await;
    }
    waits(&harness, records, conflict, "under five").await;
    grown(&harness).await;
    for index in [0, 1, 0] {
        let ((system, value), said) = records[index];
        fed(&harness, system, value, &said(AGES[1])).await;
        waits(&harness, records, conflict, "after the birthday").await;
    }
    harness
}

#[tokio::test]
async fn two_children_whose_second_names_differ_wait_until_a_source_says_that_they_are_one() {
    if !e2e_enabled() {
        return;
    }
    let maria = |second: &str, days: i64| of(&ago(days), &["Maria", second], json!({}));
    let hospital = |days: i64| maria("Ada", days);
    let laboratory = |days: i64| maria("Eva", days);
    let records: [Record<'_>; 2] = [
        ((HOSPITAL_DOMAIN, "H-1"), &hospital),
        ((LABORATORY_DOMAIN, "L-1"), &laboratory),
    ];
    let harness = waiting_through(&records, "unnamed").await;
    let named = of(&ago(AGES[1]), &["Maria", "Eva"], carrying("H-1"));
    fed(&harness, LABORATORY_DOMAIN, "L-1", &named).await;
    let found = patients(&harness, &records).await;
    assert_eq!(found[0], found[1], "the laboratory names H-1");
    assert_eq!(0, queue(&harness, "").await.total, "nothing waits");
}

#[tokio::test]
async fn two_numbers_of_one_hospital_wait_after_the_fifth_birthday() {
    if !e2e_enabled() {
        return;
    }
    let ada = |days: i64| of(&ago(days), &["Ada"], json!({}));
    let records: [Record<'_>; 2] = [
        ((HOSPITAL_DOMAIN, "H-1"), &ada),
        ((HOSPITAL_DOMAIN, "H-2"), &ada),
    ];
    waiting_through(&records, "two_numbers").await;
}

#[tokio::test]
async fn a_record_that_joined_by_name_brings_no_two_children_together_from_the_fifth_birthday() {
    if !e2e_enabled() {
        return;
    }
    let harness = Harness::start(synthetic_seeds()).await;
    let called = |given: &str, more: Value| of(&ago(AGES[1]), &[given], more);
    let eva = called("Eva", json!({}));
    fed(&harness, HOSPITAL_DOMAIN, "H-1", &called("Ada", json!({}))).await;
    fed(&harness, HOSPITAL_DOMAIN, "H-2", &eva).await;
    let laboratory = |number: &str| called("Eva", carrying(number));
    fed(&harness, LABORATORY_DOMAIN, "L-1", &laboratory("H-1")).await;
    fed(&harness, PRACTICE_DOMAIN, "P-1", &eva).await;
    fed(&harness, LABORATORY_DOMAIN, "L-1", &laboratory("H-2")).await;
    for when in ["corrected", "sent again"] {
        let first = owner(&harness, HOSPITAL_DOMAIN, "H-1").await;
        let second = owner(&harness, HOSPITAL_DOMAIN, "H-2").await;
        assert_ne!(first, second, "{when}: two children");
        fed(&harness, PRACTICE_DOMAIN, "P-1", &eva).await;
    }
}

/// A child born `days` days ago who has no name of their own yet, with `more`.
fn baby(days: i64, more: Value) -> Value {
    let mut said = of(&ago(days), &["Baby"], more);
    said["name"][0]["use"] = json!("temp");
    said
}

#[tokio::test]
async fn the_query_of_the_upgrade_page_finds_who_was_joined_after_the_fifth_birthday() {
    if !e2e_enabled() {
        return;
    }
    let query = queries()
        .into_iter()
        .find(|query| query.contains("interval '5 years'"))
        .expect("the query of the page");
    let records = [(HOSPITAL_DOMAIN, "H-1"), (LABORATORY_DOMAIN, "L-1")];
    for (days, listed) in AGES.into_iter().zip([0, 1]) {
        let harness = Harness::start(synthetic_seeds()).await;
        // Two without a name of their own wait, until a Source says that they are one.
        for (system, value) in records {
            fed(&harness, system, value, &baby(days, json!({}))).await;
        }
        assert!(!joined(&harness).await, "{days}: the two wait");
        let said = baby(days, carrying("H-1"));
        fed(&harness, LABORATORY_DOMAIN, "L-1", &said).await;
        assert!(joined(&harness).await, "{days}: the laboratory says so");
        let rows = sqlx::query(AssertSqlSafe(query.clone()))
            .fetch_all(harness.store.pool())
            .await
            .expect("the query runs");
        assert_eq!(listed, rows.len(), "joined at {days} days");
    }
}
