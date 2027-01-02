// SPDX-FileCopyrightText: Cadasto B.V.
// SPDX-License-Identifier: BUSL-1.1

//! A late record that says "Baby girl" when one of two children left the number of their mother
//! under that name, or the birth date of one was corrected (#1531), behind `FERROPIX_E2E`. No
//! specification governs this: our own design. Every name, date and identifier is synthetic.
#![expect(
    clippy::disallowed_types,
    reason = "the test seam: the bodies and answers are JSON values"
)]

use ferropix_server::hl7v2::cursor::Cursors;
use ferropix_testkit::containers::e2e_enabled;
use ferropix_testkit::synthetic::{HOSPITAL_DOMAIN, LABORATORY_DOMAIN, PRACTICE_DOMAIN};
use http::StatusCode;
use serde_json::{Value, json};

use super::decisions::{body, candidate, decide, queue};
use super::hl7v2::{V2, adt, bsn_cx, code};
use super::pixm::{Harness, synthetic_seeds};
use super::renamed_twin::{called, unnamed};
use super::renamed_twin_asked::{DAYS, late, numbered, since};
use super::renamed_twin_gone::removed;
use super::renamed_twin_shown::waits;
use super::silent::{aged, ago};
use super::undone::owner;
use super::unread::fed;

/// The hospital's H-1 and H-2, both "Baby girl" under one number.
async fn two() -> Harness {
    since(&called("Baby girl", DAYS)).await
}

/// Asserts that the late record joins the child `value` of the hospital neither at first nor
/// when it is sent again, and that a steward is asked.
async fn is_asked(harness: &Harness, value: &str, why: &str) {
    for _ in 0..2 {
        late(harness).await;
        assert_ne!(
            owner(harness, HOSPITAL_DOMAIN, value).await,
            owner(harness, LABORATORY_DOMAIN, "L-1").await,
            "{why}: it may be the other child's"
        );
    }
    assert!(unnamed(harness).await > 0, "{why}: a steward is asked");
}

/// Asserts that the late record joins the record `value` of `system`, and that no pair waits
/// for want of a name.
async fn joins(harness: &Harness, system: &str, value: &str, why: &str) {
    let open = unnamed(harness).await;
    late(harness).await;
    assert_eq!(
        owner(harness, system, value).await,
        owner(harness, LABORATORY_DOMAIN, "L-1").await,
        "{why}"
    );
    assert_eq!(open, unnamed(harness).await, "{why}: nobody is asked");
}

#[tokio::test]
async fn a_late_record_does_not_join_the_twin_of_a_child_who_was_removed_without_a_name() {
    if !e2e_enabled() {
        return;
    }
    let harness = two().await;
    removed(&harness, HOSPITAL_DOMAIN, "H-1").await;
    is_asked(&harness, "H-2", "removed").await;
    let pair = waits(&harness, "unnamed").await;
    assert!(pair.another_child.is_some(), "the page tells of her");
}

#[tokio::test]
async fn a_late_record_does_not_join_the_twin_of_a_child_who_was_renumbered_without_a_name() {
    if !e2e_enabled() {
        return;
    }
    let harness = two().await;
    let own = numbered("Baby girl", "H-1", 3);
    fed(&harness, HOSPITAL_DOMAIN, "H-1", &own).await;
    is_asked(&harness, "H-2", "renumbered").await;
}

#[tokio::test]
async fn a_late_record_does_not_join_the_twin_of_a_child_whose_birth_date_was_corrected() {
    if !e2e_enabled() {
        return;
    }
    for given in ["Emma", "Baby girl"] {
        let harness = since(&called(given, DAYS)).await;
        let corrected = called(given, DAYS + 1);
        fed(&harness, HOSPITAL_DOMAIN, "H-1", &corrected).await;
        is_asked(&harness, "H-2", given).await;
    }
}

#[tokio::test]
async fn a_twin_renumbered_over_iti_8_without_a_name_is_found_too() {
    if !e2e_enabled() {
        return;
    }
    let v2 = Box::pin(V2::start(Cursors::default())).await;
    let born = ago(DAYS).replace('-', "");
    for (control, value, number) in [("T-1", "H-1", 0), ("T-2", "H-2", 0), ("T-3", "H-1", 3)] {
        let numbers = format!("{value}^^^&2.999.1.1&ISO~{}", bsn_cx(number));
        let text = adt("A08", control, &numbers, 0, &born).replacen(
            "Proefsma^Ada^^^^^L",
            "Wolderink^Baby girl^^^^^L",
            1,
        );
        let answer = v2.send(&text).await;
        assert_eq!("AA", code(&answer), "{answer}");
    }
    is_asked(&v2.pix, "H-2", "over ITI-8").await;
}

#[tokio::test]
async fn a_child_who_was_one_of_several_and_was_removed_is_another_child() {
    if !e2e_enabled() {
        return;
    }
    let harness = Harness::start(synthetic_seeds()).await;
    let mut several = called("Baby girl", DAYS);
    several["multipleBirthBoolean"] = json!(true);
    fed(&harness, PRACTICE_DOMAIN, "P-1", &several).await;
    fed(&harness, HOSPITAL_DOMAIN, "H-2", &called("Baby girl", DAYS)).await;
    removed(&harness, PRACTICE_DOMAIN, "P-1").await;
    is_asked(&harness, "H-2", "its Source said that there were several").await;
}

#[tokio::test]
async fn a_child_whom_a_steward_called_another_one_and_who_was_removed_stays_another_child() {
    if !e2e_enabled() {
        return;
    }
    let harness = Harness::start(synthetic_seeds()).await;
    let children = [(PRACTICE_DOMAIN, "P-1"), (HOSPITAL_DOMAIN, "H-2")];
    for (system, value) in children {
        fed(&harness, system, value, &json!({})).await;
    }
    aged(&harness, i32::try_from(DAYS - 1).expect("an age")).await;
    for (system, value) in children {
        fed(&harness, system, value, &called("Baby girl", DAYS)).await;
    }
    assert_eq!(1, unnamed(&harness).await, "two Sources, and no name tells");
    for row in queue(&harness, "").await.rows {
        let read = candidate(&harness, &row.id).await;
        let answer = decide(&harness, &row.id, &body("not-a-match", &read, "")).await;
        assert_eq!(StatusCode::OK, answer.status, "{}", answer.body);
    }
    removed(&harness, PRACTICE_DOMAIN, "P-1").await;
    is_asked(&harness, "H-2", "a steward said that they are two").await;
    let pair = waits(&harness, "unnamed").await;
    assert!(pair.another_child.is_some(), "the page tells of P-1");
}

/// The store cannot tell this child from a twin: both records stood under the number at one time.
#[tokio::test]
async fn a_duplicate_of_a_single_child_that_was_removed_and_not_merged_is_asked_about() {
    if !e2e_enabled() {
        return;
    }
    let harness = two().await;
    removed(&harness, HOSPITAL_DOMAIN, "H-2").await;
    is_asked(&harness, "H-1", "a duplicate").await;
}

#[tokio::test]
async fn a_single_child_who_was_removed_and_registered_again_keeps_the_late_record() {
    if !e2e_enabled() {
        return;
    }
    let harness = Harness::start(synthetic_seeds()).await;
    let baby = called("Baby girl", DAYS);
    fed(&harness, HOSPITAL_DOMAIN, "H-1", &baby).await;
    removed(&harness, HOSPITAL_DOMAIN, "H-1").await;
    fed(&harness, HOSPITAL_DOMAIN, "H-2", &baby).await;
    joins(&harness, HOSPITAL_DOMAIN, "H-2", "one after the other").await;
}

#[tokio::test]
async fn a_record_removed_at_the_moment_the_next_one_began_was_not_beside_it() {
    if !e2e_enabled() {
        return;
    }
    let harness = two().await;
    removed(&harness, HOSPITAL_DOMAIN, "H-1").await;
    let moved = sqlx::query(
        "UPDATE pix.source_record r SET removed_at = (
             SELECT max(v.received_at) FROM pix.source_record_version v
             JOIN pix.source_record o ON o.id = v.record_id
             WHERE o.domain_id = r.domain_id AND o.removed_at IS NULL)
         WHERE r.removed_at IS NOT NULL",
    )
    .execute(harness.store.pool())
    .await
    .expect("the removal is moved");
    assert_eq!(1, moved.rows_affected());
    joins(&harness, HOSPITAL_DOMAIN, "H-2", "they only touch").await;
}

#[tokio::test]
async fn a_duplicate_the_hospital_merged_is_no_other_child() {
    if !e2e_enabled() {
        return;
    }
    let harness = two().await;
    let mut merged: Value = called("Baby girl", DAYS);
    merged["active"] = json!(false);
    merged["link"] = json!([{"type": "replaced-by", "other": {
        "identifier": {"system": HOSPITAL_DOMAIN, "value": "H-2"}
    }}]);
    fed(&harness, HOSPITAL_DOMAIN, "H-1", &merged).await;
    joins(&harness, HOSPITAL_DOMAIN, "H-2", "merged").await;
}

#[tokio::test]
async fn a_single_child_whose_birth_date_was_corrected_leaves_the_late_records_together() {
    if !e2e_enabled() {
        return;
    }
    let harness = Harness::start(synthetic_seeds()).await;
    for days in [DAYS, DAYS + 1] {
        fed(&harness, HOSPITAL_DOMAIN, "H-1", &called("Emma", days)).await;
    }
    fed(&harness, PRACTICE_DOMAIN, "P-1", &called("Baby girl", DAYS)).await;
    joins(&harness, PRACTICE_DOMAIN, "P-1", "the hospital had one").await;
}

#[tokio::test]
async fn a_single_child_who_was_renumbered_leaves_the_late_records_together() {
    if !e2e_enabled() {
        return;
    }
    let harness = Harness::start(synthetic_seeds()).await;
    fed(&harness, HOSPITAL_DOMAIN, "H-1", &called("Baby girl", DAYS)).await;
    let own = numbered("Baby girl", "H-1", 3);
    fed(&harness, HOSPITAL_DOMAIN, "H-1", &own).await;
    fed(&harness, PRACTICE_DOMAIN, "P-1", &called("Baby girl", DAYS)).await;
    joins(&harness, PRACTICE_DOMAIN, "P-1", "the hospital had one").await;
}

/// Asserts that the practice's P-1 stands alone and the laboratory's L-1 does not join it, at
/// first and when it is sent again, and that the page lists another child or tells of one.
async fn late_ones_stay_two(harness: &Harness, why: &str) {
    fed(harness, PRACTICE_DOMAIN, "P-1", &called("Baby girl", DAYS)).await;
    for _ in 0..2 {
        late(harness).await;
        assert_ne!(
            owner(harness, PRACTICE_DOMAIN, "P-1").await,
            owner(harness, LABORATORY_DOMAIN, "L-1").await,
            "{why}: each may be of another child"
        );
    }
    let (practice, laboratory) = (
        owner(harness, PRACTICE_DOMAIN, "P-1").await,
        owner(harness, LABORATORY_DOMAIN, "L-1").await,
    );
    let pair = waits(harness, "unnamed").await;
    let third = pair.others.iter().any(|one| {
        let person = format!("Patient/{}", one.person);
        !practice.contains(&person) && !laboratory.contains(&person)
    });
    assert!(
        pair.another_child.is_some() || third,
        "{why}: the page tells of one"
    );
}

#[tokio::test]
async fn two_late_records_do_not_join_when_both_twins_have_their_own_numbers() {
    if !e2e_enabled() {
        return;
    }
    let harness = two().await;
    for (value, index) in [("H-1", 3), ("H-2", 4)] {
        let own = numbered("Baby girl", value, index);
        fed(&harness, HOSPITAL_DOMAIN, value, &own).await;
    }
    late_ones_stay_two(&harness, "both renumbered").await;
}

#[tokio::test]
async fn two_late_records_do_not_join_when_both_twins_were_removed() {
    if !e2e_enabled() {
        return;
    }
    let harness = two().await;
    for value in ["H-1", "H-2"] {
        removed(&harness, HOSPITAL_DOMAIN, value).await;
    }
    late_ones_stay_two(&harness, "both removed").await;
}

#[tokio::test]
async fn two_late_records_do_not_join_when_one_twin_was_renumbered_and_the_other_removed() {
    if !e2e_enabled() {
        return;
    }
    let harness = two().await;
    let own = numbered("Baby girl", "H-1", 3);
    fed(&harness, HOSPITAL_DOMAIN, "H-1", &own).await;
    removed(&harness, HOSPITAL_DOMAIN, "H-2").await;
    late_ones_stay_two(&harness, "one of each").await;
}

/// Such a record stays under the number, so the late record fits two children.
#[tokio::test]
async fn a_twin_whose_record_was_made_inactive_is_another_child() {
    if !e2e_enabled() {
        return;
    }
    let harness = two().await;
    let mut inactive = called("Baby girl", DAYS);
    inactive["active"] = json!(false);
    fed(&harness, HOSPITAL_DOMAIN, "H-1", &inactive).await;
    for _ in 0..2 {
        late(&harness).await;
        for value in ["H-1", "H-2"] {
            assert_ne!(
                owner(&harness, HOSPITAL_DOMAIN, value).await,
                owner(&harness, LABORATORY_DOMAIN, "L-1").await,
                "it may be of either, and not surely of {value}"
            );
        }
    }
    let rows = queue(&harness, "").await.rows;
    let asked = rows.iter().any(|row| {
        let mut sides = [&row.a, &row.b].into_iter();
        sides.any(|side| side.domain.system == LABORATORY_DOMAIN)
    });
    assert!(asked, "a steward is asked");
}

#[tokio::test]
async fn two_gone_records_that_were_one_child_keep_no_late_records_apart() {
    if !e2e_enabled() {
        return;
    }
    let harness = two().await;
    for row in queue(&harness, "").await.rows {
        let read = candidate(&harness, &row.id).await;
        let answer = decide(&harness, &row.id, &body("link", &read, "")).await;
        assert_eq!(StatusCode::OK, answer.status, "{}", answer.body);
    }
    assert_eq!(
        owner(&harness, HOSPITAL_DOMAIN, "H-1").await,
        owner(&harness, HOSPITAL_DOMAIN, "H-2").await,
        "a steward said that they are one"
    );
    for value in ["H-1", "H-2"] {
        removed(&harness, HOSPITAL_DOMAIN, value).await;
    }
    fed(&harness, PRACTICE_DOMAIN, "P-1", &called("Baby girl", DAYS)).await;
    joins(&harness, PRACTICE_DOMAIN, "P-1", "they were one").await;
}

#[tokio::test]
async fn two_late_records_of_a_single_child_who_was_removed_join_each_other() {
    if !e2e_enabled() {
        return;
    }
    let harness = Harness::start(synthetic_seeds()).await;
    let mother = called("Testina", 11_000);
    fed(&harness, HOSPITAL_DOMAIN, "M-1", &mother).await;
    fed(&harness, HOSPITAL_DOMAIN, "H-1", &called("Baby girl", DAYS)).await;
    removed(&harness, HOSPITAL_DOMAIN, "H-1").await;
    fed(&harness, PRACTICE_DOMAIN, "P-1", &called("Baby girl", DAYS)).await;
    joins(&harness, PRACTICE_DOMAIN, "P-1", "her mother is no twin").await;
}
