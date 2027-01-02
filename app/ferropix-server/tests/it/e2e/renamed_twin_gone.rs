// SPDX-FileCopyrightText: Cadasto B.V.
// SPDX-License-Identifier: BUSL-1.1

//! A late record under the name a renamed twin had, when that twin no longer carries the number
//! they shared or her record was removed (#1521), behind `FERROPIX_E2E`. No specification
//! governs this: our own design. Every name, date and identifier is synthetic.
#![expect(
    clippy::disallowed_types,
    reason = "the test seam: the bodies and answers are JSON values"
)]

use ferropix_testkit::containers::e2e_enabled;
use ferropix_testkit::synthetic::{HOSPITAL_DOMAIN, LABORATORY_DOMAIN, PRACTICE_DOMAIN};
use http::Method;
use serde_json::json;

use super::decisions::queue;
use super::feeds::condition;
use super::pixm::{Harness, synthetic_seeds};
use super::renamed_twin::{called, unnamed};
use super::renamed_twin_asked::{DAYS, joins_neither, late, numbered, since};
use super::silent::ago;
use super::undone::owner;
use super::unread::fed;

/// Removes the record `value` of `system` over ITI-104.
async fn removed(harness: &Harness, system: &str, value: &str) {
    let uri = format!("/fhir/Patient?{}", condition(system, value));
    let answer = harness
        .send(Method::DELETE, &uri, Some(&harness.source()), &[], None)
        .await;
    assert!(answer.status.is_success(), "{}", answer.body);
}

/// Feeds the late record and asserts that it joins the hospital's H-2 and nobody is asked.
async fn joins_the_other(harness: &Harness, why: &str) {
    let asked = queue(harness, "").await.total;
    late(harness).await;
    assert_eq!(
        owner(harness, HOSPITAL_DOMAIN, "H-2").await,
        owner(harness, LABORATORY_DOMAIN, "L-1").await,
        "{why}"
    );
    assert_eq!(
        asked,
        queue(harness, "").await.total,
        "{why}: nobody is asked"
    );
}

#[tokio::test]
async fn a_late_record_joins_neither_twin_when_the_renamed_one_has_her_own_number() {
    if !e2e_enabled() {
        return;
    }
    let harness = since(&called("Emma", DAYS)).await;
    let own = numbered("Emma", "H-1", 3);
    fed(&harness, HOSPITAL_DOMAIN, "H-1", &own).await;
    joins_neither(&harness, "renumbered").await;
}

#[tokio::test]
async fn a_late_record_does_not_join_the_twin_of_a_renamed_child_who_was_removed() {
    if !e2e_enabled() {
        return;
    }
    let harness = since(&called("Emma", DAYS)).await;
    removed(&harness, HOSPITAL_DOMAIN, "H-1").await;
    for _ in 0..2 {
        late(&harness).await;
        assert_ne!(
            owner(&harness, HOSPITAL_DOMAIN, "H-2").await,
            owner(&harness, LABORATORY_DOMAIN, "L-1").await,
            "it may be of the child who was removed"
        );
    }
    assert!(unnamed(&harness).await > 0, "a steward is asked");
}

#[tokio::test]
async fn a_twin_whose_merged_record_alone_had_the_number_is_found_through_it() {
    if !e2e_enabled() {
        return;
    }
    let harness = Harness::start(synthetic_seeds()).await;
    for value in ["H-2", "H-9"] {
        fed(&harness, HOSPITAL_DOMAIN, value, &called("Baby girl", DAYS)).await;
    }
    let own = numbered("Emma", "H-1", 3);
    fed(&harness, HOSPITAL_DOMAIN, "H-1", &own).await;
    let mut merged = called("Baby girl", DAYS);
    merged["active"] = json!(false);
    merged["link"] = json!([{"type": "replaced-by", "other": {
        "identifier": {"system": HOSPITAL_DOMAIN, "value": "H-1"}
    }}]);
    fed(&harness, HOSPITAL_DOMAIN, "H-9", &merged).await;
    joins_neither(&harness, "merged into a record with her own number").await;
}

#[tokio::test]
async fn a_child_beside_one_who_never_had_its_name_keeps_the_late_record() {
    if !e2e_enabled() {
        return;
    }
    let harness = Harness::start(synthetic_seeds()).await;
    fed(&harness, HOSPITAL_DOMAIN, "H-1", &called("Anna", DAYS)).await;
    fed(&harness, HOSPITAL_DOMAIN, "H-2", &called("Baby girl", DAYS)).await;
    let own = numbered("Emma", "H-1", 3);
    fed(&harness, HOSPITAL_DOMAIN, "H-1", &own).await;
    joins_the_other(&harness, "no other child had the name").await;
}

#[tokio::test]
async fn a_removed_record_of_the_child_itself_is_no_other_child() {
    if !e2e_enabled() {
        return;
    }
    let harness = Harness::start(synthetic_seeds()).await;
    fed(&harness, HOSPITAL_DOMAIN, "H-2", &called("Baby girl", DAYS)).await;
    fed(&harness, PRACTICE_DOMAIN, "P-1", &called("Baby girl", DAYS)).await;
    assert_eq!(
        owner(&harness, HOSPITAL_DOMAIN, "H-2").await,
        owner(&harness, PRACTICE_DOMAIN, "P-1").await,
        "one child"
    );
    fed(&harness, PRACTICE_DOMAIN, "P-1", &called("Emma", DAYS)).await;
    removed(&harness, PRACTICE_DOMAIN, "P-1").await;
    joins_the_other(&harness, "the removed record was hers").await;
}

#[tokio::test]
async fn a_sibling_of_another_birth_date_is_no_twin() {
    if !e2e_enabled() {
        return;
    }
    let harness = Harness::start(synthetic_seeds()).await;
    let older = DAYS + 700;
    fed(
        &harness,
        HOSPITAL_DOMAIN,
        "H-1",
        &called("Baby girl", older),
    )
    .await;
    fed(&harness, HOSPITAL_DOMAIN, "H-2", &called("Baby girl", DAYS)).await;
    let mut own = numbered("Emma", "H-1", 3);
    own["birthDate"] = json!(ago(older));
    fed(&harness, HOSPITAL_DOMAIN, "H-1", &own).await;
    joins_the_other(&harness, "a sister of another year").await;
}

#[tokio::test]
async fn a_number_many_persons_hold_leads_to_no_twin() {
    if !e2e_enabled() {
        return;
    }
    let harness = since(&called("Emma", DAYS)).await;
    for (index, family) in [
        "Aalders",
        "Brinkhof",
        "Coenders",
        "Dijkgraaf",
        "Ebbers",
        "Fokkens",
    ]
    .iter()
    .enumerate()
    {
        let age = 12_000 + 400 * i64::try_from(index).expect("a small index");
        let mut other = called("Testina", age);
        other["name"][0]["family"] = json!(family);
        let value = format!("H-{}", index + 10);
        fed(&harness, HOSPITAL_DOMAIN, &value, &other).await;
    }
    let held: i64 = sqlx::query_scalar("SELECT count(*) FROM pix.shared_number")
        .fetch_one(harness.store.pool())
        .await
        .expect("the shared numbers");
    assert_eq!(1, held, "the number says nothing of who a patient is");
    let own = numbered("Emma", "H-1", 3);
    fed(&harness, HOSPITAL_DOMAIN, "H-1", &own).await;
    joins_the_other(&harness, "the number is of many").await;
}
