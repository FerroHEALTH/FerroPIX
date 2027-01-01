// SPDX-FileCopyrightText: Cadasto B.V.
// SPDX-License-Identifier: BUSL-1.1

//! A late record under a name that two children of one birth had, one of whom is called
//! otherwise since and whose Source does not keep the old name (#1509), behind `FERROPIX_E2E`.
//! No specification governs this: our own design. Every name, date and identifier is synthetic.
#![expect(
    clippy::disallowed_types,
    reason = "the test seam: the bodies and answers are JSON values"
)]

use ferropix_testkit::containers::e2e_enabled;
use ferropix_testkit::synthetic::{HOSPITAL_DOMAIN, LABORATORY_DOMAIN, PRACTICE_DOMAIN};
use http::StatusCode;
use serde_json::{Value, json};

use super::birthday::{AGES, grown};
use super::decisions::{body, candidate, decide, queue};
use super::pixm::{Harness, synthetic_seeds};
use super::silent::{aged, ago, of};
use super::undone::owner;
use super::unread::fed;

/// What a Source states of a child of `days` days called `given`.
pub(super) fn called(given: &str, days: i64) -> Value {
    of(&ago(days), &[given], json!({}))
}

/// The conflicts of each pair that waits.
async fn conflicts(harness: &Harness) -> Vec<Vec<String>> {
    let mut found = Vec::new();
    for row in queue(harness, "").await.rows {
        found.push(candidate(harness, &row.id).await.evidence.conflicts);
    }
    found
}

/// How many pairs wait since no name tells the two children apart.
pub(super) async fn unnamed(harness: &Harness) -> usize {
    let all = conflicts(harness).await;
    all.iter().filter(|one| *one == &["unnamed"]).count()
}

/// The hospital's H-1 and H-2, two children of `days` days under one number who were "Baby girl",
/// of whom H-1 is called Emma since and H-2 states `second` too. With `from_birth` their
/// records began at the birth.
pub(super) async fn twins(days: i64, second: &Value, from_birth: bool) -> Harness {
    let harness = Harness::start(synthetic_seeds()).await;
    if from_birth {
        for value in ["H-1", "H-2"] {
            fed(&harness, HOSPITAL_DOMAIN, value, &json!({})).await;
        }
        aged(&harness, i32::try_from(days - 1).expect("an age")).await;
    }
    let mut other = called("Baby girl", days);
    for (name, value) in second.as_object().expect("members") {
        other[name] = value.clone();
    }
    fed(&harness, HOSPITAL_DOMAIN, "H-1", &called("Baby girl", days)).await;
    // A death beside the first name of a child who had none waits for a steward, so it follows.
    fed(&harness, HOSPITAL_DOMAIN, "H-2", &called("Baby girl", days)).await;
    fed(&harness, HOSPITAL_DOMAIN, "H-2", &other).await;
    fed(&harness, HOSPITAL_DOMAIN, "H-1", &called("Emma", days)).await;
    harness
}

/// Asserts that the hospital's two children and the laboratory's L-1 are three patients.
pub(super) async fn are_three(harness: &Harness, when: &str) {
    let late = owner(harness, LABORATORY_DOMAIN, "L-1").await;
    let emma = owner(harness, HOSPITAL_DOMAIN, "H-1").await;
    let other = owner(harness, HOSPITAL_DOMAIN, "H-2").await;
    assert_ne!(late, other, "{when}: it may be Emma's");
    assert_ne!(late, emma, "{when}: it may be the other child's");
    assert_ne!(emma, other, "{when}: nobody said that the two are one");
}

#[tokio::test]
async fn a_late_record_joins_neither_a_renamed_twin_nor_the_one_who_died() {
    if !e2e_enabled() {
        return;
    }
    let died = json!({"deceasedBoolean": true});
    for (second, from_birth) in [
        (&died, true),
        (&died, false),
        (&json!({}), true),
        (&json!({}), false),
    ] {
        let harness = twins(400, second, from_birth).await;
        let before = unnamed(&harness).await;
        let late = called("Baby girl", 400);
        for when in ["first", "again"] {
            fed(&harness, LABORATORY_DOMAIN, "L-1", &late).await;
            are_three(&harness, when).await;
            assert_eq!(before + 1, unnamed(&harness).await, "a steward is asked");
        }
        let mut other = called("Baby girl", 400);
        for (name, value) in second.as_object().expect("members") {
            other[name] = value.clone();
        }
        fed(&harness, HOSPITAL_DOMAIN, "H-2", &other).await;
        are_three(&harness, "the other child again").await;
    }
}

#[tokio::test]
async fn what_a_steward_linked_to_a_renamed_twin_brings_the_other_one_not_in() {
    if !e2e_enabled() {
        return;
    }
    let harness = twins(400, &json!({"deceasedBoolean": true}), false).await;
    let late = called("Baby girl", 400);
    fed(&harness, LABORATORY_DOMAIN, "L-1", &late).await;
    are_three(&harness, "before the steward").await;
    let mut linked = false;
    for row in queue(&harness, "").await.rows {
        // The pair of the two children waits by their number alone too.
        if [&row.a, &row.b]
            .iter()
            .all(|side| side.domain.system != LABORATORY_DOMAIN)
        {
            continue;
        }
        let read = candidate(&harness, &row.id).await;
        if read.evidence.conflicts == ["number_alone"] {
            let answer = decide(&harness, &row.id, &body("link", &read, "")).await;
            assert_eq!(StatusCode::OK, answer.status, "{}", answer.body);
            linked = true;
        }
    }
    assert!(linked, "the pair with Emma waits");
    for when in ["linked", "sent again"] {
        let emma = owner(&harness, HOSPITAL_DOMAIN, "H-1").await;
        assert_eq!(
            emma,
            owner(&harness, LABORATORY_DOMAIN, "L-1").await,
            "{when}"
        );
        assert_ne!(
            emma,
            owner(&harness, HOSPITAL_DOMAIN, "H-2").await,
            "{when}"
        );
        fed(&harness, LABORATORY_DOMAIN, "L-1", &late).await;
    }
}

#[tokio::test]
async fn a_late_record_beside_a_renamed_twin_waits_after_the_fifth_birthday_too() {
    if !e2e_enabled() {
        return;
    }
    let harness = twins(AGES[0], &json!({}), false).await;
    fed(
        &harness,
        LABORATORY_DOMAIN,
        "L-1",
        &called("Baby girl", AGES[0]),
    )
    .await;
    are_three(&harness, "under five").await;
    grown(&harness).await;
    for _ in 0..2 {
        fed(
            &harness,
            LABORATORY_DOMAIN,
            "L-1",
            &called("Baby girl", AGES[1]),
        )
        .await;
        are_three(&harness, "after the birthday").await;
    }
}

#[tokio::test]
async fn a_late_record_of_a_child_without_such_a_twin_joins_that_child() {
    if !e2e_enabled() {
        return;
    }
    let harness = Harness::start(synthetic_seeds()).await;
    let baby = called("Baby girl", 400);
    fed(&harness, HOSPITAL_DOMAIN, "H-1", &baby).await;
    fed(&harness, LABORATORY_DOMAIN, "L-1", &baby).await;
    let child = owner(&harness, HOSPITAL_DOMAIN, "H-1").await;
    assert_eq!(child, owner(&harness, LABORATORY_DOMAIN, "L-1").await);
    // The hospital names the one child, whom the laboratory still calls "Baby girl".
    fed(&harness, HOSPITAL_DOMAIN, "H-1", &called("Emma", 400)).await;
    fed(&harness, PRACTICE_DOMAIN, "P-1", &baby).await;
    assert_eq!(child, owner(&harness, PRACTICE_DOMAIN, "P-1").await);
    assert_eq!(0, queue(&harness, "").await.total, "nobody is asked");
}

#[tokio::test]
async fn a_late_record_beside_another_child_who_never_had_its_name_joins_by_name() {
    if !e2e_enabled() {
        return;
    }
    let harness = Harness::start(synthetic_seeds()).await;
    fed(&harness, HOSPITAL_DOMAIN, "H-1", &called("Anna", 400)).await;
    fed(&harness, HOSPITAL_DOMAIN, "H-2", &called("Baby girl", 400)).await;
    fed(&harness, HOSPITAL_DOMAIN, "H-1", &called("Emma", 400)).await;
    fed(
        &harness,
        LABORATORY_DOMAIN,
        "L-1",
        &called("Baby girl", 400),
    )
    .await;
    assert_eq!(
        owner(&harness, HOSPITAL_DOMAIN, "H-2").await,
        owner(&harness, LABORATORY_DOMAIN, "L-1").await
    );
}
