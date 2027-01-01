// SPDX-FileCopyrightText: Cadasto B.V.
// SPDX-License-Identifier: BUSL-1.1

//! A pair that a shared number alone made leaves the queue once the two share none (#1493),
//! behind `FERROPIX_E2E`. No specification governs this: our own design. Every name, date and
//! identifier is synthetic.
#![expect(
    clippy::disallowed_types,
    reason = "the test seam: the bodies and answers are JSON values"
)]

use ferropix_testkit::containers::e2e_enabled;
use ferropix_testkit::synthetic::HOSPITAL_DOMAIN;
use http::StatusCode;
use serde_json::{Value, json};

use super::decisions::{body, candidate, decide, queue};
use super::pixm::{Harness, synthetic_seeds};
use super::silent::{ago, of};
use super::unread::fed;
use super::{BSN_SYSTEM, bsn};

/// A patient: the given name and the birth date.
type Who = (&'static str, &'static str);

const ADA: Who = ("Ada", "1973-09-08");
const BEA: Who = ("Bea", "1951-02-11");

/// A server whose registry holds each of `patients` under the national number at its place.
async fn registry(patients: &[Who]) -> Harness {
    let harness = Harness::start(synthetic_seeds()).await;
    for (place, (given, born)) in patients.iter().enumerate() {
        let national = bsn(place);
        let own = json!({"identifier": [{"system": BSN_SYSTEM, "value": national.expose()}]});
        let patient = of(born, &[given], own);
        fed(&harness, BSN_SYSTEM, national.expose(), &patient).await;
    }
    harness
}

/// The hospital's record `value` of `who`, with the national number at `number` and `more`.
fn record(value: &str, who: Who, number: usize, more: Value) -> Value {
    let mut said = more;
    said["identifier"] = json!([
        {"system": HOSPITAL_DOMAIN, "value": value},
        {"system": BSN_SYSTEM, "value": bsn(number).expose()}
    ]);
    of(who.1, &[who.0], said)
}

/// Feeds the hospital's record `value` of `who` with the national number at `number`.
async fn hospital(harness: &Harness, value: &str, who: Who, number: usize) {
    let patient = record(value, who, number, json!({}));
    fed(harness, HOSPITAL_DOMAIN, value, &patient).await;
}

/// The status of each pair, the first made first.
async fn statuses(harness: &Harness) -> Vec<String> {
    sqlx::query_scalar("SELECT status FROM pix.candidate ORDER BY created_at, id")
        .fetch_all(harness.store.pool())
        .await
        .expect("the pairs read")
}

/// How many pairs the trail says closed by themselves.
async fn withdrawn(harness: &Harness) -> i64 {
    sqlx::query_scalar(
        "SELECT count(*) FROM pix.steward_action a JOIN pix.candidate c ON c.id = a.candidate_id
         WHERE a.kind = 'withdraw-pair' AND a.reason IS NULL AND c.status = 'withdrawn'",
    )
    .fetch_one(harness.store.pool())
    .await
    .expect("the trail reads")
}

#[tokio::test]
async fn a_pair_by_a_mistyped_number_leaves_with_it_and_comes_back_with_it() {
    if !e2e_enabled() {
        return;
    }
    let harness = registry(&[ADA]).await;
    hospital(&harness, "H-1", BEA, 0).await;
    assert_eq!(vec!["open"], statuses(&harness).await, "under Ada's number");
    hospital(&harness, "H-1", BEA, 1).await;
    assert_eq!(0, queue(&harness, "").await.total, "the right number");
    assert_eq!(vec!["withdrawn"], statuses(&harness).await);
    assert_eq!(1, withdrawn(&harness).await, "the trail says so once");
    hospital(&harness, "H-1", BEA, 1).await;
    assert_eq!(1, withdrawn(&harness).await, "a repeat says nothing");
    hospital(&harness, "H-1", BEA, 0).await;
    assert_eq!(vec!["withdrawn", "open"], statuses(&harness).await);
}

/// Feeds the hospital's record `H-1` of Bea without a national number.
async fn left_out(harness: &Harness) {
    let own = json!({"identifier": [{"system": HOSPITAL_DOMAIN, "value": "H-1"}]});
    fed(harness, HOSPITAL_DOMAIN, "H-1", &of(BEA.1, &[BEA.0], own)).await;
}

#[tokio::test]
async fn a_pair_whose_number_is_only_left_out_stays_open() {
    if !e2e_enabled() {
        return;
    }
    let harness = registry(&[ADA]).await;
    hospital(&harness, "H-1", BEA, 0).await;
    left_out(&harness).await;
    assert_eq!(vec!["open"], statuses(&harness).await);
    // A source that states it in some messages opens nothing twice.
    hospital(&harness, "H-1", BEA, 0).await;
    assert_eq!(vec!["open"], statuses(&harness).await);
    // Put right in a second message, it stays for a steward too.
    left_out(&harness).await;
    hospital(&harness, "H-1", BEA, 1).await;
    assert_eq!(vec!["open"], statuses(&harness).await);
    assert_eq!(0, withdrawn(&harness).await);
}

#[tokio::test]
async fn a_deferred_pair_whose_number_is_only_left_out_stays_deferred() {
    if !e2e_enabled() {
        return;
    }
    let harness = registry(&[ADA]).await;
    hospital(&harness, "H-1", BEA, 0).await;
    let queued = queue(&harness, "").await;
    let read = candidate(&harness, &queued.rows[0].id).await;
    let later = body("defer", &read, r#","until":"2999-01-01""#);
    let decided = decide(&harness, &read.id, &later).await;
    assert_eq!(StatusCode::OK, decided.status, "{}", decided.body);
    left_out(&harness).await;
    assert_eq!(vec!["deferred"], statuses(&harness).await);
    let kept: bool = sqlx::query_scalar(
        "SELECT deferred_until IS NOT NULL AND reason IS NOT NULL FROM pix.candidate",
    )
    .fetch_one(harness.store.pool())
    .await
    .expect("the pair reads");
    assert!(kept, "its day and its reason");
    assert_eq!(0, withdrawn(&harness).await);
}

#[tokio::test]
async fn a_pair_that_the_name_and_birth_date_make_as_well_stays() {
    if !e2e_enabled() {
        return;
    }
    let harness = registry(&[ADA]).await;
    let sex = |sex: &str| json!({"gender": sex});
    let national = bsn(0);
    let mut first = record("H-0", ADA, 0, sex("female"));
    first["identifier"] = json!([{"system": BSN_SYSTEM, "value": national.expose()}]);
    fed(&harness, BSN_SYSTEM, national.expose(), &first).await;
    for number in [0, 1] {
        let second = record("H-1", ADA, number, sex("male"));
        fed(&harness, HOSPITAL_DOMAIN, "H-1", &second).await;
        assert_eq!(vec!["open"], statuses(&harness).await, "number {number}");
    }
    assert_eq!(0, withdrawn(&harness).await);
}

#[tokio::test]
async fn two_who_may_be_children_of_one_birth_go_on_waiting_without_the_number() {
    if !e2e_enabled() {
        return;
    }
    let harness = Harness::start(synthetic_seeds()).await;
    let born = ago(400);
    let nameless = |value: &str, number: usize| {
        let said = json!({"identifier": [
            {"system": HOSPITAL_DOMAIN, "value": value},
            {"system": BSN_SYSTEM, "value": bsn(number).expose()}
        ]});
        of(&born, &["Baby girl"], said)
    };
    for (value, number) in [("H-1", 0), ("H-2", 0), ("H-2", 1)] {
        fed(&harness, HOSPITAL_DOMAIN, value, &nameless(value, number)).await;
    }
    assert_eq!(vec!["open"], statuses(&harness).await);
    assert_eq!(0, withdrawn(&harness).await);
}

#[tokio::test]
async fn a_deferred_pair_leaves_too_and_an_answered_one_keeps_its_answer() {
    if !e2e_enabled() {
        return;
    }
    for (verdict, extra, after, trail) in [
        ("defer", r#","until":"2999-01-01""#, "withdrawn", 1),
        ("not-a-match", "", "not-a-match", 0),
    ] {
        let harness = registry(&[ADA]).await;
        hospital(&harness, "H-1", BEA, 0).await;
        let queued = queue(&harness, "").await;
        let read = candidate(&harness, &queued.rows[0].id).await;
        let decided = decide(&harness, &read.id, &body(verdict, &read, extra)).await;
        assert_eq!(StatusCode::OK, decided.status, "{}", decided.body);
        hospital(&harness, "H-1", BEA, 1).await;
        assert_eq!(vec![after], statuses(&harness).await, "{verdict}");
        assert_eq!(trail, withdrawn(&harness).await, "{verdict}");
    }
}

#[tokio::test]
async fn an_import_with_its_numbers_shifted_by_a_row_leaves_no_pair_once_it_is_put_right() {
    if !e2e_enabled() {
        return;
    }
    let patients = [
        ADA,
        BEA,
        ("Cor", "1938-03-17"),
        ("Dirk", "1944-06-25"),
        ("Els", "1960-10-04"),
        ("Frits", "1985-12-30"),
        ("Geert", "1979-05-19"),
        ("Hilda", "1966-07-01"),
    ];
    let harness = registry(&patients).await;
    for shift in [1, 0] {
        for (place, who) in patients.into_iter().enumerate() {
            let number = (place + shift) % patients.len();
            hospital(&harness, &format!("H-{place}"), who, number).await;
        }
        let open = queue(&harness, "").await.total;
        if shift == 1 {
            // Each row is a pair with whom its number names, and with whom its name and birth
            // date do.
            assert_eq!(16, open, "the pairs of the wrong file");
        } else {
            assert_eq!(0, open, "{:?}", statuses(&harness).await);
            // One for each row, and those of a row put right before the next one.
            let closed = withdrawn(&harness).await;
            assert!(closed >= 8, "the pairs by a number: {closed}");
        }
    }
    let persons: i64 =
        sqlx::query_scalar("SELECT count(DISTINCT person_id) FROM pix.link WHERE upper_inf(valid)")
            .fetch_one(harness.store.pool())
            .await
            .expect("the persons");
    assert_eq!(8, persons, "each is with their registry's record");
}
