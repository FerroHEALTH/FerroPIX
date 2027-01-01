// SPDX-FileCopyrightText: Cadasto B.V.
// SPDX-License-Identifier: BUSL-1.1

//! A record that its Source rewrote to another patient leaves for that patient, with the
//! results that name it (#1489), behind `FERROPIX_E2E`. Every name, date and identifier is
//! synthetic.
#![expect(
    clippy::disallowed_types,
    reason = "the test seam: the bodies and answers are JSON values"
)]

use ferropix_testkit::containers::e2e_enabled;
use ferropix_testkit::synthetic::{HOSPITAL_DOMAIN, LABORATORY_DOMAIN, PRACTICE_DOMAIN};
use http::StatusCode;
use serde_json::{Value, json};

use super::apart::{HOSPITAL, LABORATORY};
use super::decisions::queue;
use super::fed_message::{Face, Sent};
use super::merges::{merge, preview};
use super::pixm::{Harness, synthetic_seeds};
use super::pseudonyms::started;
use super::silent::{ago, of};
use super::taken_out::{only, open_questions};
use super::undone::owner;
use super::unread::{child, fed, joined};
use super::waiting_person::{asked, one, undo};
use super::{BSN_SYSTEM, bsn};

/// What one message of the hospital states of H-1: the number, the given name and the birth date.
type Stated<'a> = (usize, &'a str, &'a str);

/// The birth dates of Ada and of Bea, two adults.
const ADULTS: [&str; 2] = ["1973-09-08", "1951-02-11"];

/// Feeds the hospital's H-1 as `stated`.
async fn hospital(harness: &Harness, stated: Stated<'_>) {
    fed(harness, HOSPITAL_DOMAIN, "H-1", &hospital_body(stated)).await;
}

/// The hospital's H-1 as `stated`.
fn hospital_body((number, given, born): Stated<'_>) -> Value {
    let identifiers = json!([
        {"system": HOSPITAL_DOMAIN, "value": "H-1"},
        {"system": BSN_SYSTEM, "value": bsn(number).expose()}
    ]);
    of(born, &[given], json!({"identifier": identifiers}))
}

/// The record `value` of Ada in `system`, born `born`, that carries `numbers`.
fn naming(born: &str, (system, value): (&str, &str), numbers: &[(&str, &str)]) -> Value {
    let identifiers: Vec<Value> = [(system, value)]
        .iter()
        .chain(numbers)
        .map(|(system, value)| json!({"system": system, "value": value}))
        .collect();
    of(born, &["Ada"], json!({"identifier": identifiers}))
}

/// Feeds the record `own` of Ada, born `born`, that joins her by her national number and names
/// `named`. Without `keeps`, its Source then leaves the national number out.
async fn joining(
    harness: &Harness,
    born: &str,
    own: (&str, &str),
    named: (&str, &str),
    keeps: bool,
) {
    let national = bsn(0);
    let both = [named, (BSN_SYSTEM, national.expose())];
    fed(harness, own.0, own.1, &naming(born, own, &both)).await;
    if !keeps {
        fed(harness, own.0, own.1, &naming(born, own, &[named])).await;
    }
}

/// Feeds the registry's records of Ada and of Bea, the hospital's H-1 of Ada and the
/// laboratory's L-1 that names H-1, and that `keeps` Ada's national number or not. H-1 and L-1
/// are with Ada.
async fn registered(harness: &Harness, [ada, bea]: [&str; 2], keeps: bool) {
    for (number, given, born) in [(0, "Ada", ada), (1, "Bea", bea)] {
        let national = bsn(number);
        let value = national.expose();
        let own = json!({"identifier": [{"system": BSN_SYSTEM, "value": value}]});
        fed(harness, BSN_SYSTEM, value, &of(born, &[given], own)).await;
    }
    hospital(harness, (0, "Ada", ada)).await;
    joining(harness, ada, LABORATORY, HOSPITAL, keeps).await;
    with(harness, 0, "as it began").await;
}

/// Asserts that H-1 and L-1 are both with the registry's patient of the number at `number`.
async fn with(harness: &Harness, number: usize, case: &str) {
    assert!(joined(harness).await, "{case}: the results name H-1");
    assert_eq!(
        owner(harness, BSN_SYSTEM, bsn(number).expose()).await,
        owner(harness, HOSPITAL_DOMAIN, "H-1").await,
        "{case}"
    );
}

/// The open pairs, each by the systems of its two records, its grade and whether the two are in
/// one person.
async fn pairs(harness: &Harness) -> Vec<(String, String, String, bool)> {
    sqlx::query_as(
        "SELECT (SELECT d.system FROM pix.source_record r
                 JOIN pix.identifier_domain d ON d.id = r.domain_id WHERE r.id = c.record_a),
                (SELECT d.system FROM pix.source_record r
                 JOIN pix.identifier_domain d ON d.id = r.domain_id WHERE r.id = c.record_b),
                c.grade,
                (SELECT count(DISTINCT l.person_id) = 1 FROM pix.link l
                 WHERE l.record_id IN (c.record_a, c.record_b) AND upper_inf(l.valid))
         FROM pix.candidate c WHERE c.status IN ('open', 'deferred')",
    )
    .fetch_all(harness.store.pool())
    .await
    .expect("the pairs")
}

/// The three messages that make Ada's H-1 one of Bea, in each order.
fn one_by_one([ada, bea]: [&'static str; 2]) -> [[Stated<'static>; 3]; 4] {
    let last = (1, "Bea", bea);
    [
        [(1, "Ada", ada), (1, "Bea", ada), last],
        [(1, "Ada", ada), (1, "Ada", bea), last],
        [(0, "Bea", ada), (0, "Bea", bea), last],
        [(0, "Bea", ada), (1, "Bea", ada), last],
    ]
}

#[tokio::test]
async fn a_record_rewritten_one_by_one_leaves_with_the_results_that_name_it() {
    if !e2e_enabled() {
        return;
    }
    for messages in one_by_one(ADULTS) {
        let case = format!("{messages:?}");
        let harness = started().await;
        registered(&harness, ADULTS, false).await;
        let made = only(&harness, LABORATORY).await;
        let [first, second, last] = messages;
        for stated in [first, second] {
            hospital(&harness, stated).await;
            with(&harness, 0, &case).await;
        }
        assert_eq!(0, open_questions(&harness).await, "{case}: nobody left yet");
        hospital(&harness, last).await;
        with(&harness, 1, &case).await;
        let national = bsn(0);
        let first = (BSN_SYSTEM, national.expose());
        assert_eq!(made, only(&harness, first).await, "{case}: Ada keeps it");
        assert_ne!(made, only(&harness, LABORATORY).await, "{case}");
        assert_eq!(1, open_questions(&harness).await, "{case}: whose it is");
        // TODO(#1493): another birth year under Ada's number made a pair with her registry's
        // record, which stays open although the two share no number now.
        let stale = usize::from(second == (0, "Bea", ADULTS[1]));
        let left = pairs(&harness).await;
        assert_eq!(stale, left.len(), "{case}: {left:?}");
        let inside = left.iter().any(|(.., in_one)| *in_one);
        assert!(!inside, "{case}: no pair is of one person: {left:?}");

        // The laboratory still writes the name it was given.
        let results = naming(ADULTS[0], LABORATORY, &[(HOSPITAL_DOMAIN, "H-1")]);
        fed(&harness, LABORATORY_DOMAIN, "L-1", &results).await;
        with(&harness, 1, &case).await;
        assert_ne!(
            owner(&harness, BSN_SYSTEM, bsn(0).expose()).await,
            owner(&harness, BSN_SYSTEM, bsn(1).expose()).await,
            "{case}: two patients"
        );
    }
}

#[tokio::test]
async fn a_twins_record_rewritten_one_by_one_leaves_with_the_results_that_name_it() {
    if !e2e_enabled() {
        return;
    }
    let born = ago(400);
    for number in [0, 1] {
        let harness = Harness::start(synthetic_seeds()).await;
        registered(&harness, [&born, &born], false).await;
        // The name first, or the number first.
        let given = if number == 0 { "Bea" } else { "Ada" };
        hospital(&harness, (number, given, &born)).await;
        with(&harness, 0, given).await;
        hospital(&harness, (1, "Bea", &born)).await;
        with(&harness, 1, given).await;
    }
}

#[tokio::test]
async fn results_that_carry_the_first_patients_number_keep_the_rewritten_record() {
    if !e2e_enabled() {
        return;
    }
    // By the results themselves, and by a practice's record that names them.
    for by_practice in [false, true] {
        for messages in one_by_one(ADULTS) {
            let case = format!("by a practice: {by_practice}, {messages:?}");
            let harness = Harness::start(synthetic_seeds()).await;
            if by_practice {
                registered(&harness, ADULTS, false).await;
                let practice = (PRACTICE_DOMAIN, "P-1");
                joining(&harness, ADULTS[0], practice, LABORATORY, false).await;
            } else {
                registered(&harness, ADULTS, true).await;
            }
            for stated in messages {
                hospital(&harness, stated).await;
                with(&harness, 0, &case).await;
            }
            assert!(queue(&harness, "").await.total > 0, "{case}: a pair waits");
        }
    }
}

#[tokio::test]
async fn a_stewards_merge_keeps_the_rewritten_record() {
    if !e2e_enabled() {
        return;
    }
    let harness = Harness::start(synthetic_seeds()).await;
    for (number, given, born) in [(0, "Ada", ADULTS[0]), (1, "Bea", ADULTS[1])] {
        let national = bsn(number);
        let value = national.expose();
        let own = json!({"identifier": [{"system": BSN_SYSTEM, "value": value}]});
        fed(&harness, BSN_SYSTEM, value, &of(born, &[given], own)).await;
    }
    let unnumbered = json!({"identifier": [{"system": HOSPITAL_DOMAIN, "value": "H-1"}]});
    let unnumbered = of("1973-09-09", &["Ada"], unnumbered);
    fed(&harness, HOSPITAL_DOMAIN, "H-1", &unnumbered).await;
    let results = naming("1973-09-09", LABORATORY, &[(HOSPITAL_DOMAIN, "H-1")]);
    fed(&harness, LABORATORY_DOMAIN, "L-1", &results).await;
    // No national number joins the two to each other or to her, so a steward does.
    for (system, value) in [HOSPITAL, LABORATORY] {
        let ada = owner(&harness, BSN_SYSTEM, bsn(0).expose()).await.concat();
        let other = owner(&harness, system, value).await.concat();
        let [ada, other] = [&ada, &other].map(|person| person.trim_start_matches("Patient/"));
        let seen = preview(&harness, ada, other).await;
        let done = merge(&harness, &seen).await;
        assert_eq!(StatusCode::OK, done.status, "{}", done.body);
    }
    with(&harness, 0, "merged").await;
    for stated in [
        (1, "Ada", ADULTS[0]),
        (1, "Bea", ADULTS[0]),
        (1, "Bea", ADULTS[1]),
    ] {
        hospital(&harness, stated).await;
        with(&harness, 0, &format!("{stated:?}")).await;
    }
}

#[tokio::test]
async fn one_patient_lets_the_rewritten_record_leave_and_its_undo_brings_it_back() {
    if !e2e_enabled() {
        return;
    }
    let sent = Sent::start(Face::Fhir).await;
    let harness = sent.pix();
    registered(harness, ADULTS, false).await;
    let body = serde_json::from_value(child(
        Some((HOSPITAL_DOMAIN, "H-1")),
        &hospital_body((1, "Bea", ADULTS[1])),
    ))
    .expect("a patient");
    let refused = harness.feed(HOSPITAL_DOMAIN, "H-1", &body).await;
    assert_eq!(422, refused.status.as_u16(), "{}", refused.body);
    with(harness, 0, "it waits for a steward").await;

    let answer = asked(&sent, 1).await;
    let answered = one(&sent, &answer).await;
    assert_eq!(StatusCode::OK, answered.status, "{}", answered.body);
    with(harness, 1, "one patient").await;

    let undone = undo(&sent, answer.question).await;
    assert_eq!(StatusCode::OK, undone.status, "{}", undone.body);
    with(harness, 0, "undone").await;
}
