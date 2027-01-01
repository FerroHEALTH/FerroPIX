// SPDX-FileCopyrightText: Cadasto B.V.
// SPDX-License-Identifier: BUSL-1.1

//! A Source that corrects the number of another it sent for its patient takes that record
//! away from the first patient, and makes the two no one patient (#1384), behind
//! `FERROPIX_E2E`. Every name, date and identifier is synthetic.
#![expect(
    clippy::disallowed_types,
    reason = "the test seam: the bodies and answers are JSON values"
)]

use ferropix_testkit::containers::e2e_enabled;
use ferropix_testkit::synthetic::{HOSPITAL_DOMAIN, LABORATORY_DOMAIN, PRACTICE_DOMAIN};
use http::StatusCode;
use serde_json::{Value, json};

use super::assert_blocks_mirror;
use super::decisions::{body, candidate, decide, queue};
use super::pixm::{Harness, synthetic_seeds};
use super::silent::{ago, carrying, of};
use super::undone::owner;
use super::unread::{fed, joined};
use super::{BSN_SYSTEM, bsn};

/// The three patients of the hospital's H-1 and H-2 and of the laboratory's L-1.
async fn owners(harness: &Harness) -> [Vec<String>; 3] {
    [
        owner(harness, HOSPITAL_DOMAIN, "H-1").await,
        owner(harness, HOSPITAL_DOMAIN, "H-2").await,
        owner(harness, LABORATORY_DOMAIN, "L-1").await,
    ]
}

/// Asserts that the two children are two, and that the laboratory's record is of the second.
async fn is_of_the_second(harness: &Harness, when: &str) {
    let [first, second, laboratory] = owners(harness).await;
    assert_ne!(first, second, "{when}: two children");
    assert_eq!(
        second, laboratory,
        "{when}: the laboratory says whose it is"
    );
}

/// The laboratory's record of the child `given`, born `days` days ago, with the hospital's
/// number `value`.
fn of_child(days: i64, given: &str, value: &str) -> Value {
    of(&ago(days), &[given], carrying(value))
}

#[tokio::test]
async fn a_corrected_number_takes_the_record_to_the_other_child_and_joins_no_two() {
    if !e2e_enabled() {
        return;
    }
    // Two newborns without a name, two of one year with a name, and two of six years.
    for (days, names) in [
        (1, ["Baby", "Baby"]),
        (400, ["Ada", "Eva"]),
        (2300, ["Ada", "Eva"]),
    ] {
        let harness = Harness::start(synthetic_seeds()).await;
        let hospital = names.map(|given| of(&ago(days), &[given], json!({})));
        fed(&harness, HOSPITAL_DOMAIN, "H-1", &hospital[0]).await;
        fed(&harness, HOSPITAL_DOMAIN, "H-2", &hospital[1]).await;
        fed(
            &harness,
            LABORATORY_DOMAIN,
            "L-1",
            &of_child(days, names[0], "H-1"),
        )
        .await;
        let [first, second, laboratory] = owners(&harness).await;
        assert_ne!(first, second);
        assert_eq!(first, laboratory, "the first number names the first child");

        let corrected = of_child(days, names[1], "H-2");
        fed(&harness, LABORATORY_DOMAIN, "L-1", &corrected).await;
        is_of_the_second(&harness, "corrected").await;
        assert_blocks_mirror(harness.store.pool(), "a corrected number").await;
        for round in 0..2 {
            fed(&harness, HOSPITAL_DOMAIN, "H-1", &hospital[0]).await;
            fed(&harness, LABORATORY_DOMAIN, "L-1", &corrected).await;
            fed(&harness, HOSPITAL_DOMAIN, "H-2", &hospital[1]).await;
            is_of_the_second(&harness, &format!("sent again, round {round}")).await;
        }
    }
}

#[tokio::test]
async fn a_number_corrected_before_the_hospital_sent_the_second_child_joins_no_two() {
    if !e2e_enabled() {
        return;
    }
    let harness = Harness::start(synthetic_seeds()).await;
    let baby = json!({});
    // The laboratory comes first, so the first child joins the patient it began.
    fed(&harness, LABORATORY_DOMAIN, "L-1", &carrying("H-1")).await;
    fed(&harness, HOSPITAL_DOMAIN, "H-1", &baby).await;
    fed(&harness, LABORATORY_DOMAIN, "L-1", &carrying("H-2")).await;
    assert_ne!(
        owner(&harness, HOSPITAL_DOMAIN, "H-1").await,
        owner(&harness, LABORATORY_DOMAIN, "L-1").await,
        "the laboratory took its word back"
    );
    fed(&harness, HOSPITAL_DOMAIN, "H-2", &baby).await;
    is_of_the_second(&harness, "the second child came last").await;
}

#[tokio::test]
async fn a_number_corrected_twice_brings_the_record_back_to_the_first_child() {
    if !e2e_enabled() {
        return;
    }
    let harness = Harness::start(synthetic_seeds()).await;
    for value in ["H-1", "H-2"] {
        fed(&harness, HOSPITAL_DOMAIN, value, &json!({})).await;
    }
    for value in ["H-1", "H-2", "H-1"] {
        fed(&harness, LABORATORY_DOMAIN, "L-1", &carrying(value)).await;
        assert_eq!(
            owner(&harness, HOSPITAL_DOMAIN, value).await,
            owner(&harness, LABORATORY_DOMAIN, "L-1").await,
            "{value}"
        );
    }
    let [first, second, _] = owners(&harness).await;
    assert_ne!(first, second);
}

#[tokio::test]
async fn what_a_steward_linked_stays_and_a_corrected_number_waits() {
    if !e2e_enabled() {
        return;
    }
    let harness = Harness::start(synthetic_seeds()).await;
    fed(&harness, HOSPITAL_DOMAIN, "H-1", &json!({})).await;
    fed(&harness, LABORATORY_DOMAIN, "L-1", &json!({})).await;
    let rows = queue(&harness, "").await.rows;
    assert_eq!(1, rows.len(), "the two newborns wait");
    let read = candidate(&harness, &rows[0].id).await;
    let answer = decide(&harness, &rows[0].id, &body("link", &read, "")).await;
    assert_eq!(StatusCode::OK, answer.status, "{}", answer.body);
    fed(&harness, LABORATORY_DOMAIN, "L-1", &carrying("H-1")).await;
    fed(&harness, HOSPITAL_DOMAIN, "H-2", &json!({})).await;

    fed(&harness, LABORATORY_DOMAIN, "L-1", &carrying("H-2")).await;
    let [first, second, laboratory] = owners(&harness).await;
    assert_ne!(first, second, "two children");
    assert_eq!(first, laboratory, "a steward said whose it is");
    assert!(
        queue(&harness, "").await.total > 0,
        "the pair waits for a steward"
    );
}

#[tokio::test]
async fn one_order_of_birth_joins_no_girl_and_boy_through_a_record_without_a_sex() {
    if !e2e_enabled() {
        return;
    }
    let of_sex = |said: Value| of(&ago(1), &["Baby"], said);
    let records = [
        (
            HOSPITAL_DOMAIN,
            "H-1",
            of_sex(json!({"gender": "female", "multipleBirthInteger": 1})),
        ),
        (
            LABORATORY_DOMAIN,
            "L-1",
            of_sex(json!({"gender": "male", "multipleBirthInteger": 1})),
        ),
        (
            PRACTICE_DOMAIN,
            "P-1",
            of_sex(json!({"multipleBirthInteger": 1})),
        ),
    ];
    for order in [
        [0, 1, 2],
        [0, 2, 1],
        [1, 0, 2],
        [1, 2, 0],
        [2, 0, 1],
        [2, 1, 0],
    ] {
        let harness = Harness::start(synthetic_seeds()).await;
        for round in 0..3 {
            for index in order {
                let (system, value, said) = &records[index];
                fed(&harness, system, value, said).await;
                if round > 0 || index == order[2] {
                    assert_ne!(
                        owner(&harness, HOSPITAL_DOMAIN, "H-1").await,
                        owner(&harness, LABORATORY_DOMAIN, "L-1").await,
                        "round {round} of the order {order:?}, after {value}"
                    );
                }
            }
        }
    }
}

#[tokio::test]
async fn a_wrong_number_of_one_child_waits_until_the_right_one_comes_back() {
    if !e2e_enabled() {
        return;
    }
    let harness = Harness::start(synthetic_seeds()).await;
    let one = || async {
        owner(&harness, HOSPITAL_DOMAIN, "H-1").await
            == owner(&harness, LABORATORY_DOMAIN, "L-1").await
    };
    let hospital = of(&ago(400), &["Ada"], json!({}));
    fed(&harness, HOSPITAL_DOMAIN, "H-1", &hospital).await;
    let said = |value| of_child(400, "Ada", value);
    fed(&harness, LABORATORY_DOMAIN, "L-1", &said("H-1")).await;
    assert!(one().await, "the right number");
    // Nobody has H-7, so the hospital's number of the laboratory's record is of no child.
    for round in 0..2 {
        fed(&harness, LABORATORY_DOMAIN, "L-1", &said("H-7")).await;
        fed(&harness, HOSPITAL_DOMAIN, "H-1", &hospital).await;
        assert!(!one().await, "the wrong number, round {round}");
        assert_eq!(1, queue(&harness, "").await.total, "the pair waits");
    }
    fed(&harness, LABORATORY_DOMAIN, "L-1", &said("H-1")).await;
    assert!(one().await, "the right number again");
    assert_eq!(0, queue(&harness, "").await.total, "nothing waits");
}

#[tokio::test]
async fn a_changed_practice_number_takes_the_hospitals_record_out_unless_its_own_is_named() {
    if !e2e_enabled() {
        return;
    }
    let hospital = |practice: &str| {
        let numbers = json!({"identifier": [
            {"system": HOSPITAL_DOMAIN, "value": "H-1"},
            {"system": BSN_SYSTEM, "value": bsn(0).expose()},
            {"system": PRACTICE_DOMAIN, "value": practice}
        ]});
        of(&ago(400), &["Ada"], numbers)
    };
    let practice = of(&ago(400), &["Ada"], json!({}));
    for named in [false, true] {
        let harness = Harness::start(synthetic_seeds()).await;
        let one = || async {
            owner(&harness, HOSPITAL_DOMAIN, "H-1").await
                == owner(&harness, PRACTICE_DOMAIN, "P-1").await
        };
        fed(&harness, PRACTICE_DOMAIN, "P-1", &practice).await;
        fed(&harness, HOSPITAL_DOMAIN, "H-1", &hospital("P-1")).await;
        if named {
            let laboratory = of_child(400, "Ada", "H-1");
            fed(&harness, LABORATORY_DOMAIN, "L-1", &laboratory).await;
        }
        assert!(one().await, "one child");
        fed(&harness, HOSPITAL_DOMAIN, "H-1", &hospital("P-7")).await;
        assert_eq!(
            named,
            one().await,
            "a record that names H-1 keeps it: {named}"
        );
        fed(&harness, HOSPITAL_DOMAIN, "H-1", &hospital("P-1")).await;
        assert!(one().await, "the practice's number again");
    }
}

#[tokio::test]
async fn a_record_whose_every_number_is_corrected_to_nobodys_leaves_the_first_patient() {
    if !e2e_enabled() {
        return;
    }
    let adult = String::from("1973-09-08");
    let numbers = |hospital: &str, person: usize| {
        json!({"identifier": [
            {"system": LABORATORY_DOMAIN, "value": "L-1"},
            {"system": BSN_SYSTEM, "value": bsn(person).expose()},
            {"system": HOSPITAL_DOMAIN, "value": hospital}
        ]})
    };
    for born in [adult, ago(400)] {
        let harness = Harness::start(synthetic_seeds()).await;
        let hospital = of(&born, &["Ada"], json!({}));
        fed(&harness, HOSPITAL_DOMAIN, "H-1", &hospital).await;
        let wrong = of(&born, &["Ada"], numbers("H-1", 0));
        fed(&harness, LABORATORY_DOMAIN, "L-1", &wrong).await;
        assert_eq!(
            owner(&harness, HOSPITAL_DOMAIN, "H-1").await,
            owner(&harness, LABORATORY_DOMAIN, "L-1").await,
            "{born}: the wrong numbers name the hospital's patient"
        );
        // Nobody has H-7 or the second person's number.
        let corrected = of(&born, &["Ada"], numbers("H-7", 1));
        fed(&harness, LABORATORY_DOMAIN, "L-1", &corrected).await;
        assert_ne!(
            owner(&harness, HOSPITAL_DOMAIN, "H-1").await,
            owner(&harness, LABORATORY_DOMAIN, "L-1").await,
            "{born}: no number is left that names the hospital's patient"
        );
    }
}

#[tokio::test]
async fn an_adult_who_still_shares_a_number_stays_when_the_hospitals_is_nobodys() {
    if !e2e_enabled() {
        return;
    }
    let harness = Harness::start(synthetic_seeds()).await;
    let said = |value| of("1973-09-08", &["Ada"], carrying(value));
    let hospital = of("1973-09-08", &["Ada"], json!({}));
    fed(&harness, HOSPITAL_DOMAIN, "H-1", &hospital).await;
    for value in ["H-1", "H-7"] {
        fed(&harness, LABORATORY_DOMAIN, "L-1", &said(value)).await;
        assert_eq!(
            owner(&harness, HOSPITAL_DOMAIN, "H-1").await,
            owner(&harness, LABORATORY_DOMAIN, "L-1").await,
            "{value}: the national number names one patient"
        );
    }
}

#[tokio::test]
async fn a_correction_in_two_messages_takes_the_record_out_when_the_hospitals_number_is_last() {
    if !e2e_enabled() {
        return;
    }
    let said = |person: Option<usize>, hospital: Option<&str>| {
        let own = json!({"system": LABORATORY_DOMAIN, "value": "L-1"});
        let person = person.map(|one| json!({"system": BSN_SYSTEM, "value": bsn(one).expose()}));
        let hospital = hospital.map(|one| json!({"system": HOSPITAL_DOMAIN, "value": one}));
        let all: Vec<Value> = [Some(own), person, hospital]
            .into_iter()
            .flatten()
            .collect();
        of("1973-09-08", &["Ada"], json!({"identifier": all}))
    };
    let corrected = said(Some(1), Some("H-7"));
    for (between, stays, when) in [
        (said(Some(0), Some("H-7")), true, "the hospital's first"),
        (said(Some(1), Some("H-1")), false, "the national one first"),
        (said(None, None), true, "both left out first"),
    ] {
        let harness = Harness::start(synthetic_seeds()).await;
        let hospital = of("1973-09-08", &["Ada"], json!({}));
        fed(&harness, HOSPITAL_DOMAIN, "H-1", &hospital).await;
        let wrong = said(Some(0), Some("H-1"));
        for message in [&wrong, &between] {
            fed(&harness, LABORATORY_DOMAIN, "L-1", message).await;
            assert!(joined(&harness).await, "{when}: the record is still there");
        }
        fed(&harness, LABORATORY_DOMAIN, "L-1", &corrected).await;
        assert_eq!(stays, joined(&harness).await, "{when}");
    }
}
