// SPDX-FileCopyrightText: Cadasto B.V.
// SPDX-License-Identifier: BUSL-1.1

//! A number that is handed on to the next patient, in the hours in which its last day is over
//! at one place and not at another (#1480), behind `FERROPIX_E2E`: ITI-83 names nobody and says
//! from when the number has one holder.
//!
//! No specification governs the answer: our own design. `Retry-After` is RFC 9110 §10.2.3.
//! Every name, date and identifier is synthetic.
#![expect(
    clippy::disallowed_types,
    reason = "the test seam: the bodies and answers are JSON values"
)]

use ferropix_testkit::containers::e2e_enabled;
use ferropix_testkit::synthetic::{HOSPITAL_DOMAIN, LABORATORY_DOMAIN};
use http::StatusCode;
use http::header::RETRY_AFTER;
use jiff::civil::Date;
use jiff::tz::Offset;
use jiff::{SignedDuration, Timestamp, ToSpan as _};
use serde_json::{Value, json};

use super::new_year::{Clock, asked, searched};
use super::own_number::under;
use super::periods::{fed, valid};
use super::pixm::{Answer, Harness, synthetic_seeds};
use super::undone::owner;
use super::{BSN_SYSTEM, bsn};

/// A day that is over at one place and lasts at another for two hours or more.
fn last_day() -> Date {
    let hours_ago = Timestamp::now()
        .checked_sub(SignedDuration::from_hours(10))
        .expect("an instant");
    Offset::UTC.to_datetime(hours_ago).date()
}

/// The moment from which `day` is over everywhere: its end at twelve hours behind UTC.
fn over_everywhere(day: Date) -> Timestamp {
    let next = day.checked_add(1.day()).expect("a day").at(0, 0, 0, 0);
    Offset::constant(-12)
        .to_timestamp(next)
        .expect("an instant")
}

/// The period that ends with `day`, and the one that begins after it.
fn periods(day: Date) -> (Value, Value) {
    let next = day.checked_add(1.day()).expect("a day");
    (
        json!({"end": day.to_string()}),
        json!({"start": next.to_string()}),
    )
}

/// The code of the issue of `answer` and its `Retry-After`.
fn said(answer: &Answer) -> (String, Option<String>) {
    let after = answer
        .headers
        .get(RETRY_AFTER)
        .map(|value| value.to_str().expect("text").to_owned());
    (answer.issue().0, after)
}

/// Holds that ITI-83 names nobody by the number at 0 until `over`, says so, and ITI-78 shows
/// both, and that it finds the patient of `next` from then on without the pass.
async fn assert_says_when(harness: &Harness, over: Timestamp, next: (&str, &str)) {
    let answer = asked(harness, 0).await;
    assert_eq!(StatusCode::CONFLICT, answer.status, "{}", answer.body);
    assert_eq!(2, searched(harness, 0).await.len(), "ITI-78 shows both");
    let at = over.strftime("%a, %d %b %Y %H:%M:%S GMT").to_string();
    assert_eq!((String::from("transient"), Some(at)), said(&answer));
    let after = over
        .checked_add(SignedDuration::from_mins(1))
        .expect("an instant");
    Clock::of(harness).before_the_pass(after).await;
    assert_eq!(
        owner(harness, next.0, next.1).await,
        owner(harness, BSN_SYSTEM, bsn(0).expose()).await
    );
}

#[tokio::test]
async fn a_number_two_records_carry_around_its_last_day_says_when_it_has_one_holder() {
    if !e2e_enabled() {
        return;
    }
    let harness = Harness::start(synthetic_seeds()).await;
    let day = last_day();
    let (ends, begins) = periods(day);
    let number = bsn(0);
    let old = [valid(BSN_SYSTEM, number.expose(), &ends)];
    let new = [valid(BSN_SYSTEM, number.expose(), &begins)];
    fed(&harness, (HOSPITAL_DOMAIN, "H-1", "Mira"), &old).await;
    fed(&harness, (LABORATORY_DOMAIN, "L-1", "Ilse"), &new).await;
    assert_says_when(&harness, over_everywhere(day), (LABORATORY_DOMAIN, "L-1")).await;
}

#[tokio::test]
async fn a_number_a_record_is_fed_under_says_when_the_next_patient_alone_has_it() {
    if !e2e_enabled() {
        return;
    }
    let harness = Harness::start(synthetic_seeds()).await;
    let day = last_day();
    let (ends, begins) = periods(day);
    let number = bsn(0);
    under(&harness, (BSN_SYSTEM, number.expose()), "Mira", &ends).await;
    let new = [valid(BSN_SYSTEM, number.expose(), &begins)];
    fed(&harness, (LABORATORY_DOMAIN, "L-1", "Ilse"), &new).await;
    assert_says_when(&harness, over_everywhere(day), (LABORATORY_DOMAIN, "L-1")).await;
}

#[tokio::test]
async fn a_number_two_patients_have_for_another_reason_gives_no_moment() {
    if !e2e_enabled() {
        return;
    }
    let harness = Harness::start(synthetic_seeds()).await;
    let number = bsn(0);
    let far = [valid(
        BSN_SYSTEM,
        number.expose(),
        &json!({"end": "2999-01-01"}),
    )];
    let open = [json!({"system": BSN_SYSTEM, "value": number.expose()})];
    fed(&harness, (HOSPITAL_DOMAIN, "H-1", "Mira"), &far).await;
    fed(&harness, (LABORATORY_DOMAIN, "L-1", "Ilse"), &open).await;
    let answer = asked(&harness, 0).await;
    assert_eq!(StatusCode::CONFLICT, answer.status, "{}", answer.body);
    assert_eq!((String::from("multiple-matches"), None), said(&answer));
}
