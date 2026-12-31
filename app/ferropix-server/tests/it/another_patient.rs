// SPDX-FileCopyrightText: Cadasto B.V.
// SPDX-License-Identifier: BUSL-1.1

//! How often a message is taken for another patient's than the one who has its number
//! (#1374), over the testkit's labelled pairs of one patient and over its persons, each
//! beside every other one. The testkit's persons state no sex and draw their names from
//! two short lists, so these counts say how the rule treats each kind of change, not how
//! often a hospital meets it. No specification governs the rule: our own design.

use ferropix_server::matching::features::{Another, Born, changed, encode};
use ferropix_testkit::duplicates::{Variation, true_pairs};

use crate::blocking_recall::subject;

/// The persons the test draws, and the pairs of each variation.
const PERSONS: u16 = 200;

/// Whether the record `held` is taken for another patient's than `fed`.
fn another(held: &str, fed: &str) -> bool {
    let held = encode(&subject(held)).unwrap();
    changed(&held, &subject(fed), None).unwrap().another != Another::No
}

#[test]
fn only_another_given_name_with_another_birth_date_is_taken_for_another_patient() {
    let pairs = true_pairs(PERSONS);
    assert_eq!(3200, pairs.len());
    for pair in &pairs {
        for (held, fed) in [(&pair.first, &pair.second), (&pair.second, &pair.first)] {
            // One of the two alone is a correction (#1427).
            let both = pair.variation == Variation::BirthMonthMistypedGivenOther;
            assert_eq!(both, another(held, fed), "{:?}", pair.variation);
        }
    }
}

#[test]
fn two_persons_are_told_apart_unless_they_share_a_given_name_or_a_birth_date() {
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
    assert_eq!((200, 34_944), (persons.len(), told), "of 39,800 pairs");
}

#[test]
fn an_initial_and_too_little_tell_no_two_apart_and_a_second_name_in_common_does() {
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
    assert!(another(
        &held,
        &patient(r#","given":["Elin"]"#, "1958-04-13")
    ));
    for (given, born) in [
        (r#","given":["A."]"#, "1985-03-14"),
        (r#","given":["Ada"]"#, "1985-03-14"),
        (r#","given":["A.","C."]"#, "1985-03-14"),
        ("", "1985-03-14"),
        (r#","given":["Elin"]"#, "1958-03-14"),
        (r#","given":["Elin"]"#, "1958-03"),
        (r#","given":["Elin"]"#, "1958"),
    ] {
        assert!(!another(&held, &patient(given, born)), "{given} {born}");
    }
    for given in [
        r#","given":["Cato"]"#,
        r#","given":["Cato","Ada"]"#,
        r#","given":["Elin","A."]"#,
        r#","given":["Elin","Ada"]"#,
    ] {
        assert!(another(&held, &patient(given, "1985-03-14")), "{given}");
        assert!(!another(&held, &patient(given, "1958-03-14")), "{given}");
    }
    let undated = r#"{"resourceType":"Patient","name":[{"given":["Elin"]}]}"#;
    assert!(!another(&held, undated));
}

#[test]
fn a_change_of_the_first_given_name_or_of_the_birth_year_is_named() {
    let patient =
        |names: &str, born: &str| format!(r#"{{"resourceType":"Patient","name":[{names}]{born}}}"#);
    let name = |given: &str| format!(r#"{{"family":"Proefsma","given":[{given}]}}"#);
    let born = r#","birthDate":"1958-03-14""#;
    let ada = name(r#""Ada","Cato""#);
    let held = encode(&subject(&patient(&ada, born))).unwrap();
    let elin = name(r#""Elin""#);
    let unnamed = r#"{"family":"Proefsma"}"#.to_owned();
    let listed = format!("{elin},{ada}");
    for (names, birth, given, born) in [
        (&ada, born, false, false),
        (&name(r#""Ada""#), born, false, false),
        (&listed, born, false, false),
        (&ada, r#","birthDate":"1958-04-13""#, false, false),
        (&elin, born, true, false),
        (&name(r#""A.""#), born, true, false),
        (&name(r#""Cato""#), born, true, false),
        (&unnamed, born, true, false),
        (&ada, r#","birthDate":"1985-03-14""#, false, true),
        (&ada, "", false, true),
        (&elin, r#","birthDate":"1985-03-14""#, true, true),
        (&elin, r#","birthDate":"1958-04-13""#, true, true),
    ] {
        let changed = changed(&held, &subject(&patient(names, birth)), None).unwrap();
        assert_eq!(
            (given, born),
            (changed.given, changed.born != Born::Kept),
            "{names} {birth}"
        );
    }
    let nothing = encode(&subject(&patient(&unnamed, ""))).unwrap();
    let first = changed(&nothing, &subject(&patient(&ada, born)), None).unwrap();
    assert!(!first.any(), "what was not known before is no change");
}

#[test]
fn initials_written_together_count_by_the_first_one() {
    let patient = |given: &str, born: &str| {
        format!(
            r#"{{"resourceType":"Patient","name":[{{"family":"Proefsma","given":[{given}]}}],"birthDate":"{born}"}}"#
        )
    };
    for (one, other, apart) in [
        (r#""J.M.""#, r#""Johannes""#, false),
        (r#""J.M.""#, r#""Johannes","Maria""#, false),
        (r#""J. M.""#, r#""J.""#, false),
        (r#""J.M.""#, r#""Pieter""#, true),
        (r#""J.M.""#, r#""Maria""#, true),
        (r#""J.M.""#, r#""P.M.""#, true),
        (r#""Jan Willem""#, r#""Johannes""#, true),
    ] {
        for (held, fed) in [(one, other), (other, one)] {
            let (held, fed) = (patient(held, "1958-03-14"), patient(fed, "1985-03-14"));
            assert_eq!(apart, another(&held, &fed), "{one} {other}");
        }
    }
}
