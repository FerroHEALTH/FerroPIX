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

use ferropix_server::feed::ended;
use ferropix_server::hl7v2::cursor::Cursors;
use ferropix_server::store::xref::{self, Lookup};
use ferropix_testkit::containers::e2e_enabled;
use ferropix_testkit::synthetic::{HOSPITAL_DOMAIN, LABORATORY_DOMAIN};
use http::StatusCode;
use http::header::RETRY_AFTER;
use jiff::civil::Date;
use jiff::tz::Offset;
use jiff::{SignedDuration, Timestamp, ToSpan as _};
use serde_json::{Value, json};

use super::decisions::queue;
use super::hl7v2::{V2, bsn_cx, code, pix_query};
use super::new_year::{Clock, asked, at, searched};
use super::own_number::under;
use super::periods::{fed, valid};
use super::pixm::{Answer, Harness, synthetic_seeds};
use super::undone::owner;
use super::unread::fed as child;
use super::{BSN_SYSTEM, bsn};

/// A day that is over at one place and lasts at another for two hours or more.
pub(super) fn last_day() -> Date {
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

/// Feeds the number at 0 as Mira's at the hospital for `mira` and as Ilse's at the laboratory
/// for `ilse`, each with every period given.
async fn handed(harness: &Harness, mira: &[Value], ilse: &[Value]) {
    let number = bsn(0);
    let listed = |periods: &[Value]| -> Vec<Value> {
        let one = |period: &Value| valid(BSN_SYSTEM, number.expose(), period);
        periods.iter().map(one).collect()
    };
    fed(harness, (HOSPITAL_DOMAIN, "H-1", "Mira"), &listed(mira)).await;
    fed(harness, (LABORATORY_DOMAIN, "L-1", "Ilse"), &listed(ilse)).await;
}

/// Holds that ITI-83 answers for the number at 0 as for one a steward has to resolve.
async fn assert_says_no_moment(harness: &Harness) {
    let answer = asked(harness, 0).await;
    assert_eq!(StatusCode::CONFLICT, answer.status, "{}", answer.body);
    assert_eq!((String::from("multiple-matches"), None), said(&answer));
}

#[tokio::test]
async fn the_next_patient_alone_has_the_number_at_the_very_moment_that_was_named() {
    if !e2e_enabled() {
        return;
    }
    let harness = Harness::start(synthetic_seeds()).await;
    let (ends, begins) = periods(last_day());
    handed(&harness, &[ends], &[begins]).await;
    let number = bsn(0);
    let ask = xref::Ask {
        system: BSN_SYSTEM,
        value: number.expose(),
        targets: &[],
        pseudonyms: false,
    };
    // The store's clock stands still within a transaction.
    let mut still = harness.store.pool().begin().await.expect("a transaction");
    let now: i64 = sqlx::query_scalar("SELECT (extract(epoch FROM now()) * 1000000)::bigint")
        .fetch_one(&mut *still)
        .await
        .expect("the time");
    for (left, alone) in [(1_i64, false), (0, true)] {
        sqlx::query(
            "UPDATE pix.identifier_period
             SET over_at = now() + $1::bigint * interval '1 microsecond'
             WHERE over_at IS NOT NULL",
        )
        .bind(left)
        .execute(&mut *still)
        .await
        .expect("the end is moved");
        let found = xref::query(&mut still, &harness.store, &ask)
            .await
            .expect("an answer")
            .lookup;
        match found {
            Lookup::Ambiguous { until: Some(until) } => {
                assert!(!alone, "the moment is there");
                assert!(now + left <= until.as_microsecond(), "none earlier");
                assert_eq!(0, until.subsec_nanosecond(), "a whole second");
            }
            Lookup::Found(_) => assert!(alone, "the day is not over everywhere"),
            other => panic!("{other:?}"),
        }
    }
}

#[tokio::test]
async fn iti_9_names_the_same_moment_and_nobody() {
    if !e2e_enabled() {
        return;
    }
    let v2 = Box::pin(V2::start(Cursors::default())).await;
    let day = last_day();
    let (ends, begins) = periods(day);
    handed(&v2.pix, &[ends], &[begins]).await;
    let answer = v2.send(&pix_query("H-9", &bsn_cx(0), "")).await;
    assert_eq!("AE", code(&answer), "{answer}");
    let moment = over_everywhere(day).to_string();
    assert!(answer.contains(&moment), "{moment}: {answer}");
    assert!(!answer.contains("\rPID|"), "{answer}");
}

#[tokio::test]
async fn a_period_that_waited_says_when_it_ends_before_and_after_the_pass() {
    if !e2e_enabled() {
        return;
    }
    let harness = Harness::start(synthetic_seeds()).await;
    let mira = json!({"start": "2999-01-01", "end": "2999-01-10"});
    handed(&harness, &[mira], &[json!({"start": "2999-01-11"})]).await;
    Clock::of(&harness)
        .before_the_pass(at("2999-01-10T20:00:00Z"))
        .await;
    for passed in [false, true] {
        let answer = asked(&harness, 0).await;
        assert_eq!(StatusCode::CONFLICT, answer.status, "{}", answer.body);
        let (issue, after) = said(&answer);
        assert_eq!("transient", issue, "the pass has run: {passed}");
        assert!(after.is_some(), "the pass has run: {passed}");
        ended::step(&harness.store).await.expect("a step");
    }
}

#[tokio::test]
async fn a_next_patient_whose_own_period_ends_before_the_moment_names_none() {
    if !e2e_enabled() {
        return;
    }
    let harness = Harness::start(synthetic_seeds()).await;
    let day = last_day();
    let (ends, begins) = periods(day);
    let over = over_everywhere(day);
    let hour = SignedDuration::from_hours(1);
    let before = over.checked_sub(hour).expect("an instant").to_string();
    let short = json!({"start": begins["start"], "end": before});
    handed(&harness, &[ends], &[short]).await;
    assert_says_no_moment(&harness).await;
    let after = over
        .checked_add(SignedDuration::from_mins(1))
        .expect("an instant");
    Clock::of(&harness).before_the_pass(after).await;
    for passed in [false, true] {
        let answer = asked(&harness, 0).await;
        assert_eq!(
            StatusCode::NOT_FOUND,
            answer.status,
            "the pass has run: {passed}"
        );
        assert_eq!("not-found", answer.issue().0);
        ended::step(&harness.store).await.expect("a step");
    }
}

#[tokio::test]
async fn a_period_from_before_the_upgrade_names_no_moment() {
    if !e2e_enabled() {
        return;
    }
    let harness = Harness::start(synthetic_seeds()).await;
    let (ends, begins) = periods(last_day());
    handed(&harness, &[ends], &[begins]).await;
    let cleared =
        sqlx::query("UPDATE pix.identifier_period SET doubt_at = NULL WHERE over_at IS NOT NULL")
            .execute(harness.store.pool())
            .await
            .expect("the moment is taken away");
    assert_eq!(1, cleared.rows_affected());
    assert_says_no_moment(&harness).await;
}

#[tokio::test]
async fn a_third_patient_with_the_number_makes_it_a_question_for_a_steward() {
    if !e2e_enabled() {
        return;
    }
    let harness = Harness::start(synthetic_seeds()).await;
    let (ends, begins) = periods(last_day());
    handed(&harness, &[ends], &[begins]).await;
    let open = [json!({"system": BSN_SYSTEM, "value": bsn(0).expose()})];
    fed(&harness, (HOSPITAL_DOMAIN, "H-3", "Noor"), &open).await;
    assert_says_no_moment(&harness).await;
}

#[tokio::test]
async fn a_number_its_holder_keeps_for_a_next_period_is_not_handed_on() {
    if !e2e_enabled() {
        return;
    }
    let harness = Harness::start(synthetic_seeds()).await;
    let (ends, begins) = periods(last_day());
    handed(&harness, &[ends, begins.clone()], &[begins]).await;
    assert_says_no_moment(&harness).await;
}

#[tokio::test]
async fn a_number_that_begins_again_before_the_moment_is_not_handed_on() {
    if !e2e_enabled() {
        return;
    }
    let harness = Harness::start(synthetic_seeds()).await;
    let day = last_day();
    let (ends, begins) = periods(day);
    // The first moment of the day after next is two hours before the last day is over everywhere.
    let soon = day.checked_add(2.days()).expect("a day").to_string();
    handed(&harness, &[ends, json!({"start": soon})], &[begins]).await;
    assert_says_no_moment(&harness).await;
}

#[tokio::test]
async fn a_number_two_patients_have_for_another_reason_gives_no_moment() {
    if !e2e_enabled() {
        return;
    }
    let harness = Harness::start(synthetic_seeds()).await;
    let far = json!({"end": "2999-01-01"});
    handed(&harness, &[far], &[json!({"start": "2020-01-01"})]).await;
    assert_says_no_moment(&harness).await;
}

/// Feeds two unnamed children of one birth, the hospital's with the number at 0 until its last
/// day and the laboratory's with it for `other`, and holds that they wait for a steward and that
/// ITI-83 says so.
async fn assert_a_pair_waits(other: Option<&Value>) {
    let harness = Harness::start(synthetic_seeds()).await;
    let (ends, _begins) = periods(last_day());
    let number = bsn(0);
    let open = json!({"system": BSN_SYSTEM, "value": number.expose()});
    let other = other.map_or(open, |period| valid(BSN_SYSTEM, number.expose(), period));
    let first = valid(BSN_SYSTEM, number.expose(), &ends);
    for (system, value, carried) in [
        (HOSPITAL_DOMAIN, "H-1", first),
        (LABORATORY_DOMAIN, "L-1", other),
    ] {
        let own = json!({"system": system, "value": value});
        child(
            &harness,
            system,
            value,
            &json!({"identifier": [own, carried]}),
        )
        .await;
    }
    assert_eq!(1, queue(&harness, "").await.total, "the pair waits");
    assert_says_no_moment(&harness).await;
}

#[tokio::test]
async fn a_pair_that_waits_gives_no_moment_when_the_other_states_no_period() {
    if !e2e_enabled() {
        return;
    }
    assert_a_pair_waits(None).await;
}

#[tokio::test]
async fn a_pair_that_waits_gives_no_moment_when_the_other_began_years_ago() {
    if !e2e_enabled() {
        return;
    }
    assert_a_pair_waits(Some(&json!({"start": "2020-01-01"}))).await;
}

/// Feeds a patient under the number at 0 until its last day and the next one under it for
/// `next`, and returns what ITI-83 says of it.
async fn fed_on(next: &Value) -> (String, Option<String>) {
    let harness = Harness::start(synthetic_seeds()).await;
    let (ends, _begins) = periods(last_day());
    let number = bsn(0);
    under(&harness, (BSN_SYSTEM, number.expose()), "Mira", &ends).await;
    under(&harness, (BSN_SYSTEM, number.expose()), "Ilse", next).await;
    let answer = asked(&harness, 0).await;
    assert_eq!(StatusCode::CONFLICT, answer.status, "{}", answer.body);
    said(&answer)
}

#[tokio::test]
async fn a_next_patient_fed_under_the_number_gives_the_moment_with_a_start_alone() {
    if !e2e_enabled() {
        return;
    }
    let (_ends, begins) = periods(last_day());
    let (issue, after) = fed_on(&begins).await;
    assert_eq!("transient", issue);
    assert!(after.is_some(), "the moment is named");
    let old = json!({"start": "2020-01-01"});
    assert_eq!((String::from("multiple-matches"), None), fed_on(&old).await);
}

/// Feeds `given` under the number at 0 alone, listed once for each of `periods`.
async fn under_all(harness: &Harness, given: &str, periods: &[Value]) {
    let number = bsn(0);
    let one = |period: &Value| valid(BSN_SYSTEM, number.expose(), period);
    let patient = json!({
        "resourceType": "Patient",
        "identifier": periods.iter().map(one).collect::<Vec<_>>(),
        "name": [{"family": "Zandvliet", "given": [given]}],
        "gender": "female",
        "birthDate": if given == "Mira" { "1950-01-02" } else { "1987-11-30" }
    });
    let body = serde_json::from_value(patient).expect("a patient");
    let answer = harness.feed(BSN_SYSTEM, number.expose(), &body).await;
    assert!(answer.status.is_success(), "{}", answer.body);
}

/// The periods of a patient who has the number since 2020 and keeps it after the last day, from
/// `next` on.
fn renewed(next: &Value) -> [Value; 2] {
    let day = last_day().to_string();
    [
        json!({"start": "2020-01-01", "end": day}),
        json!({"start": next}),
    ]
}

/// A moment after now and an hour before the last day is over everywhere.
fn waits() -> Value {
    let hour = SignedDuration::from_hours(1);
    let over = over_everywhere(last_day());
    json!(over.checked_sub(hour).expect("an instant").to_string())
}

/// Holds that ITI-83 names no moment half an hour before the last day is over everywhere, before
/// the pass and after it.
async fn assert_a_renewal_names_none(harness: &Harness) {
    let half = SignedDuration::from_mins(30);
    let over = over_everywhere(last_day());
    let late = over.checked_sub(half).expect("an instant");
    Clock::of(harness).before_the_pass(late).await;
    assert_says_no_moment(harness).await;
    ended::step(&harness.store).await.expect("a step");
    assert_says_no_moment(harness).await;
}

#[tokio::test]
async fn a_carried_number_that_is_renewed_at_the_last_day_is_not_handed_on() {
    if !e2e_enabled() {
        return;
    }
    let harness = Harness::start(synthetic_seeds()).await;
    let (ends, begins) = periods(last_day());
    handed(&harness, &[ends], &renewed(&begins["start"])).await;
    assert_a_renewal_names_none(&harness).await;
}

#[tokio::test]
async fn a_carried_number_whose_renewal_waited_is_not_handed_on() {
    if !e2e_enabled() {
        return;
    }
    let harness = Harness::start(synthetic_seeds()).await;
    let (ends, _begins) = periods(last_day());
    handed(&harness, &[ends], &renewed(&waits())).await;
    assert_a_renewal_names_none(&harness).await;
}

#[tokio::test]
async fn a_number_fed_under_that_is_renewed_at_the_last_day_is_not_handed_on() {
    if !e2e_enabled() {
        return;
    }
    let harness = Harness::start(synthetic_seeds()).await;
    let (ends, begins) = periods(last_day());
    under_all(&harness, "Mira", &[ends]).await;
    under_all(&harness, "Ilse", &renewed(&begins["start"])).await;
    assert_a_renewal_names_none(&harness).await;
}

#[tokio::test]
async fn a_number_fed_under_whose_renewal_waited_is_not_handed_on() {
    if !e2e_enabled() {
        return;
    }
    let harness = Harness::start(synthetic_seeds()).await;
    let (ends, _begins) = periods(last_day());
    under_all(&harness, "Mira", &[ends]).await;
    under_all(&harness, "Ilse", &renewed(&waits())).await;
    assert_a_renewal_names_none(&harness).await;
}
