// SPDX-FileCopyrightText: Cadasto B.V.
// SPDX-License-Identifier: BUSL-1.1

//! A message of a patient that comes late or again, after their number became another
//! patient's, behind `FERROPIX_E2E`: it is never written over the patient who has the number
//! now, and a correction of that one is. Every name, date and identifier is synthetic. No
//! specification governs whose a number is: our own design.
#![expect(
    clippy::disallowed_types,
    reason = "the test seam: the bodies and answers are JSON values"
)]

use ferropix_server::feed::unclear::Unclear;
use ferropix_server::hl7v2::cursor::Cursors;
use ferropix_testkit::containers::e2e_enabled;
use ferropix_testkit::synthetic::{FAMILY_NAMES, GIVEN_NAMES};
use http::Method;
use serde_json::{Value, json};

use super::decisions::queue;
use super::feeds::condition;
use super::hl7v2::{V2, adt, bsn_cx, code};
use super::own_number::{ended, named, number_of, reference};
use super::periods::valid;
use super::pixm::{Answer, Harness, synthetic_seeds};
use super::told::warned;
use super::undone::owner;
use super::{BSN_SYSTEM, bsn};

/// The first patient: the given name and the birth date.
pub(super) const FIRST: (&str, &str) = ("Mira", "1987-03-04");
/// The first patient with the birth date put right.
const RIGHT: (&str, &str) = ("Mira", "1987-04-03");
/// The second patient.
pub(super) const SECOND: (&str, &str) = ("Ilse", "1987-11-30");

/// `who` under the number at `index` for `period`, `null` for none.
pub(super) fn patient((given, born): (&str, &str), index: usize, period: &Value) -> Value {
    let number = bsn(index);
    let identifier = if period.is_null() {
        json!({"system": BSN_SYSTEM, "value": number.expose()})
    } else {
        valid(BSN_SYSTEM, number.expose(), period)
    };
    json!({
        "resourceType": "Patient",
        "identifier": [identifier],
        "name": [{"family": "Zandvliet", "given": [given]}],
        "gender": "female",
        "birthDate": born
    })
}

/// The answer to `body` fed under the number at `index`.
pub(super) async fn sent(harness: &Harness, index: usize, body: &Value) -> Answer {
    let body = serde_json::from_value(body.clone()).expect("a patient");
    harness.feed(BSN_SYSTEM, bsn(index).expose(), &body).await
}

/// Feeds `body` under the number at `index`, which is taken.
pub(super) async fn taken(harness: &Harness, index: usize, body: &Value) {
    let answer = sent(harness, index, body).await;
    assert!(answer.status.is_success(), "{}", answer.body);
}

/// The answer to a removal of the number at `0`.
pub(super) async fn removed(harness: &Harness) -> Answer {
    let uri = format!("/fhir/Patient?{}", condition(BSN_SYSTEM, bsn(0).expose()));
    harness
        .send(Method::DELETE, &uri, Some(&harness.source()), &[], None)
        .await
}

/// The ADT message `event` of `who`, recorded at `recorded`, under `pid3`, who died at
/// `died` when it is not empty.
pub(super) fn message(
    (event, control, recorded): (&str, &str, &str),
    pid3: &str,
    (given, born): (&str, &str),
    died: &str,
) -> String {
    let name = format!("{}^{}^", FAMILY_NAMES[0], GIVEN_NAMES[0]);
    let death = format!("|F{}{died}\r", "|".repeat(21));
    let message = adt(event, control, pid3, 0, &born.replace('-', ""))
        .replacen("|ADT|EAST|", "|REGISTRY|CITY|", 1)
        .replacen("EVN||20261025100000", &format!("EVN||{recorded}"), 1)
        .replacen(&name, &format!("Zandvliet^{given}^"), 1);
    if died.is_empty() {
        message
    } else {
        message.replacen("|F\r", &death, 1)
    }
}

/// Sends `message`, which is taken.
pub(super) async fn accepted(v2: &V2, message: &str) {
    let answer = v2.send(message).await;
    assert_eq!("AA", code(&answer), "{answer}");
}

/// The second patient as the store answers them, found by the number at `0`, and how many
/// pairs wait for a steward.
async fn second(harness: &Harness) -> (Value, u64) {
    let found = named(harness, SECOND.0).await;
    assert_eq!(SECOND.1, found["birthDate"]);
    assert_eq!(
        reference(&found),
        owner(harness, BSN_SYSTEM, bsn(0).expose()).await
    );
    let waiting = queue(harness, "").await.total;
    (found, waiting)
}

/// Holds that the second patient is as `before`, and that what was answered with `told`
/// was not `taken` or waits for a steward.
async fn stands(harness: &Harness, before: &(Value, u64), (taken, told): (bool, &str)) {
    let uri = format!("/fhir/Patient?family=Zandvliet&given={}", SECOND.0);
    let now = harness
        .send(Method::GET, &uri, Some(&harness.consumer()), &[], None)
        .await;
    assert_eq!(1, now.json()["total"], "answered: {told}");
    let (now, waiting) = second(harness).await;
    assert_eq!(before.0, now, "answered: {told}");
    assert!(!taken || waiting > before.1, "answered: {told}");
}

/// The periods of the first patient: without an end, and with it.
fn periods() -> [Value; 2] {
    [
        json!({"start": "2010-01-01"}),
        json!({"start": "2010-01-01", "end": "2020-01-31"}),
    ]
}

/// The period of the second patient.
fn next() -> Value {
    json!({"start": "2020-02-01"})
}

#[tokio::test]
async fn an_old_message_without_an_end_is_not_of_the_next_patient() {
    if !e2e_enabled() {
        return;
    }
    let harness = Harness::start(synthetic_seeds()).await;
    let [open, ended] = periods();
    taken(&harness, 0, &patient(FIRST, 0, &open)).await;
    taken(&harness, 0, &patient(RIGHT, 0, &open)).await;
    taken(&harness, 0, &patient(RIGHT, 0, &ended)).await;
    taken(&harness, 0, &patient(SECOND, 0, &next())).await;
    let before = second(&harness).await;
    let answer = sent(&harness, 0, &patient(FIRST, 0, &open)).await;
    let told = (answer.status.is_success(), answer.body.as_str());
    stands(&harness, &before, told).await;
}

#[tokio::test]
async fn an_old_message_with_an_end_still_ahead_is_not_of_the_next_patient() {
    if !e2e_enabled() {
        return;
    }
    let harness = Harness::start(synthetic_seeds()).await;
    let [_, ended] = periods();
    let ahead = json!({"start": "2010-01-01", "end": "2999-12-31"});
    taken(&harness, 0, &patient(FIRST, 0, &ahead)).await;
    taken(&harness, 0, &patient(RIGHT, 0, &ahead)).await;
    taken(&harness, 0, &patient(RIGHT, 0, &ended)).await;
    taken(&harness, 0, &patient(SECOND, 0, &next())).await;
    let before = second(&harness).await;
    let answer = sent(&harness, 0, &patient(FIRST, 0, &ahead)).await;
    let told = (answer.status.is_success(), answer.body.as_str());
    stands(&harness, &before, told).await;
}

/// A face with the first patient, whose number is over, and the second, who has it now.
async fn passed(first: (&str, &str), right: (&str, &str)) -> V2 {
    let v2 = Box::pin(V2::start(Cursors::default())).await;
    let open = format!("{}^^^20100101", bsn_cx(0));
    let ended = format!("{}^^^20100101^20200131", bsn_cx(0));
    let from = format!("{}^^^20200201", bsn_cx(0));
    for (event, pid3, who) in [
        (("A01", "O-1", "20261001100000"), &open, first),
        (("A08", "O-5", "20261002090000"), &open, right),
        (("A08", "O-2", "20261002100000"), &ended, right),
        (("A01", "O-3", "20261003100000"), &from, SECOND),
    ] {
        accepted(&v2, &message(event, pid3, who, "")).await;
    }
    v2
}

#[tokio::test]
async fn in_iti_8_an_old_message_without_an_end_is_not_of_the_next_patient() {
    if !e2e_enabled() {
        return;
    }
    let v2 = passed(FIRST, RIGHT).await;
    let before = second(&v2.pix).await;
    let open = format!("{}^^^20100101", bsn_cx(0));
    let late = message(("A08", "O-4", "20261004100000"), &open, FIRST, "");
    let answer = v2.send(&late).await;
    stands(&v2.pix, &before, (code(&answer) == "AA", &answer)).await;
}

#[tokio::test]
async fn in_iti_8_an_earlier_event_brings_no_death_to_the_next_patient() {
    if !e2e_enabled() {
        return;
    }
    let v2 = passed(("Mira", "1950-01-02"), ("Mira", "1950-02-01")).await;
    let before = second(&v2.pix).await;
    let open = format!("{}^^^20100101", bsn_cx(0));
    let who = ("Mira", "1950-01-02");
    let late = message(("A08", "O-4", "20261001110000"), &open, who, "20200130");
    let answer = v2.send(&late).await;
    stands(&v2.pix, &before, (code(&answer) == "AA", &answer)).await;
}

/// A server that held the first patient, whose number was removed, and has the second.
async fn freed() -> Harness {
    let harness = Harness::start(synthetic_seeds()).await;
    taken(&harness, 0, &patient(FIRST, 0, &Value::Null)).await;
    let answer = removed(&harness).await;
    assert!(answer.status.is_success(), "{}", answer.body);
    taken(&harness, 0, &patient(SECOND, 0, &Value::Null)).await;
    harness
}

#[tokio::test]
async fn a_message_of_a_patient_whose_number_was_removed_is_not_of_the_next_one() {
    if !e2e_enabled() {
        return;
    }
    let harness = freed().await;
    let before = second(&harness).await;
    let answer = sent(&harness, 0, &patient(FIRST, 0, &Value::Null)).await;
    let told = (answer.status.is_success(), answer.body.as_str());
    stands(&harness, &before, told).await;
}

#[tokio::test]
async fn a_removal_sent_again_does_not_remove_the_next_patient() {
    if !e2e_enabled() {
        return;
    }
    let harness = freed().await;
    let before = second(&harness).await;
    let answer = removed(&harness).await;
    let told = (answer.status.is_success(), answer.body.as_str());
    stands(&harness, &before, told).await;
}

#[tokio::test]
async fn a_merge_of_a_number_that_was_removed_does_not_take_the_next_patient() {
    if !e2e_enabled() {
        return;
    }
    let harness = freed().await;
    taken(&harness, 1, &patient(FIRST, 1, &Value::Null)).await;
    let before = second(&harness).await;
    let survivor = json!({"system": BSN_SYSTEM, "value": bsn(1).expose()});
    let replaced = json!({
        "resourceType": "Patient",
        "active": false,
        "identifier": [{"system": BSN_SYSTEM, "value": bsn(0).expose()}],
        "link": [{"type": "replaced-by", "other": {"identifier": survivor}}]
    });
    let answer = sent(&harness, 0, &replaced).await;
    let told = (answer.status.is_success(), answer.body.as_str());
    stands(&harness, &before, told).await;
}

/// A face that held `first`, whose number was removed, and has the second patient.
async fn freed_face(first: (&str, &str)) -> V2 {
    let v2 = Box::pin(V2::start(Cursors::default())).await;
    let first = message(("A01", "O-1", "20261001100000"), &bsn_cx(0), first, "");
    accepted(&v2, &first).await;
    let answer = removed(&v2.pix).await;
    assert!(answer.status.is_success(), "{}", answer.body);
    let next = message(("A01", "O-3", "20261003100000"), &bsn_cx(0), SECOND, "");
    accepted(&v2, &next).await;
    v2
}

#[tokio::test]
async fn in_iti_8_a_message_of_a_patient_whose_number_was_removed_is_not_of_the_next_one() {
    if !e2e_enabled() {
        return;
    }
    let v2 = freed_face(FIRST).await;
    let before = second(&v2.pix).await;
    let late = message(("A08", "O-4", "20261004100000"), &bsn_cx(0), FIRST, "");
    let answer = v2.send(&late).await;
    stands(&v2.pix, &before, (code(&answer) == "AA", &answer)).await;
}

#[tokio::test]
async fn in_iti_8_a_merge_of_a_number_that_was_removed_does_not_take_the_next_patient() {
    if !e2e_enabled() {
        return;
    }
    let v2 = freed_face(FIRST).await;
    let other = message(("A01", "O-4", "20261001110000"), &bsn_cx(1), FIRST, "");
    accepted(&v2, &other).await;
    let before = second(&v2.pix).await;
    let merge = message(("A40", "O-5", "20261004100000"), &bsn_cx(1), FIRST, "").replacen(
        "PV1|1|O\r",
        &format!("MRG|{}\rPV1|1|O\r", bsn_cx(0)),
        1,
    );
    let answer = v2.send(&merge).await;
    stands(&v2.pix, &before, (code(&answer) == "AA", &answer)).await;
}

#[tokio::test]
async fn in_iti_8_an_earlier_event_from_before_a_removal_brings_no_death_to_the_next_patient() {
    if !e2e_enabled() {
        return;
    }
    let who = ("Mira", "1950-01-02");
    let v2 = freed_face(who).await;
    let before = second(&v2.pix).await;
    let event = ("A08", "O-4", "20261001110000");
    let answer = v2.send(&message(event, &bsn_cx(0), who, "20200130")).await;
    stands(&v2.pix, &before, (code(&answer) == "AA", &answer)).await;
}

/// Holds that both patients are there, each with their own birth date.
async fn both(harness: &Harness) {
    let rows: i64 = sqlx::query_scalar("SELECT count(*) FROM pix.source_record")
        .fetch_one(harness.store.pool())
        .await
        .expect("the records count");
    assert_eq!(2, rows, "each has a record");
    assert_eq!(FIRST.1, named(harness, FIRST.0).await["birthDate"]);
    second(harness).await;
}

#[tokio::test]
async fn a_repeat_without_a_period_leaves_the_end_sent_before() {
    if !e2e_enabled() {
        return;
    }
    let harness = Harness::start(synthetic_seeds()).await;
    let [_, ended] = periods();
    taken(&harness, 0, &patient(FIRST, 0, &ended)).await;
    taken(&harness, 0, &patient(FIRST, 0, &Value::Null)).await;
    taken(&harness, 0, &patient(SECOND, 0, &next())).await;
    both(&harness).await;
}

#[tokio::test]
async fn in_iti_8_a_repeat_without_a_period_leaves_the_end_sent_before() {
    if !e2e_enabled() {
        return;
    }
    let v2 = Box::pin(V2::start(Cursors::default())).await;
    let ended = format!("{}^^^20100101^20200131", bsn_cx(0));
    let from = format!("{}^^^20200201", bsn_cx(0));
    for (event, pid3, who) in [
        (("A01", "O-1", "20261001100000"), &ended, FIRST),
        (("A08", "O-2", "20261002100000"), &bsn_cx(0), FIRST),
        (("A01", "O-3", "20261003100000"), &from, SECOND),
    ] {
        accepted(&v2, &message(event, pid3, who, "")).await;
    }
    both(&v2.pix).await;
}

/// The second patient with one element of `changed` in place of its own, for `period`.
fn put_right(period: &Value, changed: (&str, Value)) -> Value {
    let mut patient = patient(SECOND, 0, period);
    patient[changed.0] = changed.1;
    patient
}

/// The corrections of one element of the second patient.
fn corrections() -> [(&'static str, Value); 4] {
    [
        ("name", json!([{"family": "Verschuur", "given": ["Ilse"]}])),
        ("name", json!([{"family": "Zandvliet", "given": ["Ilsa"]}])),
        ("birthDate", json!("1987-11-03")),
        ("gender", json!("male")),
    ]
}

/// Holds that each correction of the second patient, sent for `period`, is taken.
async fn corrected(harness: &Harness, period: &Value) {
    let before = owner(harness, BSN_SYSTEM, bsn(0).expose()).await;
    for (element, right) in corrections() {
        taken(harness, 0, &put_right(period, (element, right.clone()))).await;
        let held: Value = sqlx::query_scalar(
            "SELECT v.demographics FROM pix.source_record r
             JOIN pix.source_record_version v
               ON v.record_id = r.id AND v.version = r.head_version
             WHERE r.former = 0",
        )
        .fetch_one(harness.store.pool())
        .await
        .expect("the record reads");
        assert_eq!(right, held[element], "{element}");
        let after = owner(harness, BSN_SYSTEM, bsn(0).expose()).await;
        assert_eq!(before, after, "{element}: one patient");
        taken(harness, 0, &patient(SECOND, 0, period)).await;
    }
}

#[tokio::test]
async fn a_correction_of_the_next_patient_with_the_first_day_is_taken() {
    if !e2e_enabled() {
        return;
    }
    let harness = Harness::start(synthetic_seeds()).await;
    taken(&harness, 0, &patient(FIRST, 0, &periods()[1])).await;
    taken(&harness, 0, &patient(SECOND, 0, &next())).await;
    corrected(&harness, &next()).await;
}

#[tokio::test]
async fn a_correction_after_a_removal_is_taken_with_the_first_day_sent_before() {
    if !e2e_enabled() {
        return;
    }
    let harness = freed().await;
    let right = put_right(&Value::Null, corrections()[2].clone());
    let answer = sent(&harness, 0, &right).await;
    assert!(answer.status.is_client_error(), "{}", answer.body);
    taken(&harness, 0, &patient(SECOND, 0, &next())).await;
    corrected(&harness, &next()).await;
}

#[tokio::test]
async fn a_patient_whose_number_was_removed_gets_their_record_back() {
    if !e2e_enabled() {
        return;
    }
    let harness = Harness::start(synthetic_seeds()).await;
    let first = patient(FIRST, 0, &Value::Null);
    taken(&harness, 0, &first).await;
    let answer = removed(&harness).await;
    assert!(answer.status.is_success(), "{}", answer.body);
    taken(&harness, 0, &first).await;
    let rows: i64 = sqlx::query_scalar("SELECT count(*) FROM pix.source_record")
        .fetch_one(harness.store.pool())
        .await
        .expect("the records count");
    assert_eq!(1, rows);
    // A number removed once can be another patient's by now, so a change takes two messages.
    let answer = sent(&harness, 0, &patient(RIGHT, 0, &Value::Null)).await;
    assert_eq!(422, answer.status.as_u16(), "{}", answer.body);
    let told = &answer.json()["issue"][0]["diagnostics"];
    assert_eq!(Unclear::Whose.in_fhir(), told);
    for who in [FIRST, RIGHT] {
        taken(&harness, 0, &patient(who, 0, &next())).await;
    }
    assert_eq!(RIGHT.1, named(&harness, RIGHT.0).await["birthDate"]);
}

#[tokio::test]
async fn an_end_stands_against_a_repeat_without_a_period_and_the_source_is_told() {
    if !e2e_enabled() {
        return;
    }
    let harness = Harness::start(synthetic_seeds()).await;
    taken(&harness, 0, &patient(FIRST, 0, &ended())).await;
    let answer = sent(&harness, 0, &patient(FIRST, 0, &Value::Null)).await;
    assert!(answer.status.is_success(), "{}", answer.body);
    let told = warned(&answer.json()["issue"]);
    let kinds: Vec<&str> = told.iter().map(|(_, kind)| kind.as_str()).collect();
    assert_eq!(vec!["business-rule"], kinds, "{}", answer.body);
    let found = named(&harness, FIRST.0).await;
    assert_eq!("old", number_of(&found)["use"]);
    let ahead = json!({"start": "2020-02-01", "end": "2999-12-31"});
    for period in [&ahead, &Value::Null] {
        let answer = sent(&harness, 0, &patient(FIRST, 0, period)).await;
        assert!(
            warned(&answer.json()["issue"]).is_empty(),
            "{}",
            answer.body
        );
        let found = named(&harness, FIRST.0).await;
        assert_eq!(
            ahead,
            number_of(&found)["period"],
            "it has the number again"
        );
    }
}

#[tokio::test]
async fn in_iti_8_an_earlier_event_of_another_patient_is_refused_with_its_death() {
    if !e2e_enabled() {
        return;
    }
    let v2 = Box::pin(V2::start(Cursors::default())).await;
    let first = message(("A01", "O-1", "20261003100000"), &bsn_cx(0), SECOND, "");
    accepted(&v2, &first).await;
    let before = second(&v2.pix).await;
    let who = ("Mira", "1950-01-02");
    let event = ("A08", "O-2", "20261001100000");
    let answer = v2.send(&message(event, &bsn_cx(0), who, "20200130")).await;
    assert_eq!("AE", code(&answer), "{answer}");
    stands(&v2.pix, &before, (false, &answer)).await;
}

#[tokio::test]
async fn another_patient_with_another_first_day_is_refused_while_the_end_is_not_known() {
    if !e2e_enabled() {
        return;
    }
    let harness = Harness::start(synthetic_seeds()).await;
    let [open, _] = periods();
    taken(&harness, 0, &patient(FIRST, 0, &open)).await;
    let answer = sent(&harness, 0, &patient(SECOND, 0, &next())).await;
    assert_eq!(422, answer.status.as_u16(), "{}", answer.body);
    let told = &answer.json()["issue"][0]["diagnostics"];
    assert_eq!(Unclear::Renewed.in_fhir(), told);
    assert_eq!(FIRST.1, named(&harness, FIRST.0).await["birthDate"]);

    // The two ways the refusal names: a renewal and then a change, and an end.
    taken(&harness, 0, &patient(FIRST, 0, &next())).await;
    taken(&harness, 0, &patient(RIGHT, 0, &next())).await;
    let ended = json!({"start": "2020-02-01", "end": "2021-01-31"});
    taken(&harness, 0, &patient(RIGHT, 0, &ended)).await;
    let from = json!({"start": "2021-02-01"});
    taken(&harness, 0, &patient(SECOND, 0, &from)).await;
    second(&harness).await;
    assert_eq!(RIGHT.1, named(&harness, RIGHT.0).await["birthDate"]);
}

/// The third patient, who shares the birth year with the second.
const THIRD: (&str, &str) = ("Oona", "1987-06-15");

/// Holds that the three patients of the number each have a record of their own.
async fn three(harness: &Harness) {
    let rows: i64 = sqlx::query_scalar("SELECT count(*) FROM pix.source_record")
        .fetch_one(harness.store.pool())
        .await
        .expect("the records count");
    assert_eq!(3, rows, "each has a record");
    for (given, born) in [FIRST, SECOND, THIRD] {
        assert_eq!(born, named(harness, given).await["birthDate"]);
    }
}

#[tokio::test]
async fn a_third_patient_is_not_the_second_whose_end_is_not_known() {
    if !e2e_enabled() {
        return;
    }
    let harness = Harness::start(synthetic_seeds()).await;
    taken(&harness, 0, &patient(FIRST, 0, &periods()[1])).await;
    taken(&harness, 0, &patient(SECOND, 0, &next())).await;
    let before = second(&harness).await;
    let third = patient(THIRD, 0, &json!({"start": "2024-01-01"}));
    let answer = sent(&harness, 0, &third).await;
    stands(&harness, &before, (false, &answer.body)).await;
    assert_eq!(422, answer.status.as_u16(), "{}", answer.body);
    let told = &answer.json()["issue"][0]["diagnostics"];
    assert_eq!(Unclear::Renewed.in_fhir(), told);

    let ended = json!({"start": "2020-02-01", "end": "2023-12-31"});
    taken(&harness, 0, &patient(SECOND, 0, &ended)).await;
    taken(&harness, 0, &third).await;
    three(&harness).await;
}

#[tokio::test]
async fn in_iti_8_a_third_patient_is_not_the_second_whose_end_is_not_known() {
    if !e2e_enabled() {
        return;
    }
    let v2 = passed(FIRST, FIRST).await;
    let before = second(&v2.pix).await;
    let from = format!("{}^^^20240101", bsn_cx(0));
    let third = message(("A01", "O-6", "20261004100000"), &from, THIRD, "");
    let answer = v2.send(&third).await;
    stands(&v2.pix, &before, (false, &answer)).await;
    assert_eq!("AE", code(&answer), "{answer}");
    assert!(answer.contains(Unclear::Renewed.in_v2()), "{answer}");

    let ended = format!("{}^^^20200201^20231231", bsn_cx(0));
    let second = message(("A08", "O-7", "20261005100000"), &ended, SECOND, "");
    accepted(&v2, &second).await;
    let third = message(("A01", "O-8", "20261006100000"), &from, THIRD, "");
    accepted(&v2, &third).await;
    three(&v2.pix).await;
}
