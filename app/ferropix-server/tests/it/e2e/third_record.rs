// SPDX-FileCopyrightText: Cadasto B.V.
// SPDX-License-Identifier: BUSL-1.1

//! Two children of one birth stay two whatever a third record under their number says, in
//! which order and how often each is sent (#1384), behind `FERROPIX_E2E`. Every name, date
//! and identifier is synthetic.
#![expect(
    clippy::disallowed_types,
    reason = "the test seam: the bodies and answers are JSON values"
)]

use std::collections::BTreeSet;

use ferropix_testkit::containers::e2e_enabled;
use ferropix_testkit::synthetic::{HOSPITAL_DOMAIN, LABORATORY_DOMAIN, PRACTICE_DOMAIN};
use http::StatusCode;
use serde_json::{Value, json};

use super::decisions::{body, candidate, decide, queue};
use super::pixm::{Harness, synthetic_seeds};
use super::silent::{ago, carrying, from_birth, of};
use super::undone::{merge_of, owner, undo};
use super::unread::fed;

/// The records of the hospital, the laboratory and the practice.
const RECORDS: [(&str, &str); 3] = [
    (HOSPITAL_DOMAIN, "H-1"),
    (LABORATORY_DOMAIN, "L-1"),
    (PRACTICE_DOMAIN, "P-1"),
];

/// Every order in which the three are sent.
const ORDERS: [[usize; 3]; 6] = [
    [0, 1, 2],
    [0, 2, 1],
    [1, 0, 2],
    [1, 2, 0],
    [2, 0, 1],
    [2, 1, 0],
];

/// The patient each of [`RECORDS`] is of.
async fn owners(harness: &Harness) -> [Vec<String>; 3] {
    let mut found = [const { Vec::new() }; 3];
    for ((system, value), found) in RECORDS.into_iter().zip(&mut found) {
        *found = owner(harness, system, value).await;
    }
    found
}

/// Sends each of [`RECORDS`] again as `said` has it, in every order, and asserts after each
/// message that the three are of the patients they were of.
async fn stay_through_repeats(harness: &Harness, said: [&Value; 3]) {
    let before = owners(harness).await;
    for order in ORDERS {
        for index in order {
            let (system, value) = RECORDS[index];
            fed(harness, system, value, said[index]).await;
            let now = owners(harness).await;
            assert_eq!(before, now, "{value} was sent again in the order {order:?}");
        }
    }
}

/// How many patients the three records are of.
async fn patients(harness: &Harness) -> usize {
    owners(harness)
        .await
        .into_iter()
        .collect::<BTreeSet<_>>()
        .len()
}

/// Decides `decision` for the pair that waits of the record of the domain `a` and that of `b`.
async fn decided(harness: &Harness, decision: &str, a: &str, b: &str) {
    for row in queue(harness, "").await.rows {
        let read = candidate(harness, &row.id).await;
        let systems = [read.a.domain.system.as_str(), read.b.domain.system.as_str()];
        if systems == [a, b] || systems == [b, a] {
            let answer = decide(harness, &row.id, &body(decision, &read, "")).await;
            assert_eq!(StatusCode::OK, answer.status, "{}", answer.body);
            return;
        }
    }
    panic!("{a} and {b} wait");
}

/// A child of 200 days under the stand-in.
fn baby() -> Value {
    of(&ago(200), &["Baby"], json!({}))
}

/// The practice's record of the child under the stand-in, with the number H-1 beside its own.
fn of_the_hospitals() -> Value {
    let mut said = carrying("H-1");
    said["identifier"][0] = json!({"system": PRACTICE_DOMAIN, "value": "P-1"});
    of(&ago(200), &["Baby"], said)
}

/// A child of 400 days called Maria, with the second names `second`.
fn maria(second: &[&str]) -> Value {
    let given: Vec<&str> = std::iter::once("Maria")
        .chain(second.iter().copied())
        .collect();
    of(&ago(400), &given, json!({}))
}

#[tokio::test]
async fn two_children_and_a_late_record_stay_three_when_each_is_sent_again() {
    if !e2e_enabled() {
        return;
    }
    let harness = Harness::start(synthetic_seeds()).await;
    from_birth(&harness).await;
    fed(&harness, PRACTICE_DOMAIN, "P-1", &baby()).await;
    assert_eq!(3, patients(&harness).await);
    stay_through_repeats(&harness, [&baby(), &baby(), &baby()]).await;
}

#[tokio::test]
async fn a_record_joined_by_the_number_of_one_child_brings_the_other_not_in() {
    if !e2e_enabled() {
        return;
    }
    let harness = Harness::start(synthetic_seeds()).await;
    from_birth(&harness).await;
    let late = of_the_hospitals();
    fed(&harness, PRACTICE_DOMAIN, "P-1", &late).await;
    assert_eq!(2, patients(&harness).await, "the number names the first");
    stay_through_repeats(&harness, [&baby(), &baby(), &late]).await;
    // The hospital leaves the shared number out, so only the late record still shows it.
    let bare = of(
        &ago(200),
        &["Baby"],
        json!({"identifier": [{"system": HOSPITAL_DOMAIN, "value": "H-1"}]}),
    );
    stay_through_repeats(&harness, [&bare, &baby(), &late]).await;
}

#[tokio::test]
async fn after_a_steward_says_two_patients_a_late_record_joins_neither_alone() {
    if !e2e_enabled() {
        return;
    }
    let harness = Harness::start(synthetic_seeds()).await;
    from_birth(&harness).await;
    fed(&harness, PRACTICE_DOMAIN, "P-1", &baby()).await;
    decided(&harness, "not-a-match", HOSPITAL_DOMAIN, LABORATORY_DOMAIN).await;
    stay_through_repeats(&harness, [&baby(), &baby(), &baby()]).await;
    decided(&harness, "link", LABORATORY_DOMAIN, PRACTICE_DOMAIN).await;
    let [_, laboratory, practice] = owners(&harness).await;
    assert_eq!(laboratory, practice, "the steward says whose it is");
    assert_eq!(2, patients(&harness).await);
    stay_through_repeats(&harness, [&baby(), &baby(), &baby()]).await;
}

#[tokio::test]
async fn a_link_of_two_children_that_is_undone_leaves_them_two() {
    if !e2e_enabled() {
        return;
    }
    let harness = Harness::start(synthetic_seeds()).await;
    from_birth(&harness).await;
    let younger = owner(&harness, LABORATORY_DOMAIN, "L-1").await[0].clone();
    decided(&harness, "link", HOSPITAL_DOMAIN, LABORATORY_DOMAIN).await;
    fed(&harness, PRACTICE_DOMAIN, "P-1", &baby()).await;
    assert_eq!(
        1,
        patients(&harness).await,
        "a steward said that they are one"
    );
    let merge = merge_of(&harness, younger.trim_start_matches("Patient/")).await;
    undo(&harness, &merge).await;
    let [hospital, laboratory, _] = owners(&harness).await;
    assert_ne!(hospital, laboratory);
    stay_through_repeats(&harness, [&baby(), &baby(), &baby()]).await;
}

#[tokio::test]
async fn a_first_name_alone_does_not_join_two_children_whose_second_names_differ() {
    if !e2e_enabled() {
        return;
    }
    let said = [&maria(&["Ada"]), &maria(&["Eva"]), &maria(&[])];
    for order in ORDERS {
        let harness = Harness::start(synthetic_seeds()).await;
        for index in order {
            let (system, value) = RECORDS[index];
            fed(&harness, system, value, said[index]).await;
        }
        let [ada, eva, _] = owners(&harness).await;
        assert_ne!(ada, eva, "sent in the order {order:?}");
        stay_through_repeats(&harness, said).await;
    }
}

#[tokio::test]
async fn a_record_that_states_no_sex_joins_neither_a_girl_nor_a_boy() {
    if !e2e_enabled() {
        return;
    }
    let harness = Harness::start(synthetic_seeds()).await;
    let of_sex = |sex: &str| of(&ago(400), &["Robin"], json!({"gender": sex}));
    let (girl, boy) = (of_sex("female"), of_sex("male"));
    let unsaid = of(&ago(400), &["Robin"], json!({}));
    let said = [&girl, &boy, &unsaid];
    for ((system, value), said) in RECORDS.into_iter().zip(said) {
        fed(&harness, system, value, said).await;
    }
    assert_eq!(3, patients(&harness).await);
    stay_through_repeats(&harness, said).await;
}

#[tokio::test]
async fn a_girl_and_a_boy_stay_two_in_whatever_order_they_and_a_record_without_a_sex_come() {
    if !e2e_enabled() {
        return;
    }
    let of_sex = |sex: &str| of(&ago(400), &["Robin"], json!({"gender": sex}));
    let (girl, boy) = (of_sex("female"), of_sex("male"));
    let unsaid = of(&ago(400), &["Robin"], json!({}));
    let said = [&girl, &boy, &unsaid];
    for order in ORDERS {
        let harness = Harness::start(synthetic_seeds()).await;
        for index in order {
            let (system, value) = RECORDS[index];
            fed(&harness, system, value, said[index]).await;
        }
        let [hospital, laboratory, _] = owners(&harness).await;
        assert_ne!(hospital, laboratory, "sent in the order {order:?}");
        stay_through_repeats(&harness, said).await;
    }
}
