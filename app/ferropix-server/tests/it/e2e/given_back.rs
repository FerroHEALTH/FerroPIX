// SPDX-FileCopyrightText: Cadasto B.V.
// SPDX-License-Identifier: BUSL-1.1

//! Whose a pseudonym is that was given back, once a record leaves its patient (#1472, #1474),
//! over PostgreSQL 18 and 19.
//!
//! Behind `FERROPIX_E2E`, by real ITI-83 answers. The return names one record, but results of
//! every record of the patient can be filed under the pseudonym. The one the patient's record
//! is read by stays, and a steward is asked. Every number and pseudonym is synthetic.
#![expect(
    clippy::disallowed_types,
    reason = "the test seam: the bodies are JSON values"
)]

use ferropix_testkit::containers::e2e_enabled;
use ferropix_testkit::synthetic::{HOSPITAL_DOMAIN, LABORATORY_DOMAIN, PRACTICE_DOMAIN};
use http::StatusCode;
use serde_json::json;

use super::apart::{HOSPITAL, LABORATORY, feed, person_of};
use super::corrected_pseudonym::{are_two, hospital_as, laboratory};
use super::merges::{merge, preview};
use super::pixm::Harness;
use super::placed::{answered, listed, named_at, taken_out_before, upgraded};
use super::pseudonyms::{current_and_old, started};
use super::returned::given_to;
use super::silent::{carrying, of};
use super::taken_out::{
    HOSPITAL_FIRST, asked, asked_about, made_while_one, only, stays_and_is_asked, taken_out,
};
use super::unread::fed;
use super::{BSN_SYSTEM, bsn};

/// The pseudonym a restored store no longer holds.
const HAD: &str = "5f0c2a9e-0000-4000-8000-000000001474";

/// Gives [`HAD`] back by the number of `record`.
async fn given_back(harness: &Harness, record: (&str, &str)) {
    let given = given_to(harness, record, HAD).await;
    assert_eq!(StatusCode::OK, given.status, "{}", given.body);
}

/// One person of both records whose only pseudonym was given back by the number of `record`.
async fn alone(record: (&str, &str)) -> Harness {
    let harness = started().await;
    for one in HOSPITAL_FIRST {
        feed(&harness, one, "Ada", Some(0)).await;
    }
    given_back(&harness, record).await;
    assert_eq!(HAD, only(&harness, HOSPITAL).await, "the current one");
    harness
}

#[tokio::test]
async fn the_only_pseudonym_given_back_stays_after_take_out_and_is_asked_about() {
    if !e2e_enabled() {
        return;
    }
    for record in HOSPITAL_FIRST {
        let harness = alone(record).await;
        let taken = taken_out(&harness).await;
        stays_and_is_asked(&harness, &taken, (HAD, None)).await;
    }
}

#[tokio::test]
async fn the_only_pseudonym_given_back_stays_after_a_corrected_number_and_is_asked_about() {
    if !e2e_enabled() {
        return;
    }
    for record in HOSPITAL_FIRST {
        let harness = started().await;
        hospital_as(&harness, "H-1").await;
        laboratory(&harness, "H-1").await;
        given_back(&harness, record).await;
        laboratory(&harness, "H-2").await;
        are_two(&harness).await;
        assert_eq!(HAD, only(&harness, HOSPITAL).await, "no record is emptied");
        assert_ne!(HAD, only(&harness, LABORATORY).await, "their own");
        let list = listed(&harness).await;
        assert_eq!(1, list.total, "{record:?}: a steward is asked");
        assert!(!list.rows[0].aside, "the first patient has it meanwhile");
    }
}

#[tokio::test]
async fn a_former_pseudonym_given_back_goes_with_its_record_and_is_asked_about() {
    if !e2e_enabled() {
        return;
    }
    let (harness, made) = made_while_one(HOSPITAL_FIRST).await;
    given_back(&harness, LABORATORY).await;
    let taken = taken_out(&harness).await;
    assert_eq!(StatusCode::OK, taken.status, "{}", taken.body);
    assert_eq!(made, only(&harness, HOSPITAL).await, "no record is emptied");
    let (current, old) = current_and_old(&asked(&harness, LABORATORY).await);
    assert!(
        current.iter().chain(&old).any(|one| one == HAD),
        "it goes with the record it was given back by"
    );
    let rows = asked_about(&harness, &taken).await;
    assert_eq!(2, rows.len(), "results of either can stand under each");
}

#[tokio::test]
async fn a_wrong_answer_about_a_pseudonym_given_back_is_answered_again() {
    if !e2e_enabled() {
        return;
    }
    let harness = alone(LABORATORY).await;
    taken_out(&harness).await;
    let id = listed(&harness).await.rows[0].id.clone();
    let first = answered(&harness, &id, "first").await;
    assert_eq!(StatusCode::OK, first.status, "{}", first.body);
    let again = answered(&harness, &id, "other").await;
    assert_eq!(StatusCode::OK, again.status, "{}", again.body);
    assert_eq!((false, true), named_at(&harness, HAD).await);
}

#[tokio::test]
async fn the_upgrade_asks_about_a_pseudonym_given_back_and_leaves_the_current_one() {
    if !e2e_enabled() {
        return;
    }
    for (kind, record) in [
        ("separate", HOSPITAL),
        ("separate", LABORATORY),
        ("correct-number", LABORATORY),
    ] {
        let harness = alone(record).await;
        taken_out_before(&harness, kind).await;
        assert_eq!((1, 0), upgraded(&harness).await, "the page counts it");
        let list = listed(&harness).await;
        assert_eq!((1, false), (list.total, list.rows[0].aside), "{record:?}");
        assert_eq!((true, false), named_at(&harness, HAD).await, "{record:?}");
    }
}

#[tokio::test]
async fn the_upgrade_asks_about_a_former_pseudonym_given_back_by_the_record_that_left() {
    if !e2e_enabled() {
        return;
    }
    let (harness, made) = made_while_one(HOSPITAL_FIRST).await;
    given_back(&harness, LABORATORY).await;
    taken_out_before(&harness, "separate").await;
    assert_eq!((2, 1), upgraded(&harness).await, "the page counts both");
    let list = listed(&harness).await;
    assert_eq!(2, list.total, "a steward is asked about each");
    assert_eq!((true, false), named_at(&harness, &made).await);
    assert_eq!((false, false), named_at(&harness, HAD).await, "at nobody");
}

/// Has a steward merge the patient of the second record into that of the first.
async fn steward_merges(harness: &Harness, [survivor, merged]: [&str; 2]) {
    let persons = [
        person_of(harness, survivor).await.to_string(),
        person_of(harness, merged).await.to_string(),
    ];
    let seen = preview(harness, &persons[0], &persons[1]).await;
    let done = merge(harness, &seen).await;
    assert_eq!(StatusCode::OK, done.status, "{}", done.body);
}

/// Asserts that the laboratory's record left the hospital's patient, that both have a current
/// pseudonym, and that a steward is asked whose the results are.
async fn leaves_and_is_asked_about(harness: &Harness) {
    are_two(harness).await;
    assert_ne!(
        only(harness, HOSPITAL).await,
        only(harness, LABORATORY).await,
        "each has a pseudonym of their own"
    );
    assert!(listed(harness).await.total > 0, "a steward is asked");
}

#[tokio::test]
async fn a_merge_a_steward_made_of_others_holds_no_record_whose_number_is_corrected() {
    if !e2e_enabled() {
        return;
    }
    let harness = started().await;
    hospital_as(&harness, "H-1").await;
    laboratory(&harness, "H-1").await;
    feed(&harness, (PRACTICE_DOMAIN, "P-1"), "Bea", None).await;
    steward_merges(&harness, ["H-1", "P-1"]).await;
    given_back(&harness, HOSPITAL).await;
    laboratory(&harness, "H-2").await;
    leaves_and_is_asked_about(&harness).await;
    assert_eq!(
        person_of(&harness, "H-1").await,
        person_of(&harness, "P-1").await,
        "the steward said that these two are one"
    );
}

#[tokio::test]
async fn a_merge_a_source_made_of_others_holds_no_record_whose_number_is_corrected() {
    if !e2e_enabled() {
        return;
    }
    let harness = started().await;
    hospital_as(&harness, "H-1").await;
    laboratory(&harness, "H-1").await;
    hospital_as(&harness, "H-9").await;
    assert_ne!(
        person_of(&harness, "H-1").await,
        person_of(&harness, "H-9").await,
        "two persons"
    );
    let other = json!({"identifier": {"system": HOSPITAL_DOMAIN, "value": "H-1"}});
    let replaced = json!({"active": false, "link": [{"type": "replaced-by", "other": other}]});
    fed(&harness, HOSPITAL_DOMAIN, "H-9", &replaced).await;
    let merges: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM pix.merge WHERE kind = 'source' AND reverted_at IS NULL",
    )
    .fetch_one(harness.store.pool())
    .await
    .expect("the merges");
    assert_eq!(1, merges, "the hospital merged its two numbers");
    only(&harness, HOSPITAL).await;
    laboratory(&harness, "H-2").await;
    leaves_and_is_asked_about(&harness).await;
}

#[tokio::test]
async fn a_merge_from_before_a_record_came_does_not_hold_it_when_its_number_is_corrected() {
    if !e2e_enabled() {
        return;
    }
    let harness = started().await;
    feed(&harness, (PRACTICE_DOMAIN, "P-1"), "Bea", None).await;
    hospital_as(&harness, "H-1").await;
    steward_merges(&harness, ["P-1", "H-1"]).await;
    only(&harness, HOSPITAL).await;
    laboratory(&harness, "H-1").await;
    assert_eq!(
        person_of(&harness, "H-1").await,
        person_of(&harness, "L-1").await,
        "it joined by the number alone"
    );
    laboratory(&harness, "H-2").await;
    leaves_and_is_asked_about(&harness).await;
}

#[tokio::test]
async fn a_merge_that_joined_a_record_with_the_one_whose_number_it_had_holds_it() {
    if !e2e_enabled() {
        return;
    }
    for by_source in [false, true] {
        for survivor in ["H-1", "L-1"] {
            let case = format!("by a source: {by_source}, {survivor} first");
            let harness = started().await;
            // No number says yet that the two are of one patient.
            let alone = json!({"identifier": [{"system": LABORATORY_DOMAIN, "value": "L-1"}]});
            let own = || fed(&harness, LABORATORY_DOMAIN, "L-1", &alone);
            if survivor == "L-1" {
                own().await;
                hospital_as(&harness, "H-1").await;
            } else {
                hospital_as(&harness, "H-1").await;
                own().await;
            }
            if by_source {
                // The laboratory's other record is with the hospital's by its number.
                let mut other = carrying("H-1");
                other["identifier"][0]["value"] = json!("L-9");
                fed(&harness, LABORATORY_DOMAIN, "L-9", &other).await;
                let kept = json!({"identifier": {"system": LABORATORY_DOMAIN, "value": "L-1"}});
                let replaced =
                    json!({"active": false, "link": [{"type": "replaced-by", "other": kept}]});
                fed(&harness, LABORATORY_DOMAIN, "L-9", &replaced).await;
            } else {
                let merged = if survivor == "H-1" { "L-1" } else { "H-1" };
                steward_merges(&harness, [survivor, merged]).await;
            }
            for (number, when) in [("H-1", "merged"), ("H-2", "corrected")] {
                laboratory(&harness, number).await;
                assert_eq!(
                    person_of(&harness, "H-1").await,
                    person_of(&harness, "L-1").await,
                    "{case}, {when}: somebody said that the two are one"
                );
            }
            assert_eq!(0, listed(&harness).await.total, "{case}: no question");
        }
    }
}

#[tokio::test]
async fn an_answer_does_not_hold_a_record_whose_number_is_corrected() {
    if !e2e_enabled() {
        return;
    }
    let harness = started().await;
    hospital_as(&harness, "H-1").await;
    laboratory(&harness, "H-1").await;
    only(&harness, HOSPITAL).await;
    laboratory(&harness, "H-2").await;
    let id = listed(&harness).await.rows[0].id.clone();
    let answer = answered(&harness, &id, "other").await;
    assert_eq!(StatusCode::OK, answer.status, "{}", answer.body);
    hospital_as(&harness, "H-2").await;
    assert_eq!(
        person_of(&harness, "H-2").await,
        person_of(&harness, "L-1").await,
        "the second child has both records"
    );
    laboratory(&harness, "H-3").await;
    assert_ne!(
        person_of(&harness, "H-2").await,
        person_of(&harness, "L-1").await,
        "whose results they are says nothing of whose record it is"
    );
}

/// Feeds `value` of `system` for Bea, an adult whom no number but those of `more` ties to others.
async fn bea(harness: &Harness, (system, value): (&str, &str), more: &[(&str, &str)]) {
    let identifiers: Vec<_> = [(system, value)]
        .iter()
        .chain(more)
        .map(|(system, value)| json!({"system": system, "value": value}))
        .collect();
    let said = of("1966-08-17", &["Bea"], json!({"identifier": identifiers}));
    fed(harness, system, value, &said).await;
}

#[tokio::test]
async fn a_merge_that_joined_a_record_with_a_third_holds_it_when_its_number_is_corrected() {
    if !e2e_enabled() {
        return;
    }
    let practice = (PRACTICE_DOMAIN, "P-1");
    for by_source in [false, true] {
        for [survivor, merged] in [[LABORATORY, practice], [practice, LABORATORY]] {
            let case = format!("by a source: {by_source}, {survivor:?} first");
            let harness = started().await;
            bea(&harness, survivor, &[]).await;
            bea(&harness, merged, &[]).await;
            if by_source {
                // A steward put the laboratory's other record with the practice's.
                bea(&harness, (LABORATORY_DOMAIN, "L-9"), &[]).await;
                steward_merges(&harness, ["P-1", "L-9"]).await;
                let kept = json!({"identifier": {"system": LABORATORY_DOMAIN, "value": "L-1"}});
                let replaced =
                    json!({"active": false, "link": [{"type": "replaced-by", "other": kept}]});
                fed(&harness, LABORATORY_DOMAIN, "L-9", &replaced).await;
            } else {
                steward_merges(&harness, [survivor.1, merged.1]).await;
            }
            bea(&harness, HOSPITAL, &[(BSN_SYSTEM, bsn(0).expose())]).await;
            for (number, person, when) in [("H-1", 0, "stated"), ("H-2", 1, "corrected")] {
                let national = bsn(person);
                let numbers = [(HOSPITAL_DOMAIN, number), (BSN_SYSTEM, national.expose())];
                bea(&harness, LABORATORY, &numbers).await;
                let laboratory = person_of(&harness, "L-1").await;
                for other in ["P-1", "H-1"] {
                    assert_eq!(
                        laboratory,
                        person_of(&harness, other).await,
                        "{case}, {when}: {other} is beside L-1"
                    );
                }
            }
        }
    }
}
