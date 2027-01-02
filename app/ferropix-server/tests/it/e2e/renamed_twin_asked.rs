// SPDX-FileCopyrightText: Cadasto B.V.
// SPDX-License-Identifier: BUSL-1.1

//! How a twin came to be called otherwise, and what becomes of the question about a late record
//! while nobody has answered it (#1509), behind `FERROPIX_E2E`. No specification governs this:
//! our own design. Every name, date and identifier is synthetic.
#![expect(
    clippy::disallowed_types,
    reason = "the test seam: the bodies and answers are JSON values"
)]

use ferropix_server::hl7v2::cursor::Cursors;
use ferropix_testkit::containers::e2e_enabled;
use ferropix_testkit::synthetic::{HOSPITAL_DOMAIN, LABORATORY_DOMAIN};
use http::{Method, StatusCode};
use serde_json::{Value, json};

use super::decisions::{body, candidate, decide, queue};
use super::feeds::condition;
use super::hl7v2::{V2, adt, bsn_cx, code};
use super::pixm::{Harness, synthetic_seeds};
use super::renamed_twin::{are_three, called, twins, unnamed};
use super::silent::{ago, of};
use super::undone::owner;
use super::unread::fed;
use super::{BSN_SYSTEM, bsn};

/// The age in days of the children, whose late record comes after 180 days.
pub(super) const DAYS: i64 = 400;

/// What the hospital states of a child under their `value` with the number `index` in place of
/// the mother's.
pub(super) fn numbered(given: &str, value: &str, index: usize) -> Value {
    let mut child = called(given, DAYS);
    child["identifier"] = json!([
        {"system": HOSPITAL_DOMAIN, "value": value},
        {"system": BSN_SYSTEM, "value": bsn(index).expose()}
    ]);
    child
}

/// Feeds the laboratory's L-1, who says "Baby girl".
pub(super) async fn late(harness: &Harness) {
    fed(
        harness,
        LABORATORY_DOMAIN,
        "L-1",
        &called("Baby girl", DAYS),
    )
    .await;
}

/// The hospital's H-1 and H-2 as "Baby girl", and then H-1 as `since`.
pub(super) async fn since(since: &Value) -> Harness {
    let harness = Harness::start(synthetic_seeds()).await;
    for value in ["H-1", "H-2"] {
        fed(&harness, HOSPITAL_DOMAIN, value, &called("Baby girl", DAYS)).await;
    }
    fed(&harness, HOSPITAL_DOMAIN, "H-1", since).await;
    harness
}

/// Asserts that the laboratory's record joins neither child, at first and when sent again.
pub(super) async fn joins_neither(harness: &Harness, why: &str) {
    for _ in 0..2 {
        late(harness).await;
        are_three(harness, why).await;
    }
    assert!(unnamed(harness).await > 0, "{why}: a steward is asked");
}

/// Answers the pair of the laboratory's record with the hospital's `value` with `verdict`.
pub(super) async fn answered(harness: &Harness, value: &str, verdict: &str) {
    let person = owner(harness, HOSPITAL_DOMAIN, value).await;
    let conflict = if value == "H-1" {
        "number_alone"
    } else {
        "unnamed"
    };
    for row in queue(harness, "").await.rows {
        let late = [&row.a, &row.b]
            .iter()
            .any(|side| side.domain.system == LABORATORY_DOMAIN);
        let read = candidate(harness, &row.id).await;
        if late && read.evidence.conflicts == [conflict] {
            let answer = decide(harness, &row.id, &body(verdict, &read, "")).await;
            assert_eq!(StatusCode::OK, answer.status, "{}", answer.body);
            return;
        }
    }
    panic!("no pair of the late record waits with {person:?}");
}

#[tokio::test]
async fn a_twin_whose_first_record_was_merged_had_the_name_of_that_record() {
    if !e2e_enabled() {
        return;
    }
    let harness = Harness::start(synthetic_seeds()).await;
    for value in ["H-2", "H-9"] {
        fed(&harness, HOSPITAL_DOMAIN, value, &called("Baby girl", DAYS)).await;
    }
    fed(&harness, HOSPITAL_DOMAIN, "H-1", &called("Emma", DAYS)).await;
    let mut merged = called("Baby girl", DAYS);
    merged["active"] = json!(false);
    merged["link"] = json!([{"type": "replaced-by", "other": {
        "identifier": {"system": HOSPITAL_DOMAIN, "value": "H-1"}
    }}]);
    fed(&harness, HOSPITAL_DOMAIN, "H-9", &merged).await;
    joins_neither(&harness, "merged").await;
}

#[tokio::test]
async fn a_twin_with_another_family_name_or_no_given_name_left_had_the_name_before() {
    if !e2e_enabled() {
        return;
    }
    let mut family = called("Baby girl", DAYS);
    family["name"][0]["family"] = json!("Proefsma");
    let nameless = json!({"birthDate": ago(DAYS), "name": [{"family": "Wolderink"}]});
    for (why, said) in [("another family name", family), ("no given name", nameless)] {
        joins_neither(&since(&said).await, why).await;
    }
}

#[tokio::test]
async fn a_twin_who_was_renamed_and_died_had_the_name_before() {
    if !e2e_enabled() {
        return;
    }
    let harness = since(&called("Emma", DAYS)).await;
    let mut died = called("Emma", DAYS);
    died["deceasedBoolean"] = json!(true);
    fed(&harness, HOSPITAL_DOMAIN, "H-1", &died).await;
    joins_neither(&harness, "Emma died").await;
}

#[tokio::test]
async fn an_open_question_holds_when_the_renamed_twin_gets_another_number_or_is_removed() {
    if !e2e_enabled() {
        return;
    }
    for removed in [false, true] {
        let harness = twins(DAYS, &json!({"deceasedBoolean": true}), false).await;
        joins_neither(&harness, "both under the number").await;
        let asked = unnamed(&harness).await;
        if removed {
            let uri = format!("/fhir/Patient?{}", condition(HOSPITAL_DOMAIN, "H-1"));
            let answer = harness
                .send(Method::DELETE, &uri, Some(&harness.source()), &[], None)
                .await;
            assert!(answer.status.is_success(), "{}", answer.body);
        } else {
            fed(
                &harness,
                HOSPITAL_DOMAIN,
                "H-1",
                &numbered("Emma", "H-1", 3),
            )
            .await;
        }
        for given in ["Baby girl", "Baby girl", "Emma", "Baby girl"] {
            let said = called(given, DAYS);
            fed(&harness, LABORATORY_DOMAIN, "L-1", &said).await;
            assert_ne!(
                owner(&harness, LABORATORY_DOMAIN, "L-1").await,
                owner(&harness, HOSPITAL_DOMAIN, "H-2").await,
                "removed {removed}: nobody answered, and it says {given}"
            );
        }
        assert!(unnamed(&harness).await >= asked.min(1), "it still waits");
        answered(&harness, "H-2", "link").await;
        late(&harness).await;
        assert_eq!(
            owner(&harness, LABORATORY_DOMAIN, "L-1").await,
            owner(&harness, HOSPITAL_DOMAIN, "H-2").await,
            "removed {removed}: the steward said so"
        );
    }
}

#[tokio::test]
async fn an_open_question_holds_against_a_score_too() {
    if !e2e_enabled() {
        return;
    }
    let harness = Harness::start_with(synthetic_seeds(), |settings| {
        settings.matching.auto_link = true;
    })
    .await;
    for value in ["H-1", "H-2"] {
        let baby = called("Baby girl", DAYS);
        fed(&harness, HOSPITAL_DOMAIN, value, &baby).await;
    }
    fed(&harness, HOSPITAL_DOMAIN, "H-1", &called("Emma", DAYS)).await;
    joins_neither(&harness, "auto_link").await;
    fed(
        &harness,
        HOSPITAL_DOMAIN,
        "H-1",
        &numbered("Emma", "H-1", 3),
    )
    .await;
    for _ in 0..2 {
        late(&harness).await;
        are_three(&harness, "auto_link, another number").await;
    }
}

#[tokio::test]
async fn what_a_steward_says_of_a_late_record_holds_when_it_is_sent_again() {
    if !e2e_enabled() {
        return;
    }
    // Linked to the twin who kept the name.
    let harness = since(&called("Emma", DAYS)).await;
    late(&harness).await;
    answered(&harness, "H-2", "link").await;
    for _ in 0..2 {
        let twin = owner(&harness, HOSPITAL_DOMAIN, "H-2").await;
        assert_eq!(twin, owner(&harness, LABORATORY_DOMAIN, "L-1").await);
        assert_ne!(twin, owner(&harness, HOSPITAL_DOMAIN, "H-1").await);
        late(&harness).await;
    }
    // Said not to be Emma's: whether it is her twin's is still asked.
    let harness = since(&called("Emma", DAYS)).await;
    late(&harness).await;
    answered(&harness, "H-1", "not-a-match").await;
    joins_neither(&harness, "not Emma's").await;
}

#[tokio::test]
async fn a_late_record_beside_a_boy_and_a_girl_joins_by_a_sex_alone() {
    if !e2e_enabled() {
        return;
    }
    let sexed = |given: &str, sex: &str| {
        let mut child = called(given, DAYS);
        child["gender"] = json!(sex);
        child
    };
    for sex in ["male", ""] {
        let harness = Harness::start(synthetic_seeds()).await;
        for (value, given, sex) in [
            ("H-1", "Baby", "female"),
            ("H-2", "Baby", "male"),
            ("H-1", "Emma", "female"),
        ] {
            fed(&harness, HOSPITAL_DOMAIN, value, &sexed(given, sex)).await;
        }
        let said = if sex.is_empty() {
            called("Baby", DAYS)
        } else {
            sexed("Baby", sex)
        };
        fed(&harness, LABORATORY_DOMAIN, "L-1", &said).await;
        let boy = owner(&harness, HOSPITAL_DOMAIN, "H-2").await;
        let late = owner(&harness, LABORATORY_DOMAIN, "L-1").await;
        assert_eq!(!sex.is_empty(), boy == late, "it states the sex {sex:?}");
    }
}

#[tokio::test]
async fn a_late_record_beside_triplets_of_whom_two_were_renamed_waits() {
    if !e2e_enabled() {
        return;
    }
    let harness = since(&called("Emma", DAYS)).await;
    fed(&harness, HOSPITAL_DOMAIN, "H-3", &called("Baby girl", DAYS)).await;
    fed(&harness, HOSPITAL_DOMAIN, "H-3", &called("Anna", DAYS)).await;
    joins_neither(&harness, "triplets").await;
    assert_ne!(
        owner(&harness, LABORATORY_DOMAIN, "L-1").await,
        owner(&harness, HOSPITAL_DOMAIN, "H-3").await
    );
}

#[tokio::test]
async fn a_twin_renamed_over_iti_8_had_the_name_before() {
    if !e2e_enabled() {
        return;
    }
    let v2 = Box::pin(V2::start(Cursors::default())).await;
    let born = ago(DAYS).replace('-', "");
    for (control, value, given) in [
        ("T-1", "H-1", "Baby girl"),
        ("T-2", "H-2", "Baby girl"),
        ("T-3", "H-1", "Emma"),
    ] {
        let numbers = format!("{value}^^^&2.999.1.1&ISO~{}", bsn_cx(0));
        let text = adt("A08", control, &numbers, 0, &born).replacen(
            "Proefsma^Ada^^^^^L",
            &format!("Wolderink^{given}^^^^^L"),
            1,
        );
        let answer = v2.send(&text).await;
        assert_eq!("AA", code(&answer), "{answer}");
    }
    joins_neither(&v2.pix, "over ITI-8").await;
}

/// The family name alone tells no two children apart, so this one has to stay as it was.
#[tokio::test]
async fn a_single_child_with_another_family_name_keeps_the_late_record() {
    if !e2e_enabled() {
        return;
    }
    let harness = Harness::start(synthetic_seeds()).await;
    let born = ago(DAYS);
    fed(&harness, HOSPITAL_DOMAIN, "H-1", &called("Emma", DAYS)).await;
    late_named(&harness, "Emma").await;
    let mut married = of(&born, &["Emma"], json!({}));
    married["name"][0]["family"] = json!("Proefsma");
    fed(&harness, HOSPITAL_DOMAIN, "H-1", &married).await;
    late_named(&harness, "Emma").await;
    assert_eq!(
        owner(&harness, HOSPITAL_DOMAIN, "H-1").await,
        owner(&harness, LABORATORY_DOMAIN, "L-1").await
    );
    assert_eq!(0, queue(&harness, "").await.total, "nobody is asked");
}

/// Feeds the laboratory's L-1 as `given`.
async fn late_named(harness: &Harness, given: &str) {
    fed(harness, LABORATORY_DOMAIN, "L-1", &called(given, DAYS)).await;
}

#[tokio::test]
async fn the_own_number_of_the_twin_who_died_ends_the_question_and_brings_no_death_to_the_other() {
    if !e2e_enabled() {
        return;
    }
    let harness = twins(DAYS, &json!({"deceasedBoolean": true}), false).await;
    joins_neither(&harness, "nobody said whose it is").await;
    let asked = unnamed(&harness).await;
    let mut named = called("Baby girl", DAYS);
    named["identifier"] = json!([
        {"system": LABORATORY_DOMAIN, "value": "L-1"},
        {"system": BSN_SYSTEM, "value": bsn(0).expose()},
        {"system": HOSPITAL_DOMAIN, "value": "H-2"}
    ]);
    for when in [
        "named",
        "sent again",
        "after the living twin",
        "after the other",
    ] {
        match when {
            "after the living twin" => {
                let emma = called("Emma", DAYS);
                fed(&harness, HOSPITAL_DOMAIN, "H-1", &emma).await;
            }
            "after the other" => {
                let mut died = called("Baby girl", DAYS);
                died["deceasedBoolean"] = json!(true);
                fed(&harness, HOSPITAL_DOMAIN, "H-2", &died).await;
            }
            _ => {
                fed(&harness, LABORATORY_DOMAIN, "L-1", &named).await;
            }
        }
        let emma = owner(&harness, HOSPITAL_DOMAIN, "H-1").await;
        let other = owner(&harness, HOSPITAL_DOMAIN, "H-2").await;
        let late = owner(&harness, LABORATORY_DOMAIN, "L-1").await;
        assert_eq!(other, late, "{when}: it names the child who died");
        assert_ne!(emma, late, "{when}");
        assert_eq!(asked - 1, unnamed(&harness).await, "{when}: answered");
        let served = harness
            .send(
                Method::GET,
                &format!("/fhir/{}", emma.first().expect("a patient")),
                Some(&harness.consumer()),
                &[],
                None,
            )
            .await;
        assert_eq!(StatusCode::OK, served.status, "{}", served.body);
        let emma = served.json();
        assert!(emma["deceasedBoolean"] != true, "{when}: she lives: {emma}");
    }
}

#[tokio::test]
async fn the_own_number_of_the_renamed_twin_ends_the_question_about_the_other() {
    if !e2e_enabled() {
        return;
    }
    let harness = twins(DAYS, &json!({"deceasedBoolean": true}), false).await;
    joins_neither(&harness, "nobody said whose it is").await;
    let asked = unnamed(&harness).await;
    // A number without a name in common joins nobody, so her old name leaves the question open.
    for (given, closed) in [("Baby girl", 0), ("Emma", 1), ("Emma", 1)] {
        let mut named = called(given, DAYS);
        named["identifier"] = json!([
            {"system": LABORATORY_DOMAIN, "value": "L-1"},
            {"system": BSN_SYSTEM, "value": bsn(0).expose()},
            {"system": HOSPITAL_DOMAIN, "value": "H-1"}
        ]);
        fed(&harness, LABORATORY_DOMAIN, "L-1", &named).await;
        let emma = owner(&harness, HOSPITAL_DOMAIN, "H-1").await;
        let other = owner(&harness, HOSPITAL_DOMAIN, "H-2").await;
        let late = owner(&harness, LABORATORY_DOMAIN, "L-1").await;
        assert_eq!(closed == 1, emma == late, "it says {given}");
        assert_ne!(other, late, "it says {given}");
        assert_eq!(asked - closed, unnamed(&harness).await, "it says {given}");
    }
    let reason: Vec<String> =
        sqlx::query_scalar("SELECT reason FROM pix.candidate WHERE status = 'withdrawn'")
            .fetch_all(harness.store.pool())
            .await
            .expect("the closed pair reads");
    assert_eq!(vec!["own number".to_owned()], reason);
}
