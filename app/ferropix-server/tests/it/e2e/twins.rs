// SPDX-FileCopyrightText: Cadasto B.V.
// SPDX-License-Identifier: BUSL-1.1

//! Two unnamed children of one birth (#1297), over PostgreSQL 19.
//!
//! Behind `FERROPIX_E2E`: two girls who are both called "Baby girl" agree on
//! every field the matcher compares, and their birth order keeps them two, on a
//! shared number, on a score with `auto_link` on and in ITI-119; a record that
//! does not say which child it is about joins none of them; a steward may still
//! link them; and two who were joined before are listed. Two records that do not
//! both say which child they are about never grade `certain` (#1305), nor does a
//! person of whom another record tells of a multiple birth (#1308). Every name,
//! date and identifier is synthetic.

use ferropix_operator_api::patient::Grade;
use ferropix_server::store::unconfirmed::unconfirmed;
use ferropix_testkit::containers::e2e_enabled;
use ferropix_testkit::synthetic::{HOSPITAL_DOMAIN, LABORATORY_DOMAIN, PRACTICE_DOMAIN};
use fhir_types::codec::Value as Document;
use http::StatusCode;
use uuid::Uuid;

use super::decisions::{body, candidate, decide, fed, queue};
use super::match_identifiers::{graded, grades, matched};
use super::pixm::{Harness, synthetic_seeds};
use super::{BSN_SYSTEM, bsn};

/// A girl called "Baby girl", `value` of `system`, stating `birth` of a multiple
/// birth and carrying the synthetic number when `numbered`.
fn girl((system, value): (&str, &str), birth: &str, numbered: bool) -> String {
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
    format!(
        r#"{{"resourceType":"Patient","identifier":[{{"system":"{system}","value":"{value}"}}{number}],"name":[{{"use":"temp","family":"Wolderink","given":["Baby girl"]}}],"gender":"female","birthDate":"2026-10-25","address":[{{"line":["Kade 1"],"city":"Voorbeeld","postalCode":"1234 AB"}}],"telecom":[{{"system":"phone","value":"0201234567"}}]{birth}}}"#
    )
}

/// Feeds the [`girl`] of the same `value`, `birth` and `numbered`.
async fn newborn(harness: &Harness, (system, value): (&str, &str), birth: &str, numbered: bool) {
    let patient: Document =
        serde_json::from_str(&girl((system, value), birth, numbered)).expect("a patient");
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
        // Both state one order, as when the second was typed for the first.
        newborn(&harness, FIRST, &born(1), numbered).await;
        newborn(&harness, SECOND, &born(1), numbered).await;
        let person = person_of(&harness, "H-1").await;
        assert_eq!(person, person_of(&harness, "L-1").await, "they are joined");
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

/// Feeds a record that states `first` and one that states `second`, and asserts
/// that the pair waits, graded `grade` with `conflicts`.
async fn waits_graded(
    (auto_link, numbered): (bool, bool),
    (first, second): (&str, &str),
    grade: Grade,
    conflicts: &[&str],
) {
    let harness = started(auto_link).await;
    newborn(&harness, FIRST, first, numbered).await;
    newborn(&harness, SECOND, second, numbered).await;
    let case = format!("auto_link {auto_link}, a number {numbered}: {first} {second}");
    let queued = queue(&harness, "").await;
    assert_eq!(1, queued.total, "{case}");
    let read = candidate(&harness, &queued.rows[0].id).await;
    assert_eq!(grade, read.grade, "{case}");
    assert_eq!(grade, read.evidence.grade, "{case}");
    assert_eq!(conflicts, read.evidence.conflicts, "{case}");
}

#[tokio::test]
async fn one_order_unsaid_waits_as_probable_on_a_number() {
    if !e2e_enabled() {
        return;
    }
    let unsaid = &["birth_order_unsaid"];
    waits_graded((false, true), (&born(1), ""), Grade::Probable, unsaid).await;
    waits_graded((false, true), ("", &born(1)), Grade::Probable, unsaid).await;
}

#[tokio::test]
async fn one_order_unsaid_waits_as_probable_on_a_score() {
    if !e2e_enabled() {
        return;
    }
    let unsaid = &["birth_order_unsaid"];
    waits_graded((true, false), (&born(1), ""), Grade::Probable, unsaid).await;
    waits_graded((true, false), ("", &born(1)), Grade::Probable, unsaid).await;
}

#[tokio::test]
async fn one_order_on_both_records_grades_certain_and_none_on_either_does_not() {
    if !e2e_enabled() {
        return;
    }
    waits_graded((false, false), (&born(2), &born(2)), Grade::Certain, &[]).await;
    waits_graded((false, false), ("", ""), Grade::Probable, &["unnamed"]).await;
}

/// The grades ITI-119 answers a girl who states `birth`, of the certain matches
/// alone when `certain`.
async fn answered(harness: &Harness, birth: &str, certain: bool) -> Vec<String> {
    let asked = serde_json::from_str(&girl(SECOND, birth, false)).expect("a patient");
    let found = graded(&matched(harness, &asked, certain).await);
    grades(&found).into_iter().map(str::to_owned).collect()
}

#[tokio::test]
async fn a_match_on_a_record_with_an_order_is_certain_only_for_that_order() {
    if !e2e_enabled() {
        return;
    }
    let harness = started(false).await;
    newborn(&harness, FIRST, &born(1), false).await;
    let several = r#""multipleBirthBoolean":true"#;
    for (birth, grade) in [
        (born(1), "certain"),
        (String::new(), "probable"),
        (several.to_owned(), "probable"),
        (born(2), "possible"),
    ] {
        assert_eq!(
            vec![grade],
            answered(&harness, &birth, false).await,
            "{birth}"
        );
    }
    assert!(
        answered(&harness, "", true).await.is_empty(),
        "a consumer that acts on a certain match alone gets none"
    );
}

#[tokio::test]
async fn a_match_on_a_newborn_with_no_order_and_no_name_is_never_certain() {
    if !e2e_enabled() {
        return;
    }
    let harness = started(false).await;
    newborn(&harness, FIRST, "", false).await;
    for birth in ["", &born(1)] {
        assert_eq!(vec!["probable"], answered(&harness, birth, false).await);
        assert_eq!(Vec::<String>::new(), answered(&harness, birth, true).await);
    }
}

/// Starts a server with one person of two records a steward linked: the
/// hospital's states `birth`, the laboratory's says nothing of it.
async fn linked_to_a_silent_record(birth: &str) -> Harness {
    let harness = started(false).await;
    newborn(&harness, FIRST, birth, false).await;
    newborn(&harness, SECOND, "", false).await;
    let queued = queue(&harness, "").await;
    let read = candidate(&harness, &queued.rows[0].id).await;
    let answer = decide(&harness, &read.id, &body("link", &read, "")).await;
    assert_eq!(StatusCode::OK, answer.status, "{}", answer.body);
    assert_eq!(
        person_of(&harness, "H-1").await,
        person_of(&harness, "L-1").await
    );
    harness
}

/// Asserts the grade ITI-119 answers for each input, by what it states.
async fn assert_answered(harness: &Harness, cases: [(String, &str); 4]) {
    for (birth, grade) in cases {
        assert_eq!(
            vec![grade],
            answered(harness, &birth, false).await,
            "{birth}"
        );
        let certain = answered(harness, &birth, true).await;
        assert_eq!(grade == "certain", !certain.is_empty(), "{birth}");
    }
}

/// What a record says that tells only that there was a multiple birth.
const SEVERAL: &str = r#""multipleBirthBoolean":true"#;

#[tokio::test]
async fn a_match_compares_the_order_with_every_record_of_the_person() {
    if !e2e_enabled() {
        return;
    }
    let harness = linked_to_a_silent_record(&born(2)).await;
    let cases = [
        (born(2), "certain"),
        (String::new(), "probable"),
        (SEVERAL.to_owned(), "probable"),
        (born(1), "possible"),
    ];
    assert_answered(&harness, cases).await;
}

#[tokio::test]
async fn a_person_only_said_to_be_one_of_several_is_never_a_certain_match() {
    if !e2e_enabled() {
        return;
    }
    let harness = linked_to_a_silent_record(SEVERAL).await;
    let cases = [
        (born(2), "probable"),
        (String::new(), "probable"),
        (SEVERAL.to_owned(), "probable"),
        (r#""multipleBirthBoolean":false"#.to_owned(), "possible"),
    ];
    assert_answered(&harness, cases).await;
}

#[tokio::test]
async fn an_order_on_a_record_the_input_shares_no_key_with_counts_too() {
    if !e2e_enabled() {
        return;
    }
    let harness = linked_to_a_silent_record(&born(2)).await;
    let renamed = girl(FIRST, &born(2), false)
        .replace("Wolderink", "Kapsenberg")
        .replace("1234 AB", "9876 XY");
    let renamed: Document = serde_json::from_str(&renamed).expect("a patient");
    fed(&harness, FIRST.0, FIRST.1, &renamed).await;
    assert_eq!(
        person_of(&harness, "H-1").await,
        person_of(&harness, "L-1").await,
        "a revision leaves the steward's link"
    );
    let cases = [
        (born(2), "probable"),
        (String::new(), "probable"),
        (SEVERAL.to_owned(), "probable"),
        (born(1), "possible"),
    ];
    assert_answered(&harness, cases).await;
}

#[tokio::test]
async fn a_person_of_no_multiple_birth_stays_a_certain_match() {
    if !e2e_enabled() {
        return;
    }
    for first in ["", r#""multipleBirthBoolean":false"#] {
        let harness = started(true).await;
        // A newborn without a name is never one alone, so this one has grown and has one.
        let grown = |record, birth| {
            let text = girl(record, birth, false)
                .replace(r#""use":"temp","#, "")
                .replace("Baby girl", "Sanne")
                .replace("2026-10-25", "1966-08-17");
            serde_json::from_str::<Document>(&text).expect("a patient")
        };
        fed(&harness, FIRST.0, FIRST.1, &grown(FIRST, first)).await;
        fed(&harness, SECOND.0, SECOND.1, &grown(SECOND, "")).await;
        assert_eq!(
            person_of(&harness, "H-1").await,
            person_of(&harness, "L-1").await,
            "they are joined: {first}"
        );
        let text = serde_json::to_string(&grown(SECOND, "")).expect("a patient");
        let asked = serde_json::from_str(&text).expect("a patient");
        let found = graded(&matched(&harness, &asked, true).await);
        assert_eq!(vec!["certain"], grades(&found), "{first}");
    }
}
