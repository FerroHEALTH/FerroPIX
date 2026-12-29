// SPDX-FileCopyrightText: Cadasto B.V.
// SPDX-License-Identifier: BUSL-1.1

//! A value of an ITI-8 message that is not read (#1339, #1347, #1350): what was known
//! stays, its sender is told, the field beside it is judged by itself, and a birth order
//! or a sex that is not read is not taken for none.
//!
//! HL7 v2.5.1 §3.4.2.8 codes PID-8 by table 0001, §3.4.2.24 and §3.4.2.30 code PID-24
//! and PID-30 by table 0136, and §3.4.2.25 has PID-25 a number. HL7 v2.4 §2.7: "If the
//! null value is sent, the old value should be changed to null."
use ferropix_server::hl7v2::cursor::Cursors;
use ferropix_testkit::containers::e2e_enabled;
use ferropix_testkit::synthetic::{HOSPITAL_DOMAIN, LABORATORY_DOMAIN};
use serde_json::{Value, json};

use super::super::decisions::queue;
use super::super::unread::yesterday;
use super::changes::{DIED, DIED_FHIR, Fields, accepted, held, hospital, told};
use super::{V2, bsn_cx, code, errors, pdq_query, segments};

/// The null value, which deletes.
const NULL: &str = "\"\"";

/// Sends `message`, whose `AA` names each PID field and code of `named` and no other.
async fn warned(v2: &V2, message: &str, named: &[(usize, &str)]) {
    let answer = v2.send(message).await;
    assert_eq!(code(&answer), "AA", "{answer}");
    let named: Vec<(String, String)> = named
        .iter()
        .map(|(field, code)| (format!("PID^1^{field}"), (*code).to_owned()))
        .collect();
    assert_eq!(named, errors(&answer), "{answer}");
}

/// The hospital's A08 `control` of the day `day` of December with `fields`.
fn revised(control: &str, day: u8, fields: Fields<'_>) -> String {
    told("A08", control, &format!("202612{day}100000"), 0, fields)
}

#[tokio::test]
async fn a_value_that_is_not_read_is_told_and_keeps_what_was_known() {
    if !e2e_enabled() {
        return;
    }
    let v2 = Box::pin(V2::start(Cursors::default())).await;
    let whole = &[(8, "F"), (25, "2"), (30, "Y")];
    accepted(&v2, &told("A01", "U-1", "20261220100000", 0, whole)).await;
    for (position, sent, control, error) in [
        (30, "J", "U-2", "103"),
        (24, "J", "U-3", "103"),
        (8, "VROUW", "U-4", "103"),
        (25, "second", "U-5", "102"),
        (25, "0", "U-6", "102"),
    ] {
        let message = revised(control, 21, &[(position, sent)]);
        warned(&v2, &message, &[(position, error)]).await;
        let after = hospital(&v2).await;
        assert_eq!(true, after["deceasedBoolean"], "PID-{position}: {after}");
        // An order that is not read may correct the one before it, so that one goes.
        let order = if position == 25 {
            &json!(null)
        } else {
            &json!(2)
        };
        assert_eq!(
            order, &after["multipleBirthInteger"],
            "PID-{position}: {after}"
        );
        if position == 25 {
            assert_eq!(
                true, after["multipleBirthBoolean"],
                "one of several: {after}"
            );
        }
        assert_eq!("female", after["gender"], "PID-{position}: {after}");
    }
    let last = v2
        .send(&revised("U-7", 21, &[(25, "second"), (8, "VROUW")]))
        .await;
    for value in ["second", "VROUW"] {
        assert!(!last.contains(value), "no value is told: {last}");
    }
}

#[tokio::test]
async fn a_null_value_deletes_beside_a_code_that_is_not_read() {
    if !e2e_enabled() {
        return;
    }
    let v2 = Box::pin(V2::start(Cursors::default())).await;
    let whole = &[(25, "2"), (29, DIED)];
    accepted(&v2, &told("A01", "D-1", "20261220100000", 0, whole)).await;
    assert_eq!(DIED_FHIR, hospital(&v2).await["deceasedDateTime"]);
    let time = revised("D-2", 21, &[(29, NULL), (30, "J")]);
    warned(&v2, &time, &[(30, "103")]).await;
    let after = hospital(&v2).await;
    assert!(
        after["deceasedDateTime"].is_null(),
        "the time goes: {after}"
    );
    assert_eq!(true, after["deceasedBoolean"], "the death stays: {after}");
    assert_eq!(2, after["multipleBirthInteger"], "{after}");
    let order = revised("D-3", 22, &[(25, NULL), (24, "J")]);
    warned(&v2, &order, &[(24, "103")]).await;
    let after = hospital(&v2).await;
    assert!(
        after["multipleBirthInteger"].is_null(),
        "the order goes: {after}"
    );
    assert_eq!(
        true, after["multipleBirthBoolean"],
        "one of several: {after}"
    );
}

#[tokio::test]
async fn a_multiple_birth_is_read_beside_an_order_that_is_not() {
    if !e2e_enabled() {
        return;
    }
    let v2 = Box::pin(V2::start(Cursors::default())).await;
    let several = told("A01", "M-1", "20261220100000", 0, &[(24, "Y"), (25, "A")]);
    warned(&v2, &several, &[(25, "102")]).await;
    assert_eq!(true, hospital(&v2).await["multipleBirthBoolean"]);
    accepted(&v2, &revised("M-2", 21, &[(25, "2")])).await;
    let again = revised("M-3", 22, &[(24, "Y"), (25, "B")]);
    warned(&v2, &again, &[(25, "102")]).await;
    let after = hospital(&v2).await;
    assert!(after["multipleBirthInteger"].is_null(), "in doubt: {after}");
    assert_eq!(true, after["multipleBirthBoolean"], "{after}");
    let single = revised("M-4", 23, &[(24, "N"), (25, "-")]);
    warned(&v2, &single, &[(25, "102")]).await;
    let after = hospital(&v2).await;
    assert_eq!(false, after["multipleBirthBoolean"], "{after}");
    assert!(after["multipleBirthInteger"].is_null(), "{after}");
}

/// The persons the open links name, each once.
async fn persons(v2: &V2) -> i64 {
    sqlx::query_scalar("SELECT count(DISTINCT person_id) FROM pix.link WHERE upper_inf(valid)")
        .fetch_one(v2.pix.store.pool())
        .await
        .expect("the persons count")
}

#[tokio::test]
async fn two_unnamed_girls_of_one_birth_whose_orders_are_not_read_stay_two() {
    if !e2e_enabled() {
        return;
    }
    let v2 = Box::pin(V2::start(Cursors::default())).await;
    let number = bsn_cx(0);
    let day = yesterday().replace('-', "");
    let girl = |own: &str, control: &str, order: &str| {
        let numbers = format!("{own}~{number}");
        let fields = &[
            (3, numbers.as_str()),
            (5, "Wolderink^Baby girl^^^^^L"),
            (7, day.as_str()),
            (8, "F"),
            (24, "Y"),
            (25, order),
        ];
        told("A01", control, "20261220100000", 0, fields)
    };
    let first = girl("H-1^^^HOSP", "T-1", "A");
    warned(&v2, &first, &[(25, "102")]).await;
    let second = girl("L-1^^^LAB", "T-2", "B").replace("|ADT|EAST|", "|LIS|WEST|");
    warned(&v2, &second, &[(25, "102")]).await;
    assert_eq!(2, persons(&v2).await, "a shared number joins no twins");
    assert_eq!(1, queue(&v2.pix, "").await.total, "the pair waits");
}

/// The message `control` about the unnamed child `own`, born yesterday, under the one
/// number typed for both children of its birth, with `fields`.
fn child(own: &str, control: &str, fields: Fields<'_>) -> String {
    let (numbers, day) = (format!("{own}~{}", bsn_cx(0)), yesterday().replace('-', ""));
    let known = [
        (3, numbers.as_str()),
        (5, "Wolderink^Baby^^^^^L"),
        (7, day.as_str()),
    ];
    let fields: Vec<(usize, &str)> = known.iter().chain(fields).copied().collect();
    let text = told("A01", control, "20261220100000", 0, &fields);
    if own.starts_with('L') {
        text.replace("|ADT|EAST|", "|LIS|WEST|")
    } else {
        text
    }
}

/// Asserts that two unnamed children of one birth stay two of whom the hospital's
/// states `said`, which `named` says is not read, and the laboratory's `other`.
async fn twins_stay_two(said: Fields<'_>, named: &[(usize, &str)], other: Fields<'_>) {
    let v2 = Box::pin(V2::start(Cursors::default())).await;
    warned(&v2, &child("H-1^^^HOSP", "N-1", said), named).await;
    accepted(&v2, &child("L-1^^^LAB", "N-2", other)).await;
    assert_eq!(2, persons(&v2).await, "{said:?} beside {other:?}");
    assert_eq!(1, queue(&v2.pix, "").await.total, "the pair waits");
}

#[tokio::test]
async fn an_order_that_is_not_read_joins_no_child_that_states_none() {
    if !e2e_enabled() {
        return;
    }
    for (said, named) in [
        (&[(24, "J")][..], &[(24, "103")][..]),
        (&[(25, "first")], &[(25, "102")]),
        (&[(24, "J"), (25, "first")], &[(24, "103"), (25, "102")]),
    ] {
        twins_stay_two(said, named, &[]).await;
    }
    twins_stay_two(&[(25, "first")], &[(25, "102")], &[(24, "N")]).await;
}

#[tokio::test]
async fn an_order_of_one_beside_no_multiple_birth_joins_no_two_newborns() {
    if !e2e_enabled() {
        return;
    }
    let single = &[(24, "N"), (25, "1")];
    twins_stay_two(single, &[], single).await;
    twins_stay_two(&[(24, "Y"), (25, "1")], &[], single).await;
    let v2 = Box::pin(V2::start(Cursors::default())).await;
    accepted(&v2, &told("A01", "S-1", "20261220100000", 0, single)).await;
    let stored = hospital(&v2).await;
    assert_eq!(false, stored["multipleBirthBoolean"], "{stored}");
    assert!(stored["multipleBirthInteger"].is_null(), "{stored}");
    accepted(&v2, &revised("S-2", 21, &[(24, "Y"), (25, "1")])).await;
    let twin = hospital(&v2).await;
    assert_eq!(1, twin["multipleBirthInteger"], "one of several: {twin}");
}

#[tokio::test]
async fn an_order_corrected_by_one_that_is_not_read_joins_no_child_of_that_order() {
    if !e2e_enabled() {
        return;
    }
    for correction in [&[(25, "2e")][..], &[(24, "Y"), (25, "2e")]] {
        let v2 = Box::pin(V2::start(Cursors::default())).await;
        accepted(&v2, &child("H-1^^^HOSP", "C-1", &[(25, "1")])).await;
        let message = child("H-1^^^HOSP", "C-2", correction);
        warned(&v2, &message, &[(25, "102")]).await;
        accepted(&v2, &child("L-1^^^LAB", "C-3", &[(25, "1")])).await;
        assert_eq!(2, persons(&v2).await, "{correction:?}");
    }
}

#[tokio::test]
async fn an_empty_field_ends_nothing_and_the_null_value_ends_an_order_that_is_not_read() {
    if !e2e_enabled() {
        return;
    }
    let v2 = Box::pin(V2::start(Cursors::default())).await;
    let own = "H-1^^^HOSP";
    warned(&v2, &child(own, "W-1", &[(24, "J")]), &[(24, "103")]).await;
    // The number of the hospital says which child it is once the order is no longer in doubt.
    let beside = child("L-1^^^LAB~H-1^^^HOSP", "W-2", &[]);
    accepted(&v2, &beside).await;
    accepted(&v2, &child(own, "W-3", &[])).await;
    assert_eq!(2, persons(&v2).await, "an empty field changes nothing");
    accepted(&v2, &child(own, "W-4", &[(24, NULL)])).await;
    assert_eq!(1, persons(&v2).await, "the source says that it knows none");
}

#[tokio::test]
async fn a_source_that_sends_no_order_that_is_read_joins_an_older_patient_by_name() {
    if !e2e_enabled() {
        return;
    }
    for (field, sent, error) in [(24, "J", "103"), (25, "0", "102"), (8, "V", "103")] {
        let v2 = Box::pin(V2::start(Cursors::default())).await;
        let grown = |own: &str, control: &str, said: (usize, &str)| {
            let name = "Wolderink^Ada^^^^^L";
            child(own, control, &[(5, name), (7, "19610412"), said])
        };
        let first = grown("H-1^^^HOSP", "O-1", (field, sent));
        warned(&v2, &first, &[(field, error)]).await;
        accepted(&v2, &grown("L-1^^^LAB", "O-2", (8, "F"))).await;
        assert_eq!(1, persons(&v2).await, "PID-{field} {sent}");
    }
}

#[tokio::test]
async fn a_sex_that_is_not_read_joins_no_child_that_states_one() {
    if !e2e_enabled() {
        return;
    }
    twins_stay_two(&[(8, "V")], &[(8, "103")], &[(8, "M")]).await;
}

#[tokio::test]
async fn an_order_that_is_not_read_ends_a_single_birth_and_a_readable_one_ends_that() {
    if !e2e_enabled() {
        return;
    }
    let v2 = Box::pin(V2::start(Cursors::default())).await;
    accepted(&v2, &told("A01", "E-1", "20261220100000", 0, &[(24, "N")])).await;
    warned(&v2, &revised("E-2", 22, &[(25, "A")]), &[(25, "102")]).await;
    let after = hospital(&v2).await;
    assert!(after["multipleBirthBoolean"].is_null(), "{after}");
    assert!(after["_multipleBirthBoolean"].is_object(), "{after}");
    accepted(&v2, &revised("E-3", 21, &[(24, "N")])).await;
    let late = hospital(&v2).await;
    assert!(late["multipleBirthBoolean"].is_null(), "older: {late}");
    accepted(&v2, &revised("E-4", 23, &[(24, "N")])).await;
    let corrected = hospital(&v2).await;
    assert_eq!(false, corrected["multipleBirthBoolean"], "{corrected}");
    assert!(corrected["_multipleBirthBoolean"].is_null(), "{corrected}");
}

/// The gender the current version of `value` in `system` holds.
async fn gender(v2: &V2, system: &str, value: &str) -> Value {
    held(v2, system, value).await["gender"].clone()
}

#[tokio::test]
async fn a_boy_and_a_girl_stay_two_when_a_later_sex_is_not_read() {
    if !e2e_enabled() {
        return;
    }
    let v2 = Box::pin(V2::start(Cursors::default())).await;
    let number = bsn_cx(0);
    let child = |own: &str, control: &str, day: u8, sex: &str| {
        let numbers = format!("{own}~{number}");
        let born = &[(3, numbers.as_str()), (7, "19610412"), (8, sex)];
        revised(control, day, born)
    };
    accepted(&v2, &child("H-1^^^HOSP", "G-1", 20, "F")).await;
    let boy = child("L-1^^^LAB", "G-2", 20, "M").replace("|ADT|EAST|", "|LIS|WEST|");
    accepted(&v2, &boy).await;
    assert_eq!(2, persons(&v2).await);
    warned(&v2, &child("H-1^^^HOSP", "G-3", 21, "V"), &[(8, "103")]).await;
    assert_eq!("female", gender(&v2, HOSPITAL_DOMAIN, "H-1").await);
    assert_eq!("male", gender(&v2, LABORATORY_DOMAIN, "L-1").await);
    assert_eq!(2, persons(&v2).await, "the sex still holds them apart");
    accepted(&v2, &child("H-1^^^HOSP", "G-4", 22, NULL)).await;
    assert!(
        gender(&v2, HOSPITAL_DOMAIN, "H-1").await.is_null(),
        "deleted"
    );
}

#[tokio::test]
async fn a_field_that_is_not_read_takes_nothing_from_a_message_before_or_after_it() {
    if !e2e_enabled() {
        return;
    }
    let v2 = Box::pin(V2::start(Cursors::default())).await;
    accepted(&v2, &told("A01", "O-1", "20261220100000", 0, &[])).await;
    warned(&v2, &revised("O-2", 22, &[(30, "J")]), &[(30, "103")]).await;
    accepted(&v2, &revised("O-3", 21, &[(30, "Y")])).await;
    assert_eq!(
        true,
        hospital(&v2).await["deceasedBoolean"],
        "older and read"
    );
    accepted(&v2, &revised("O-4", 23, &[(30, "N")])).await;
    assert_eq!(false, hospital(&v2).await["deceasedBoolean"], "corrected");
}

#[tokio::test]
async fn a_patient_with_values_that_are_not_read_is_still_answered_to_a_query() {
    if !e2e_enabled() {
        return;
    }
    let v2 = Box::pin(V2::start(Cursors::default())).await;
    let feed = child("H-1^^^HOSP", "Q-1", &[(8, "V"), (24, "J")]);
    warned(&v2, &feed, &[(8, "103"), (24, "103")]).await;
    let query = pdq_query("Q-2", "T-1", "@PID.5.1.1^Wolderink", "", "", None);
    let answer = v2.send(&query).await;
    assert_eq!(code(&answer), "AA", "{answer}");
    let found = segments(&answer);
    let pid: Vec<&str> = found
        .iter()
        .find(|segment| segment.starts_with("PID|"))
        .expect("the patient is found")
        .split('|')
        .collect();
    for field in [8, 24, 25] {
        let sent = pid.get(field).copied().unwrap_or_default();
        assert_eq!("", sent, "PID-{field} states nothing: {answer}");
    }
}
