// SPDX-FileCopyrightText: Cadasto B.V.
// SPDX-License-Identifier: BUSL-1.1

//! A message that states only a period of a number that has not begun, beside the last day held
//! of it (#1439), and a last day that replaces another one (#1459), behind `FERROPIX_E2E`. No
//! specification governs this: our own design. Every name, date and identifier is synthetic.
#![expect(
    clippy::disallowed_types,
    reason = "the test seam: the bodies and answers are JSON values"
)]

use ferropix_testkit::containers::e2e_enabled;
use serde_json::{Value, json};

use super::new_year::{Clock, at};
use super::number_order::{AHEAD, answer_of, event, event_of, finds, held, put, started};
use super::one_number::{FIRST, SECOND, patient, sent};

/// The last day of the old card.
const CARD: &str = "/2999-12-31";
/// A new card that begins two weeks after the last day of the old one.
const AFTER_A_GAP: &str = "3000-01-15/";
/// Moments before that last day, after it, and after the new card began.
const BEFORE: &str = "2999-12-30T08:00:00Z";
const NEW_YEAR: &str = "3000-01-02T08:00:00Z";
const BEGUN: &str = "3000-01-16T12:00:00Z";

#[tokio::test]
async fn a_number_whose_next_period_is_still_to_begin_is_the_patients_before_and_after_new_year() {
    if !e2e_enabled() {
        return;
    }
    // The message without days comes before the one with the new period, after it, or not at all.
    for order in [
        &[("140000", "/"), ("120000", AHEAD)][..],
        &[("120000", AHEAD), ("140000", "/")],
        &[("120000", AHEAD)],
    ] {
        let v2 = started().await;
        event(&v2, "100000", CARD).await;
        for (recorded, period) in order {
            assert_eq!(0, event(&v2, recorded, period).await, "{order:?}");
        }
        assert_eq!((true, 1, 1), finds(&v2.pix).await, "{order:?}");
        let mut clock = Clock::of(&v2.pix);
        for day in [BEFORE, NEW_YEAR, BEGUN] {
            clock.to(at(day)).await;
            assert_eq!((true, 1, 1), finds(&v2.pix).await, "{day}: {order:?}");
        }
        assert_eq!(vec![Some(AHEAD.to_owned())], held(&v2.pix).await);
    }
}

#[tokio::test]
async fn a_late_period_still_to_begin_leaves_a_number_held_without_a_last_day() {
    if !e2e_enabled() {
        return;
    }
    let v2 = started().await;
    event(&v2, "140000", "/").await;
    assert_eq!(0, event(&v2, "120000", AHEAD).await);
    assert_eq!((true, 1, 1), finds(&v2.pix).await);
    Clock::of(&v2.pix).to(at(NEW_YEAR)).await;
    assert_eq!((true, 1, 1), finds(&v2.pix).await);
}

#[tokio::test]
async fn between_the_last_day_and_the_new_first_day_nobody_has_the_number() {
    if !e2e_enabled() {
        return;
    }
    for fhir in [false, true] {
        let v2 = started().await;
        if fhir {
            put(&v2.pix, CARD).await;
            put(&v2.pix, AFTER_A_GAP).await;
        } else {
            event(&v2, "100000", CARD).await;
            event(&v2, "120000", AFTER_A_GAP).await;
        }
        let mut clock = Clock::of(&v2.pix);
        for (day, found) in [
            (BEFORE, (true, 1, 1)),
            (NEW_YEAR, (false, 0, 0)),
            (BEGUN, (true, 1, 1)),
        ] {
            clock.to(at(day)).await;
            assert_eq!(found, finds(&v2.pix).await, "{day}, ITI-104 {fhir}");
        }
    }
}

#[tokio::test]
async fn between_the_two_periods_another_patient_does_not_take_the_number() {
    if !e2e_enabled() {
        return;
    }
    let v2 = started().await;
    event(&v2, "100000", CARD).await;
    event(&v2, "120000", AFTER_A_GAP).await;
    let mut clock = Clock::of(&v2.pix);
    clock.to(at(NEW_YEAR)).await;
    for period in [Value::Null, json!({"start": "2026-01-01"})] {
        let answer = sent(&v2.pix, 0, &patient(SECOND, 0, &period)).await;
        assert!(answer.status.is_client_error(), "{}", answer.body);
    }
    assert_eq!(1, held(&v2.pix).await.len(), "no second patient");
    // A message about the patient without days says nothing of the new period.
    event(&v2, "130000", "/").await;
    assert_eq!((false, 0, 0), finds(&v2.pix).await);
    clock.to(at(BEGUN)).await;
    assert_eq!((true, 1, 1), finds(&v2.pix).await);
}

#[tokio::test]
async fn a_changed_name_with_the_period_still_to_begin_is_the_patients() {
    if !e2e_enabled() {
        return;
    }
    let v2 = started().await;
    event(&v2, "100000", CARD).await;
    event(&v2, "120000", AHEAD).await;
    event_of(&v2, ("Mirjam", "1988-05-06"), "130000", AHEAD).await;
    assert_eq!(vec![Some(CARD.to_owned())], held(&v2.pix).await);
    Clock::of(&v2.pix).to(at(NEW_YEAR)).await;
    assert_eq!((true, 1, 1), finds(&v2.pix).await);
}

#[tokio::test]
async fn a_new_period_with_a_last_day_ends_on_it() {
    if !e2e_enabled() {
        return;
    }
    let v2 = started().await;
    event(&v2, "100000", CARD).await;
    event(&v2, "120000", "3000-01-01/3000-06-30").await;
    // The card after that one.
    event(&v2, "130000", "3000-08-01/").await;
    let mut clock = Clock::of(&v2.pix);
    for (day, found) in [
        (BEFORE, (true, 1, 1)),
        (NEW_YEAR, (true, 1, 1)),
        ("3000-07-15T08:00:00Z", (false, 0, 0)),
        ("3000-08-02T08:00:00Z", (true, 1, 1)),
    ] {
        clock.to(at(day)).await;
        assert_eq!(found, finds(&v2.pix).await, "{day}");
    }
}

#[tokio::test]
async fn a_last_day_that_replaces_another_one_of_unknown_order_is_taken_and_told() {
    if !e2e_enabled() {
        return;
    }
    let (held_day, earlier) = ("2010-01-01/2999-12-31", "2010-01-01/2999-06-30");
    for recorded in ["100000", ""] {
        let v2 = started().await;
        put(&v2.pix, held_day).await;
        let answer = answer_of(&v2, FIRST, recorded, earlier).await;
        assert!(answer.contains("2999-12-31"), "the day replaced: {answer}");
        assert_eq!(vec![Some(earlier.to_owned())], held(&v2.pix).await);
        // Sent again it replaces nothing.
        assert_eq!(0, event(&v2, recorded, earlier).await);
    }
    let v2 = started().await;
    put(&v2.pix, held_day).await;
    let period = json!({"start": "2010-01-01", "end": "2999-06-30"});
    let answer = sent(&v2.pix, 0, &patient(FIRST, 0, &period)).await;
    assert!(answer.status.is_success(), "{}", answer.body);
    assert!(answer.body.contains("2999-12-31"), "{}", answer.body);
    // The order is known, or the first day is a later one: nothing is told.
    let v2 = started().await;
    event(&v2, "100000", held_day).await;
    assert_eq!(0, event(&v2, "120000", earlier).await);
    assert_eq!(0, event(&v2, "", "2999-07-01/3000-06-30").await);
}
