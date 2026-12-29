// SPDX-FileCopyrightText: Cadasto B.V.
// SPDX-License-Identifier: BUSL-1.1

//! How often a message is taken for another patient's than the one who has its number
//! (#1374), over the testkit's labelled pairs of one patient and over its persons, each
//! beside every other one. The testkit's persons state no sex and draw their names from
//! two short lists, so these counts say how the rule treats each kind of change, not how
//! often a hospital meets it. No specification governs the rule: our own design.

use ferropix_server::matching::features::{another_patient, encode};
use ferropix_testkit::duplicates::{Variation, true_pairs};

use crate::blocking_recall::subject;

/// The persons the test draws, and the pairs of each variation.
const PERSONS: u16 = 200;

/// Whether the record `held` is taken for another patient's than `fed`.
fn another(held: &str, fed: &str) -> bool {
    let held = encode(&subject(held)).unwrap();
    another_patient(&held, &subject(fed)).unwrap()
}

#[test]
fn no_labelled_change_of_one_patient_is_taken_for_another() {
    let pairs = true_pairs(PERSONS);
    assert_eq!(3200, pairs.len());
    for pair in &pairs {
        for (held, fed) in [(&pair.first, &pair.second), (&pair.second, &pair.first)] {
            assert!(!another(held, fed), "{:?}", pair.variation);
        }
    }
}

#[test]
fn two_persons_are_told_apart_unless_they_share_a_given_name_or_a_birth_year() {
    let persons: Vec<String> = true_pairs(PERSONS)
        .into_iter()
        .filter(|pair| pair.variation == Variation::Copy)
        .map(|pair| pair.first)
        .collect();
    let mut told = 0;
    for (at, held) in persons.iter().enumerate() {
        for (other, fed) in persons.iter().enumerate() {
            told += u32::from(at != other && another(held, fed));
        }
    }
    assert_eq!((200, 34_632), (persons.len(), told), "of 39,800 pairs");
}

#[test]
fn an_initial_a_second_name_and_too_little_tell_no_two_apart() {
    let patient = |given: &str, born: &str| {
        format!(
            r#"{{"resourceType":"Patient","name":[{{"family":"Proefsma"{given}}}],"birthDate":"{born}"}}"#
        )
    };
    let held = patient(r#","given":["Ada","Cato"]"#, "1958-03-14");
    assert!(another(
        &held,
        &patient(r#","given":["Elin"]"#, "1985-03-14")
    ));
    for (given, born) in [
        (r#","given":["A."]"#, "1985-03-14"),
        (r#","given":["Cato"]"#, "1985-03-14"),
        ("", "1985-03-14"),
        (r#","given":["Elin"]"#, "1958-04-13"),
    ] {
        assert!(!another(&held, &patient(given, born)), "{given} {born}");
    }
    let undated = r#"{"resourceType":"Patient","name":[{"given":["Elin"]}]}"#;
    assert!(!another(&held, undated));
}
