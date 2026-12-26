// SPDX-FileCopyrightText: Cadasto B.V.
// SPDX-License-Identifier: BUSL-1.1

//! Two unnamed children of one birth (#1297), over PostgreSQL 19.
//!
//! Behind `FERROPIX_E2E`: two girls who are both called "Baby girl" agree on
//! every field the matcher compares, and their birth order keeps them two, on a
//! shared number, on a score with `auto_link` on and in ITI-119; a record that
//! does not say which child it is about joins none of them; a steward may still
//! link them; and two who were joined before are listed. Every name, date and
//! identifier is synthetic.

use ferropix_operator_api::patient::Grade;
use ferropix_server::store::unconfirmed::unconfirmed;
use ferropix_testkit::containers::e2e_enabled;
use ferropix_testkit::synthetic::{HOSPITAL_DOMAIN, LABORATORY_DOMAIN, PRACTICE_DOMAIN};
use fhir_types::codec::Value as Document;
use http::StatusCode;
use uuid::Uuid;

use super::decisions::{body, candidate, decide, fed, queue};
use super::pixm::{Harness, synthetic_seeds};
use super::{BSN_SYSTEM, bsn};

/// Feeds a girl called "Baby girl" as `value` of `system`, stating `birth` of a
/// multiple birth and carrying the synthetic number when `numbered`.
async fn newborn(harness: &Harness, (system, value): (&str, &str), birth: &str, numbered: bool) {
    let number = if numbered {
        format!(
            r#",{{"system":"{BSN_SYSTEM}","value":"{}"}}"#,
            bsn(0).expose()
        )
    } else {
        String::new()
    };
    let birth = if birth.is_empty() {
        String::new()
    } else {
        format!(",{birth}")
    };
    let patient: Document = serde_json::from_str(&format!(
        r#"{{"resourceType":"Patient","identifier":[{{"system":"{system}","value":"{value}"}}{number}],"name":[{{"use":"temp","family":"Wolderink","given":["Baby girl"]}}],"gender":"female","birthDate":"2026-10-25","address":[{{"line":["Kade 1"],"city":"Voorbeeld","postalCode":"1234 AB"}}],"telecom":[{{"system":"phone","value":"0201234567"}}]{birth}}}"#
    ))
    .expect("a patient");
    fed(harness, system, value, &patient).await;
}

/// The hospital's, the laboratory's and the practice's record.
const FIRST: (&str, &str) = (HOSPITAL_DOMAIN, "H-1");
const SECOND: (&str, &str) = (LABORATORY_DOMAIN, "L-1");
const THIRD: (&str, &str) = (PRACTICE_DOMAIN, "P-1");

/// The order of birth `order`.
fn born(order: u8) -> String {
    format!(r#""multipleBirthInteger":{order}"#)
}

/// The person the open link of the record of `value` names.
async fn person_of(harness: &Harness, value: &str) -> Uuid {
    sqlx::query_scalar(
        "SELECT l.person_id FROM pix.link l
         JOIN pix.source_record r ON r.id = l.record_id
         WHERE upper_inf(l.valid) AND r.identifier_value = $1",
    )
    .bind(value)
    .fetch_one(harness.store.pool())
    .await
    .expect("the record's person")
}

/// Starts a server with `auto_link` as given.
async fn started(auto_link: bool) -> Harness {
    Harness::start_with(synthetic_seeds(), |settings| {
        settings.matching.auto_link = auto_link;
    })
    .await
}

#[tokio::test]
async fn two_girls_of_one_birth_stay_two_on_a_number_and_on_a_score() {
    if !e2e_enabled() {
        return;
    }
    for (auto_link, numbered) in [(false, true), (true, false), (true, true)] {
        let harness = started(auto_link).await;
        newborn(&harness, FIRST, &born(1), numbered).await;
        newborn(&harness, SECOND, &born(2), numbered).await;
        assert_ne!(
            person_of(&harness, "H-1").await,
            person_of(&harness, "L-1").await,
            "auto_link {auto_link}, a shared number {numbered}"
        );
        let queued = queue(&harness, "").await;
        assert_eq!(1, queued.total, "the pair waits for a person");
        let read = candidate(&harness, &queued.rows[0].id).await;
        assert_eq!(vec!["birth_order"], read.evidence.conflicts);
        assert_eq!(Grade::Possible, read.evidence.grade);
    }
}

#[tokio::test]
async fn a_record_that_fits_both_children_joins_neither() {
    if !e2e_enabled() {
        return;
    }
    for (auto_link, numbered) in [(false, true), (true, false)] {
        let harness = started(auto_link).await;
        newborn(&harness, FIRST, &born(1), numbered).await;
        newborn(&harness, SECOND, &born(2), numbered).await;
        newborn(&harness, THIRD, "", numbered).await;
        let persons = [
            person_of(&harness, "H-1").await,
            person_of(&harness, "L-1").await,
            person_of(&harness, "P-1").await,
        ];
        assert!(
            persons[0] != persons[1] && persons[1] != persons[2] && persons[0] != persons[2],
            "auto_link {auto_link}: {persons:?}"
        );
        assert_eq!(
            3,
            queue(&harness, "").await.total,
            "each pair waits for a person"
        );
    }
}

#[tokio::test]
async fn a_record_that_says_nothing_of_the_birth_waits_beside_a_twin_on_a_number() {
    waits_beside_a_twin(false, true).await;
}

#[tokio::test]
async fn a_record_that_says_nothing_of_the_birth_waits_beside_a_twin_on_a_score() {
    waits_beside_a_twin(true, false).await;
}

#[tokio::test]
async fn a_record_that_says_nothing_of_the_birth_waits_beside_a_twin_for_a_steward() {
    waits_beside_a_twin(false, false).await;
}

/// Two records of one birth of which one or both state no order, linked by
/// themselves or not and with a shared number or not, stay two and wait.
async fn waits_beside_a_twin(auto_link: bool, numbered: bool) {
    if !e2e_enabled() {
        return;
    }
    let several = String::from(r#""multipleBirthBoolean":true"#);
    for (first, second) in [
        (born(1), String::new()),
        (String::new(), born(2)),
        (born(2), several.clone()),
        (several.clone(), several.clone()),
    ] {
        let harness = started(auto_link).await;
        newborn(&harness, FIRST, &first, numbered).await;
        newborn(&harness, SECOND, &second, numbered).await;
        let case = format!("auto_link {auto_link}, a number {numbered}: {first} {second}");
        assert_ne!(
            person_of(&harness, "H-1").await,
            person_of(&harness, "L-1").await,
            "{case}"
        );
        let queued = queue(&harness, "").await;
        assert_eq!(1, queued.total, "{case}");
        let read = candidate(&harness, &queued.rows[0].id).await;
        assert_eq!(
            vec!["birth_order_unsaid"],
            read.evidence.conflicts,
            "{case}"
        );
    }
}

#[tokio::test]
async fn what_a_steward_linked_to_a_twin_brings_no_other_record_in() {
    if !e2e_enabled() {
        return;
    }
    let harness = started(false).await;
    newborn(&harness, FIRST, &born(1), true).await;
    newborn(&harness, SECOND, "", true).await;
    let queued = queue(&harness, "").await;
    let read = candidate(&harness, &queued.rows[0].id).await;
    let answer = decide(&harness, &read.id, &body("link", &read, "")).await;
    assert_eq!(StatusCode::OK, answer.status, "{}", answer.body);
    // It agrees with the laboratory's record in all, and that person is a twin.
    newborn(&harness, THIRD, "", true).await;
    let twin = person_of(&harness, "H-1").await;
    assert_eq!(twin, person_of(&harness, "L-1").await);
    assert_ne!(twin, person_of(&harness, "P-1").await);
}

#[tokio::test]
async fn a_second_record_of_one_child_joins_that_child() {
    if !e2e_enabled() {
        return;
    }
    let harness = started(false).await;
    newborn(&harness, FIRST, &born(1), true).await;
    newborn(&harness, SECOND, &born(2), true).await;
    newborn(&harness, THIRD, &born(2), true).await;
    assert_eq!(
        person_of(&harness, "L-1").await,
        person_of(&harness, "P-1").await
    );
    assert_ne!(
        person_of(&harness, "H-1").await,
        person_of(&harness, "P-1").await
    );
}

#[tokio::test]
async fn a_corrected_order_is_compared_again() {
    if !e2e_enabled() {
        return;
    }
    let harness = started(false).await;
    newborn(&harness, FIRST, &born(1), true).await;
    newborn(&harness, SECOND, &born(2), true).await;
    newborn(&harness, SECOND, &born(1), true).await;
    assert_eq!(
        person_of(&harness, "H-1").await,
        person_of(&harness, "L-1").await,
        "the source corrected a typing mistake"
    );
}

#[tokio::test]
async fn a_steward_may_link_two_orders_and_the_list_then_leaves_them_out() {
    if !e2e_enabled() {
        return;
    }
    let harness = started(false).await;
    newborn(&harness, FIRST, &born(1), true).await;
    newborn(&harness, SECOND, &born(2), true).await;
    let queued = queue(&harness, "").await;
    let read = candidate(&harness, &queued.rows[0].id).await;
    let answer = decide(&harness, &read.id, &body("link", &read, "")).await;
    assert_eq!(StatusCode::OK, answer.status, "{}", answer.body);
    assert_eq!(
        person_of(&harness, "H-1").await,
        person_of(&harness, "L-1").await
    );
    assert!(
        unconfirmed(&harness.store)
            .await
            .expect("the list reads")
            .is_empty(),
        "a person decided"
    );
}

#[tokio::test]
async fn two_children_joined_before_their_order_was_known_are_listed() {
    if !e2e_enabled() {
        return;
    }
    for (auto_link, numbered) in [(false, true), (true, false)] {
        let harness = started(auto_link).await;
        // Neither states an order, as a release that did not compare it saw them.
        newborn(&harness, FIRST, "", numbered).await;
        newborn(&harness, SECOND, "", numbered).await;
        let person = person_of(&harness, "H-1").await;
        assert_eq!(person, person_of(&harness, "L-1").await, "they are joined");
        newborn(&harness, FIRST, &born(1), numbered).await;
        newborn(&harness, SECOND, &born(2), numbered).await;
        assert_eq!(
            person,
            person_of(&harness, "L-1").await,
            "nothing is undone by itself"
        );
        let listed = unconfirmed(&harness.store).await.expect("the list reads");
        assert_eq!(
            vec![person],
            listed.iter().map(|one| one.person).collect::<Vec<_>>(),
            "auto_link {auto_link}"
        );
    }
}
