// SPDX-FileCopyrightText: Cadasto B.V.
// SPDX-License-Identifier: BUSL-1.1

//! Messages under one number, in an order, behind `FERROPIX_E2E`. Every name, date and
//! identifier is synthetic. No specification governs the order: our own design.
#![expect(
    clippy::disallowed_types,
    reason = "the test seam: the bodies and answers are JSON values"
)]

use ferropix_server::hl7v2::cursor::Cursors;
use ferropix_testkit::containers::e2e_enabled;
use ferropix_testkit::synthetic::{FAMILY_NAMES, GIVEN_NAMES};
use http::Method;
use serde_json::{Value, json};

use super::decisions::queue;
use super::feeds::condition;
use super::hl7v2::{V2, adt, bsn_cx, code};
use super::own_number::{named, reference};
use super::periods::valid;
use super::pixm::{Answer, Harness, synthetic_seeds};
use super::undone::owner;
use super::{BSN_SYSTEM, bsn};

/// The first patient: the given name and the birth date.
const FIRST: (&str, &str) = ("Mira", "1987-03-04");
/// The first patient with the birth date put right.
const RIGHT: (&str, &str) = ("Mira", "1987-04-03");
/// The second patient.
const SECOND: (&str, &str) = ("Ilse", "1987-11-30");

/// `who` under the number at `index` for `period`, `null` for none.
fn patient((given, born): (&str, &str), index: usize, period: &Value) -> Value {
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
async fn sent(harness: &Harness, index: usize, body: &Value) -> Answer {
    let body = serde_json::from_value(body.clone()).expect("a patient");
    harness.feed(BSN_SYSTEM, bsn(index).expose(), &body).await
}

/// Feeds `body` under the number at `index`, which is taken.
async fn taken(harness: &Harness, index: usize, body: &Value) {
    let answer = sent(harness, index, body).await;
    assert!(answer.status.is_success(), "{}", answer.body);
}

/// The answer to a removal of the number at `0`.
async fn removed(harness: &Harness) -> Answer {
    let uri = format!("/fhir/Patient?{}", condition(BSN_SYSTEM, bsn(0).expose()));
    harness
        .send(Method::DELETE, &uri, Some(&harness.source()), &[], None)
        .await
}

/// The ADT message `event` of `who`, recorded at `recorded`, under `pid3`, who died at
/// `died` when it is not empty.
fn message(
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
async fn accepted(v2: &V2, message: &str) {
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
async fn case_a_feed() {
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
async fn case_a_feed_end_ahead() {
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
async fn case_a_message() {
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
async fn case_c_message() {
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
async fn case_b_feed() {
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
async fn case_b_feed_removal() {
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
async fn case_b_feed_merge() {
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
async fn case_b_message() {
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
async fn case_b_message_merge() {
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
async fn case_b_message_older() {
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
async fn case_d_feed() {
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
async fn case_d_message() {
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

/// A store that holds the first patient without an end.
#[tokio::test]
async fn case_d_feed_restored() {
    if !e2e_enabled() {
        return;
    }
    let harness = Harness::start(synthetic_seeds()).await;
    taken(&harness, 0, &patient(FIRST, 0, &periods()[0])).await;
    let answer = sent(&harness, 0, &patient(SECOND, 0, &next())).await;
    let found = named(&harness, FIRST.0).await;
    assert_eq!(FIRST.1, found["birthDate"], "answered: {}", answer.body);
}
