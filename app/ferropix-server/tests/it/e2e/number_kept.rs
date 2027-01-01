// SPDX-FileCopyrightText: Cadasto B.V.
// SPDX-License-Identifier: BUSL-1.1

//! The next period of a number that waits through a merge, a removal and the first hours of its
//! first day (#1439), and the one of a number a record only carries (#1513), behind
//! `FERROPIX_E2E`. No specification governs this: our own design. Every name, date and identifier
//! is synthetic.
#![expect(
    clippy::disallowed_types,
    reason = "the test seam: the bodies and answers are JSON values"
)]

use std::collections::BTreeSet;

use ferropix_testkit::containers::e2e_enabled;
use ferropix_testkit::synthetic::HOSPITAL_DOMAIN;
use http::StatusCode;
use serde_json::{Value, json};

use super::hl7v2::{V2, adt, bsn_cx};
use super::new_year::{Clock, asked, at, searched, zoned};
use super::number_order::{AHEAD, event, finds, held, started};
use super::one_number::{FIRST, SECOND, accepted, message, patient, removed, sent, taken};
use super::periods::{fed, valid};
use super::pixm::Harness;
use super::undone::{merge_of, owner, undo};
use super::{BSN_SYSTEM, bsn};

/// The last day of the old card, and a new card that begins two weeks after it.
const CARD: &str = "/2999-12-31";
const AFTER_A_GAP: &str = "3000-01-15/";
/// A period that is over, and the use of a number that is.
const OVER: &str = "/2020-12-31";
const OLD: &str = "old";
/// Moments before that last day, after it, and after the later new card began.
const BEFORE: &str = "2999-12-30T08:00:00Z";
const NEW_YEAR: &str = "3000-01-02T08:00:00Z";
const BEGUN: &str = "3000-01-16T12:00:00Z";

/// The patients ITI-83 finds by the number at `0`, none when it is not known.
async fn answered(harness: &Harness) -> Vec<String> {
    let answer = asked(harness, 0).await;
    if answer.status == StatusCode::NOT_FOUND {
        return Vec::new();
    }
    assert_eq!(StatusCode::OK, answer.status, "{}", answer.body);
    answer.target_ids()
}

/// Holds that ITI-83 and ITI-78 find `persons` by the number at `0`, and no other.
async fn found(harness: &Harness, persons: &[String], when: &str) {
    assert_eq!(persons, answered(harness).await, "ITI-83, {when}");
    let all: BTreeSet<String> = persons.iter().cloned().collect();
    assert_eq!(all, searched(harness, 0).await, "ITI-78, {when}");
}

/// Merges the patient of the number at `0` into the one at `1`, over ITI-104 or ITI-8.
async fn merged(v2: &V2, fhir: bool) {
    if fhir {
        let mut body = patient(FIRST, 0, &Value::Null);
        body["active"] = json!(false);
        body["link"] = json!([{"type": "replaced-by", "other": {"identifier": {
            "system": BSN_SYSTEM, "value": bsn(1).expose()
        }}}]);
        taken(&v2.pix, 0, &body).await;
    } else {
        let text = message(("A40", "M-1", "20261001130000"), &bsn_cx(1), FIRST, "");
        let pair = format!("MRG|{}\rPV1|1|O\r", bsn_cx(0));
        accepted(v2, &text.replace("PV1|1|O\r", &pair)).await;
    }
}

#[tokio::test]
async fn a_number_merged_while_its_next_period_waits_finds_the_survivor_after_new_year() {
    if !e2e_enabled() {
        return;
    }
    for fhir in [true, false] {
        let v2 = started().await;
        event(&v2, "100000", CARD).await;
        event(&v2, "120000", AHEAD).await;
        taken(&v2.pix, 1, &patient(FIRST, 1, &Value::Null)).await;
        let first = answered(&v2.pix).await;
        merged(&v2, fhir).await;
        let survivor = owner(&v2.pix, BSN_SYSTEM, bsn(1).expose()).await;
        assert_ne!(first, survivor, "two patients until the merge");
        assert_eq!(survivor, answered(&v2.pix).await, "in December");
        let mut clock = Clock::of(&v2.pix);
        clock.before_the_pass(at(NEW_YEAR)).await;
        assert_eq!(survivor, answered(&v2.pix).await, "before the pass");
        clock.to(at(BEGUN)).await;
        assert_eq!(survivor, answered(&v2.pix).await, "after the pass");
        // The undo gives the patient the number back, with its new period.
        let id = first[0].trim_start_matches("Patient/");
        undo(&v2.pix, &merge_of(&v2.pix, id).await).await;
        clock.to(at("3000-02-01T08:00:00Z")).await;
        found(&v2.pix, &first, "after the undo").await;
    }
}

#[tokio::test]
async fn a_number_removed_while_its_next_period_waits_is_the_patients_again_after_new_year() {
    if !e2e_enabled() {
        return;
    }
    let v2 = started().await;
    event(&v2, "100000", CARD).await;
    event(&v2, "120000", AHEAD).await;
    let answer = removed(&v2.pix).await;
    assert!(answer.status.is_success(), "{}", answer.body);
    let mut clock = Clock::of(&v2.pix);
    clock.to(at(NEW_YEAR)).await;
    found(&v2.pix, &[], "removed").await;
    event(&v2, "140000", "/").await;
    assert_eq!((true, 1, 1), finds(&v2.pix).await);
    assert_eq!(vec![Some(AHEAD.to_owned())], held(&v2.pix).await);
    let answer = sent(&v2.pix, 0, &patient(SECOND, 0, &Value::Null)).await;
    assert!(answer.status.is_client_error(), "{}", answer.body);
}

#[tokio::test]
async fn a_new_card_that_ends_before_the_old_one_takes_its_place_on_its_first_day() {
    if !e2e_enabled() {
        return;
    }
    let v2 = started().await;
    event(&v2, "100000", "2010-01-01/3001-12-31").await;
    event(&v2, "120000", "3000-01-01/3000-12-31").await;
    let mut clock = Clock::of(&v2.pix);
    for (day, valid) in [
        (BEFORE, true),
        (NEW_YEAR, true),
        ("3000-12-30T08:00:00Z", true),
        ("3001-01-02T08:00:00Z", false),
    ] {
        clock.to(at(day)).await;
        let finds = finds(&v2.pix).await;
        assert_eq!((valid, usize::from(valid)), (finds.0, finds.1), "{day}");
    }
}

#[tokio::test]
async fn in_the_first_hour_of_the_new_period_the_number_finds_its_patient_before_the_pass() {
    if !e2e_enabled() {
        return;
    }
    for message in [false, true] {
        let v2 = started().await;
        let named = zoned(&v2.pix, "Europe/Amsterdam").await;
        assert_eq!(StatusCode::OK, named.status, "{}", named.body);
        event(&v2, "100000", CARD).await;
        // The new period is sent twice.
        event(&v2, "120000", AHEAD).await;
        event(&v2, "130000", AHEAD).await;
        let person = answered(&v2.pix).await;
        assert_eq!(1, person.len());
        let mut clock = Clock::of(&v2.pix);
        for hour in ["2999-12-31T22:30:00Z", "2999-12-31T23:30:00Z"] {
            clock.before_the_pass(at(hour)).await;
            found(&v2.pix, &person, hour).await;
        }
        if message {
            event(&v2, "140000", "/").await;
            found(&v2.pix, &person, "a message without days").await;
        }
        clock.to(at(NEW_YEAR)).await;
        found(&v2.pix, &person, NEW_YEAR).await;
        assert_eq!(vec![Some(AHEAD.to_owned())], held(&v2.pix).await);
    }
}

#[tokio::test]
async fn a_first_day_corrected_while_it_waits_is_the_one_that_counts() {
    if !e2e_enabled() {
        return;
    }
    for (first, second) in [(AHEAD, AFTER_A_GAP), (AFTER_A_GAP, AHEAD)] {
        let v2 = started().await;
        event(&v2, "100000", CARD).await;
        event(&v2, "120000", first).await;
        event(&v2, "130000", second).await;
        let mut clock = Clock::of(&v2.pix);
        clock.to(at(NEW_YEAR)).await;
        let early = finds(&v2.pix).await.0;
        assert_eq!(second == AHEAD, early, "{first}, then {second}");
        clock.to(at(BEGUN)).await;
        assert!(finds(&v2.pix).await.0, "{first}, then {second}");
    }
}

#[tokio::test]
async fn between_two_periods_a_number_does_not_find_another_patient_who_carries_it() {
    if !e2e_enabled() {
        return;
    }
    let v2 = started().await;
    event(&v2, "100000", CARD).await;
    event(&v2, "120000", AFTER_A_GAP).await;
    let person = answered(&v2.pix).await;
    let number = json!({"system": BSN_SYSTEM, "value": bsn(0).expose()});
    fed(&v2.pix, (HOSPITAL_DOMAIN, "H-9", "Ilse"), &[number]).await;
    let mut clock = Clock::of(&v2.pix);
    for (day, persons) in [
        (BEFORE, person.as_slice()),
        (NEW_YEAR, &[]),
        (BEGUN, &person),
    ] {
        clock.to(at(day)).await;
        found(&v2.pix, persons, day).await;
    }
}

/// The number at `0` as ITI-104 lists it, once for each period of `periods` between two `+`.
fn listed(periods: &str) -> Vec<Value> {
    let one = |period: &str| {
        let Some((start, end)) = period.split_once('/') else {
            return json!({"system": BSN_SYSTEM, "value": bsn(0).expose(), "use": period});
        };
        let mut stated = json!({});
        for (name, day) in [("start", start), ("end", end)] {
            if !day.is_empty() {
                stated[name] = json!(day);
            }
        }
        valid(BSN_SYSTEM, bsn(0).expose(), &stated)
    };
    periods.split('+').map(one).collect()
}

/// Sends the hospital's `H-1` with the number at `0` for `period`, or without it for `None`, over
/// ITI-104 or ITI-8, as the message `count`. The number is listed once for each period between
/// two `+`, and [`OLD`] is no period but the use `old` of ITI-104.
async fn hospital(v2: &V2, fhir: bool, count: usize, period: Option<&str>) {
    if fhir {
        let numbers = period.map_or_else(Vec::new, listed);
        fed(&v2.pix, (HOSPITAL_DOMAIN, "H-1", "Mira"), &numbers).await;
    } else {
        let periods = period.into_iter().flat_map(|period| period.split('+'));
        let number = periods.map(|period| {
            let (start, end) = period.split_once('/').unwrap_or_default();
            let (first, last) = (start.replace('-', ""), end.replace('-', ""));
            format!("~{}^^^{first}^{last}", bsn_cx(0))
        });
        let number: String = number.collect();
        let control = format!("H-{count}");
        let pid3 = format!("H-1^^^HOSP{number}");
        let text = adt("A08", &control, &pid3, 0, "19800229");
        let recorded = format!("EVN||2026102510000{count}");
        accepted(v2, &text.replacen("EVN||20261025100000", &recorded, 1)).await;
    }
}

#[tokio::test]
async fn a_number_a_record_carries_is_the_patients_until_the_new_period_sent_alone_begins() {
    if !e2e_enabled() {
        return;
    }
    for fhir in [true, false] {
        for (old, new, days) in [
            (CARD, AHEAD, [true, true, true]),
            (CARD, AFTER_A_GAP, [true, false, true]),
            // A card of one year after a longer one, and the longer one with no last day.
            (
                "2010-01-01/3001-12-31",
                "3000-01-01/3000-01-10",
                [true, true, false],
            ),
            ("2010-01-01/", "3000-01-01/3000-01-10", [true, true, false]),
        ] {
            let v2 = started().await;
            hospital(&v2, fhir, 1, Some(old)).await;
            let person = owner(&v2.pix, HOSPITAL_DOMAIN, "H-1").await;
            // The new period is sent twice, as each message of the patient does.
            hospital(&v2, fhir, 2, Some(new)).await;
            hospital(&v2, fhir, 3, Some(new)).await;
            let mut clock = Clock::of(&v2.pix);
            for (day, valid) in [BEFORE, NEW_YEAR, BEGUN].into_iter().zip(days) {
                clock.to(at(day)).await;
                let persons = if valid { person.as_slice() } else { &[] };
                let when = format!("{day}, {old} and {new}, ITI-104 {fhir}");
                found(&v2.pix, persons, &when).await;
            }
        }
    }
}

#[tokio::test]
async fn a_number_a_message_does_not_list_leaves_the_record_with_its_next_period() {
    if !e2e_enabled() {
        return;
    }
    for fhir in [true, false] {
        let v2 = started().await;
        hospital(&v2, fhir, 1, Some(CARD)).await;
        hospital(&v2, fhir, 2, Some(AHEAD)).await;
        hospital(&v2, fhir, 3, None).await;
        found(&v2.pix, &[], "not listed").await;
        Clock::of(&v2.pix).to(at(NEW_YEAR)).await;
        found(&v2.pix, &[], "after New Year").await;
    }
}

/// Holds that nobody has the number until the later new card begins, and then `person`.
async fn over_until_it_begins(v2: &V2, person: &[String], case: &str) {
    found(&v2.pix, &[], case).await;
    let mut clock = Clock::of(&v2.pix);
    for (day, valid) in [(BEFORE, false), (NEW_YEAR, false), (BEGUN, true)] {
        clock.to(at(day)).await;
        let persons = if valid { person } else { &[] };
        found(&v2.pix, persons, &format!("{day}, {case}")).await;
    }
}

#[tokio::test]
async fn a_carried_number_stated_as_over_beside_its_next_period_is_over_at_once() {
    if !e2e_enabled() {
        return;
    }
    for (fhir, over) in [(true, OVER), (true, OLD), (false, OVER)] {
        for old in ["2010-01-01/", CARD] {
            let v2 = started().await;
            hospital(&v2, fhir, 1, Some(old)).await;
            let person = owner(&v2.pix, HOSPITAL_DOMAIN, "H-1").await;
            found(&v2.pix, &person, old).await;
            let both = format!("{over}+{AFTER_A_GAP}");
            // Each message of the patient lists both.
            hospital(&v2, fhir, 2, Some(&both)).await;
            hospital(&v2, fhir, 3, Some(&both)).await;
            let case = format!("{old} and {both}, ITI-104 {fhir}");
            over_until_it_begins(&v2, &person, &case).await;
        }
    }
}

#[tokio::test]
async fn a_number_stated_as_over_beside_its_next_period_is_over_at_once() {
    if !e2e_enabled() {
        return;
    }
    for (fhir, over) in [(true, OVER), (true, OLD), (false, OVER)] {
        for old in ["2010-01-01/", CARD] {
            let v2 = started().await;
            let both = format!("{over}+{AFTER_A_GAP}");
            let mut person = Vec::new();
            for (recorded, periods) in [("100000", old), ("120000", &both), ("130000", &both)] {
                if fhir {
                    let mut body = patient(FIRST, 0, &Value::Null);
                    body["identifier"] = json!(listed(periods));
                    taken(&v2.pix, 0, &body).await;
                } else {
                    event(&v2, recorded, periods).await;
                }
                if periods == old {
                    person = answered(&v2.pix).await;
                    assert_eq!(1, person.len(), "{old}");
                }
            }
            let case = format!("{old} and {both}, ITI-104 {fhir}");
            over_until_it_begins(&v2, &person, &case).await;
        }
    }
}
