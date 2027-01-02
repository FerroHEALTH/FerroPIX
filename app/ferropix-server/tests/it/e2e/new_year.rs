// SPDX-FileCopyrightText: Cadasto B.V.
// SPDX-License-Identifier: BUSL-1.1

//! Two numbers that follow one another at a change of the year, hour by hour
//! (#1346), behind `FERROPIX_E2E`.
//!
//! FHIR R4 `Period.end` holds the whole day it names and no zone, so for 26 hours
//! nobody can say whether that day is over. A number goes on finding its holder as
//! long as it may be valid. The cases ask ITI-83, ITI-78 and ITI-119 at each hour, and
//! move the clock by setting every moment the store noted back.
//!
//! Every name, date and identifier is synthetic.
#![expect(
    clippy::disallowed_types,
    reason = "the test seam: the bodies and answers are JSON values"
)]

use std::collections::BTreeSet;

use ferropix_server::feed::ended;
use ferropix_server::hl7v2::cursor::Cursors;
use ferropix_testkit::containers::e2e_enabled;
use ferropix_testkit::synthetic::{HOSPITAL_DOMAIN, LABORATORY_DOMAIN};
use http::{Method, StatusCode, header};
use jiff::{Timestamp, ToSpan as _};
use serde_json::{Value, json};

use super::hl7v2::{V2, adt, bsn_cx, code, pdq_query, pid_identifiers, pix_query};
use super::match_identifiers::{graded, matched};
use super::periods::{fed, valid};
use super::pixm::{Answer, Harness, synthetic_seeds};
use super::undone::owner;
use super::{BSN_SYSTEM, assert_blocks_mirror, bsn};

/// The clock of the periods a store holds.
pub(super) struct Clock<'h> {
    harness: &'h Harness,
    now: Timestamp,
}

impl<'h> Clock<'h> {
    /// Returns the clock of `harness`, at the present moment.
    pub(super) fn of(harness: &'h Harness) -> Self {
        Self {
            harness,
            now: Timestamp::now(),
        }
    }

    /// Moves it to `moment`, and lets the pass do what is due by then.
    pub(super) async fn to(&mut self, moment: Timestamp) {
        self.before_the_pass(moment).await;
        ended::step(&self.harness.store).await.expect("a step");
    }

    /// Moves it to `moment`, at which the pass has not run yet.
    pub(super) async fn before_the_pass(&mut self, moment: Timestamp) {
        let seconds = moment.duration_since(self.now).as_secs();
        for statement in [
            "UPDATE pix.identifier_period
             SET from_at = from_at - $1::bigint * interval '1 second',
                 over_at = over_at - $1::bigint * interval '1 second',
                 doubt_at = doubt_at - $1::bigint * interval '1 second',
                 due_at = due_at - $1::bigint * interval '1 second'",
            "UPDATE pix.identifier_ahead
             SET from_at = from_at - $1::bigint * interval '1 second',
                 over_at = over_at - $1::bigint * interval '1 second',
                 doubt_at = doubt_at - $1::bigint * interval '1 second',
                 due_at = due_at - $1::bigint * interval '1 second'",
            "UPDATE pix.source_record
             SET own_from_at = own_from_at - $1::bigint * interval '1 second',
                 own_doubt_at = own_doubt_at - $1::bigint * interval '1 second',
                 own_over_at = own_over_at - $1::bigint * interval '1 second'
             WHERE own_period IS NOT NULL",
        ] {
            sqlx::query(statement)
                .bind(seconds)
                .execute(self.harness.store.pool())
                .await
                .expect("the clock moves");
        }
        self.now = moment;
    }
}

/// The half hours from `from` to `to`, an hour apart.
fn hours(from: &str, to: &str) -> Vec<Timestamp> {
    let (from, to) = (at(from), at(to));
    from.series(1.hour())
        .take_while(|hour| *hour <= to)
        .collect()
}

pub(super) fn at(moment: &str) -> Timestamp {
    moment.parse().expect("an instant")
}

/// The patients ITI-78 finds by the BSN at `index`.
pub(super) async fn searched(harness: &Harness, index: usize) -> BTreeSet<String> {
    let uri = format!(
        "/fhir/Patient?identifier={BSN_SYSTEM}%7C{}",
        bsn(index).expose()
    );
    let answer = harness
        .send(Method::GET, &uri, Some(&harness.consumer()), &[], None)
        .await;
    assert_eq!(StatusCode::OK, answer.status, "{}", answer.body);
    answer.json()["entry"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|entry| entry["resource"]["resourceType"] == "Patient")
        .filter_map(|entry| Some(format!("Patient/{}", entry["resource"]["id"].as_str()?)))
        .collect()
}

/// ITI-83 for the BSN at `index`.
pub(super) async fn asked(harness: &Harness, index: usize) -> Answer {
    harness.pix_get(BSN_SYSTEM, bsn(index).expose(), &[]).await
}

/// Holds that ITI-83 and ITI-78 find `person`, and no other, by the BSN at `index`
/// when it is `valid`, and nobody else.
async fn assert_finds(
    harness: &Harness,
    index: usize,
    person: &[String],
    valid: bool,
    hour: Timestamp,
) {
    let answer = asked(harness, index).await;
    let found = searched(harness, index).await;
    if valid {
        assert_eq!(StatusCode::OK, answer.status, "{hour}: {}", answer.body);
        assert_eq!(person, answer.target_ids(), "{hour}");
        assert_eq!(
            person.iter().cloned().collect::<BTreeSet<_>>(),
            found,
            "{hour}"
        );
    } else {
        assert_eq!(
            StatusCode::NOT_FOUND,
            answer.status,
            "{hour}: {}",
            answer.body
        );
        assert_eq!(BTreeSet::new(), found, "{hour}");
    }
}

/// How ITI-119 grades the patients it answers for Mira with the BSN at `index`, those that
/// match for `certain` alone when asked.
pub(super) async fn graded_by(harness: &Harness, index: usize, certain: bool) -> Vec<String> {
    let mira = json!({
        "resourceType": "Patient",
        "identifier": [{"system": BSN_SYSTEM, "value": bsn(index).expose()}],
        "name": [{"family": "Zandvliet", "given": ["Mira"]}],
        "gender": "female",
        "birthDate": "1950-01-02"
    });
    graded(&matched(harness, &mira, certain).await)
        .into_iter()
        .map(|(grade, _)| grade)
        .collect()
}

/// Feeds the hospital's `H-1` with the BSN at `old` until `last` and the one at `new`
/// from `first`.
async fn renumbered(harness: &Harness, (old, last): (usize, &str), (new, first): (usize, &str)) {
    let numbers = [
        valid(BSN_SYSTEM, bsn(old).expose(), &json!({"end": last})),
        valid(BSN_SYSTEM, bsn(new).expose(), &json!({"start": first})),
    ];
    let told = fed(harness, (HOSPITAL_DOMAIN, "H-1", "Mira"), &numbers).await;
    assert!(told.is_empty(), "both are kept: {told:?}");
}

/// Changes the time zone of the BSNs, `null` for none, and returns the answer.
pub(super) async fn zoned(harness: &Harness, zone: impl Into<Value>) -> Answer {
    let id: String =
        sqlx::query_scalar("SELECT id::text FROM pix.identifier_domain WHERE system = $1")
            .bind(BSN_SYSTEM)
            .fetch_one(harness.store.pool())
            .await
            .expect("the domain reads");
    let body = json!({"time_zone": zone.into(), "reason": "the numbers are given out there"});
    harness
        .send(
            Method::PATCH,
            &format!("/operator/domains/{id}"),
            Some(&harness.admin()),
            &[(header::CONTENT_TYPE, "application/json")],
            Some(body.to_string()),
        )
        .await
}

#[tokio::test]
async fn at_new_year_a_patient_is_found_at_every_hour_by_the_old_number_the_new_one_or_both() {
    if !e2e_enabled() {
        return;
    }
    let harness = Harness::start(synthetic_seeds()).await;
    renumbered(&harness, (0, "2999-12-31"), (1, "3000-01-01")).await;
    let person = owner(&harness, HOSPITAL_DOMAIN, "H-1").await;
    let mut clock = Clock::of(&harness);
    for hour in hours("2999-12-31T07:30:00Z", "3000-01-01T14:30:00Z") {
        clock.to(hour).await;
        let old = hour < at("3000-01-01T12:00:00Z");
        let new = hour >= at("2999-12-31T10:00:00Z");
        assert!(old || new, "{hour}: found by one of them");
        assert_finds(&harness, 0, &person, old, hour).await;
        assert_finds(&harness, 1, &person, new, hour).await;
        for (index, valid) in [(0, old), (1, new)].into_iter().filter(|(_, valid)| *valid) {
            // While both are held neither is the patient's one number, so ITI-119 answers
            // the patient for a review.
            let grade = if old && new { "possible" } else { "certain" };
            assert_eq!(
                vec![grade],
                graded_by(&harness, index, false).await,
                "{hour}: {valid}"
            );
        }
    }
    assert_blocks_mirror(harness.store.pool(), "a change of numbers").await;
}

#[tokio::test]
async fn at_new_year_a_number_that_passes_to_a_patient_who_is_known_finds_neither_alone_in_doubt() {
    if !e2e_enabled() {
        return;
    }
    let harness = Harness::start(synthetic_seeds()).await;
    let number = bsn(0);
    let last = [valid(
        BSN_SYSTEM,
        number.expose(),
        &json!({"end": "2999-12-31"}),
    )];
    fed(&harness, (HOSPITAL_DOMAIN, "H-1", "Mira"), &last).await;
    let first = [valid(
        BSN_SYSTEM,
        number.expose(),
        &json!({"start": "3000-01-01"}),
    )];
    fed(&harness, (LABORATORY_DOMAIN, "L-1", "Ilse"), &first).await;
    let before = owner(&harness, HOSPITAL_DOMAIN, "H-1").await;
    let after = owner(&harness, LABORATORY_DOMAIN, "L-1").await;
    assert_ne!(before, after, "two patients");
    let mut clock = Clock::of(&harness);
    for hour in hours("2999-12-31T07:30:00Z", "3000-01-01T14:30:00Z") {
        clock.to(hour).await;
        if hour < at("2999-12-31T10:00:00Z") {
            assert_finds(&harness, 0, &before, true, hour).await;
        } else if hour < at("3000-01-01T12:00:00Z") {
            let answer = asked(&harness, 0).await;
            assert_eq!(
                StatusCode::CONFLICT,
                answer.status,
                "{hour}: {}",
                answer.body
            );
            let both: BTreeSet<String> = before.iter().chain(&after).cloned().collect();
            assert_eq!(both, searched(&harness, 0).await, "{hour}");
        } else {
            assert_finds(&harness, 0, &after, true, hour).await;
        }
    }
    assert_eq!(before, owner(&harness, HOSPITAL_DOMAIN, "H-1").await);
    assert_eq!(after, owner(&harness, LABORATORY_DOMAIN, "L-1").await);
}

#[tokio::test]
async fn at_new_year_a_number_whose_next_holder_is_not_known_finds_the_old_one_to_its_last_moment()
{
    if !e2e_enabled() {
        return;
    }
    let harness = Harness::start(synthetic_seeds()).await;
    let last = [valid(
        BSN_SYSTEM,
        bsn(0).expose(),
        &json!({"end": "2999-12-31"}),
    )];
    fed(&harness, (HOSPITAL_DOMAIN, "H-1", "Mira"), &last).await;
    let person = owner(&harness, HOSPITAL_DOMAIN, "H-1").await;
    let mut clock = Clock::of(&harness);
    for hour in hours("2999-12-31T22:30:00Z", "3000-01-01T14:30:00Z") {
        clock.to(hour).await;
        let valid = hour < at("3000-01-01T12:00:00Z");
        assert_finds(&harness, 0, &person, valid, hour).await;
    }
}

#[tokio::test]
async fn in_a_domain_with_a_time_zone_the_numbers_change_at_one_moment_in_winter_and_in_summer() {
    if !e2e_enabled() {
        return;
    }
    let harness = Harness::start(synthetic_seeds()).await;
    let answer = zoned(&harness, "Europe/Amsterdam").await;
    assert_eq!(StatusCode::OK, answer.status, "{}", answer.body);
    assert_eq!("Europe/Amsterdam", answer.json()["time_zone"]);
    let mut clock = Clock::of(&harness);
    renumbered(&harness, (0, "2999-12-31"), (1, "3000-01-01")).await;
    let person = owner(&harness, HOSPITAL_DOMAIN, "H-1").await;
    for hour in hours("2999-12-31T09:30:00Z", "3000-01-01T12:30:00Z") {
        clock.to(hour).await;
        let old = hour < at("2999-12-31T23:00:00Z");
        assert_finds(&harness, 0, &person, old, hour).await;
        assert_finds(&harness, 1, &person, !old, hour).await;
    }

    let harness = Harness::start(synthetic_seeds()).await;
    assert_eq!(
        StatusCode::OK,
        zoned(&harness, "Europe/Amsterdam").await.status
    );
    let mut clock = Clock::of(&harness);
    renumbered(&harness, (0, "2999-06-30"), (1, "2999-07-01")).await;
    let person = owner(&harness, HOSPITAL_DOMAIN, "H-1").await;
    for hour in hours("2999-06-30T19:30:00Z", "2999-07-01T01:30:00Z") {
        clock.to(hour).await;
        let old = hour < at("2999-06-30T22:00:00Z");
        assert_finds(&harness, 0, &person, old, hour).await;
        assert_finds(&harness, 1, &person, !old, hour).await;
    }
}

/// Feeds the hospital's `H-1` with the BSN at `0` for each of `periods`, in one message.
async fn renewed(harness: &Harness, periods: &[Value]) {
    let numbers: Vec<Value> = periods
        .iter()
        .map(|period| valid(BSN_SYSTEM, bsn(0).expose(), period))
        .collect();
    fed(harness, (HOSPITAL_DOMAIN, "H-1", "Mira"), &numbers).await;
}

#[tokio::test]
async fn at_new_year_a_number_renewed_in_one_message_finds_its_patient_at_every_hour() {
    if !e2e_enabled() {
        return;
    }
    let harness = Harness::start(synthetic_seeds()).await;
    let years = [json!({"end": "2999-12-31"}), json!({"start": "3000-01-01"})];
    renewed(&harness, &years).await;
    let person = owner(&harness, HOSPITAL_DOMAIN, "H-1").await;
    let mut clock = Clock::of(&harness);
    for hour in hours("2999-12-31T07:30:00Z", "3000-01-01T14:30:00Z") {
        clock.to(hour).await;
        assert_finds(&harness, 0, &person, true, hour).await;
    }
    assert_blocks_mirror(harness.store.pool(), "a renewed number").await;
}

#[tokio::test]
async fn a_number_renewed_before_its_old_period_ends_finds_its_patient_after_it() {
    if !e2e_enabled() {
        return;
    }
    let harness = Harness::start(synthetic_seeds()).await;
    let named = zoned(&harness, "Europe/Amsterdam").await;
    assert_eq!(StatusCode::OK, named.status, "{}", named.body);
    let cards = [
        json!({"end": "2999-12-31"}),
        json!({"start": "2999-12-15", "end": "3000-12-31"}),
    ];
    renewed(&harness, &cards).await;
    let person = owner(&harness, HOSPITAL_DOMAIN, "H-1").await;
    let mut clock = Clock::of(&harness);
    for (day, valid) in [
        ("2999-12-14T12:00:00Z", true),
        ("2999-12-16T12:00:00Z", true),
        ("2999-12-31T22:30:00Z", true),
        ("2999-12-31T23:30:00Z", true),
        ("3000-06-01T12:00:00Z", true),
        ("3000-12-31T23:30:00Z", false),
    ] {
        clock.to(at(day)).await;
        assert_finds(&harness, 0, &person, valid, at(day)).await;
    }
}

#[tokio::test]
async fn an_end_moved_to_a_later_day_after_it_came_finds_the_patient_again() {
    if !e2e_enabled() {
        return;
    }
    let harness = Harness::start(synthetic_seeds()).await;
    renewed(&harness, &[json!({"end": "2999-12-31"})]).await;
    let person = owner(&harness, HOSPITAL_DOMAIN, "H-1").await;
    let mut clock = Clock::of(&harness);
    let after = at("3000-01-02T12:00:00Z");
    clock.to(after).await;
    assert_finds(&harness, 0, &person, false, after).await;
    renewed(&harness, &[json!({"end": "3001-12-31"})]).await;
    assert_finds(&harness, 0, &person, true, after).await;
}

#[tokio::test]
async fn when_the_clocks_change_after_a_message_its_offset_finds_no_patient_alone_in_doubt() {
    if !e2e_enabled() {
        return;
    }
    let v2 = Box::pin(V2::start(Cursors::default())).await;
    // Sent in summer time, of a change in winter: 23:00 UTC, and 22:00 at the offset sent.
    for (control, own, dates, index, born) in [
        ("C-1", "H-1", "^^^^29991231", 0, "19800229"),
        ("C-2", "H-2", "^^^30000101", 3, "19700101"),
    ] {
        let pid3 = format!("{own}^^^HOSP~{}{dates}", bsn_cx(0));
        let message = adt("A01", control, &pid3, index, born);
        let sent = message.replacen("|20261025100000|", "|20260725100000+0200|", 1);
        assert_ne!(message, sent, "MSH-7 names an offset");
        assert_eq!("AA", code(&v2.send(&sent).await));
    }
    let before = owner(&v2.pix, HOSPITAL_DOMAIN, "H-1").await;
    let after = owner(&v2.pix, HOSPITAL_DOMAIN, "H-2").await;
    assert_ne!(before, after, "two patients");
    let mut clock = Clock::of(&v2.pix);
    for hour in hours("2999-12-31T19:30:00Z", "3000-01-01T01:30:00Z") {
        clock.to(hour).await;
        if hour < at("2999-12-31T21:00:00Z") {
            assert_finds(&v2.pix, 0, &before, true, hour).await;
        } else if hour < at("2999-12-31T23:00:00Z") {
            let answer = asked(&v2.pix, 0).await;
            assert_eq!(
                StatusCode::CONFLICT,
                answer.status,
                "{hour}: {}",
                answer.body
            );
        } else {
            assert_finds(&v2.pix, 0, &after, true, hour).await;
        }
    }
}

#[tokio::test]
async fn a_time_zone_is_cleared_and_a_change_tells_how_many_numbers_keep_their_moment() {
    if !e2e_enabled() {
        return;
    }
    let harness = Harness::start(synthetic_seeds()).await;
    let named = zoned(&harness, "Europe/Amsterdam").await.json();
    assert_eq!(
        json!(0),
        named["moments_kept"],
        "no number has a day to come"
    );
    renumbered(&harness, (0, "2999-12-31"), (1, "3000-01-01")).await;
    let cleared = zoned(&harness, Value::Null).await;
    assert_eq!(StatusCode::OK, cleared.status, "{}", cleared.body);
    let cleared = cleared.json();
    assert_eq!(Value::Null, cleared["time_zone"], "none is named");
    assert_eq!(
        json!(2),
        cleared["moments_kept"],
        "the old number and the new"
    );
    assert_eq!(Value::Null, zoned_of(&harness).await);
}

#[tokio::test]
async fn the_time_zone_of_a_domain_leads_the_offset_of_the_message() {
    if !e2e_enabled() {
        return;
    }
    let v2 = Box::pin(V2::start(Cursors::default())).await;
    for none in ["Amsterdam", "europe/amsterdam", "+01:00", ""] {
        let refused = zoned(&v2.pix, none).await;
        assert_eq!(
            StatusCode::BAD_REQUEST,
            refused.status,
            "{none}: {}",
            refused.body
        );
    }
    let answer = zoned(&v2.pix, "Europe/Amsterdam").await;
    assert_eq!(StatusCode::OK, answer.status, "{}", answer.body);
    // Sent in summer time, of a last day in winter.
    let pid3 = format!("H-1^^^HOSP~{}^^^^29991231", bsn_cx(0));
    let message = adt("A01", "V-1", &pid3, 0, "19800229");
    let zoned = message.replacen("|20261025100000|", "|20260725100000+0200|", 1);
    assert_ne!(message, zoned, "MSH-7 names a zone");
    assert_eq!("AA", code(&v2.send(&zoned).await));
    let over: String = sqlx::query_scalar(
        "SELECT to_char(over_at AT TIME ZONE 'UTC', 'YYYY-MM-DD HH24:MI') FROM pix.identifier_period",
    )
    .fetch_one(v2.pix.store.pool())
    .await
    .expect("the end reads");
    assert_eq!("2999-12-31 23:00", over);
    let read: Value = zoned_of(&v2.pix).await;
    assert_eq!("Europe/Amsterdam", read, "the listing names it");
}

/// The time zone the operator API lists for the BSNs.
async fn zoned_of(harness: &Harness) -> Value {
    let listed = harness
        .send(
            Method::GET,
            "/operator/domains",
            Some(&harness.steward()),
            &[],
            None,
        )
        .await
        .json();
    listed["domains"]
        .as_array()
        .into_iter()
        .flatten()
        .find(|domain| domain["system"] == BSN_SYSTEM)
        .expect("the domain is listed")["time_zone"]
        .clone()
}

/// The patients whose numbers change at one midnight, more than one step of the pass takes.
const MANY: usize = 70;

/// Half an hour after the year began in Amsterdam.
const BEGUN: &str = "2999-12-31T23:30:00Z";

/// The BSNs ITI-83 answers for the hospital's `value`.
async fn numbers_of(harness: &Harness, value: &str) -> Vec<String> {
    let answer = harness.pix_get(HOSPITAL_DOMAIN, value, &[BSN_SYSTEM]).await;
    assert_eq!(StatusCode::OK, answer.status, "{}", answer.body);
    answer.json()["parameter"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|parameter| parameter["name"] == "targetIdentifier")
        .filter_map(|parameter| {
            let value = parameter["valueIdentifier"]["value"].as_str()?;
            Some(value.to_owned())
        })
        .collect()
}

#[tokio::test]
async fn many_numbers_that_begin_at_one_midnight_find_their_patients_before_the_pass_has_run() {
    if !e2e_enabled() {
        return;
    }
    let harness = Harness::start(synthetic_seeds()).await;
    let named = zoned(&harness, "Europe/Amsterdam").await;
    assert_eq!(StatusCode::OK, named.status, "{}", named.body);
    let mut persons = Vec::new();
    for patient in 0..MANY {
        // Every other number is renewed, and the rest are changed.
        let next = if patient % 2 == 0 {
            patient
        } else {
            MANY + patient
        };
        let numbers = [
            valid(
                BSN_SYSTEM,
                bsn(patient).expose(),
                &json!({"end": "2999-12-31"}),
            ),
            valid(
                BSN_SYSTEM,
                bsn(next).expose(),
                &json!({"start": "3000-01-01"}),
            ),
        ];
        let own = format!("H-{patient}");
        let given = format!("Mira{patient}");
        fed(&harness, (HOSPITAL_DOMAIN, &own, &given), &numbers).await;
        persons.push((
            own.clone(),
            next,
            owner(&harness, HOSPITAL_DOMAIN, &own).await,
        ));
    }
    let mut clock = Clock::of(&harness);
    clock.before_the_pass(at(BEGUN)).await;
    for passed in [false, true] {
        for (patient, (own, next, person)) in persons.iter().enumerate() {
            assert_finds(&harness, *next, person, true, at(BEGUN)).await;
            if *next != patient {
                assert_finds(&harness, patient, person, false, at(BEGUN)).await;
            }
            assert_eq!(
                vec![bsn(*next).expose().to_owned()],
                numbers_of(&harness, own).await,
                "{own}: the number of today, the pass has run: {passed}"
            );
        }
        while ended::step(&harness.store)
            .await
            .expect("a step")
            .is_some_and(|wait| wait.is_zero())
        {}
    }
    assert_blocks_mirror(harness.store.pool(), "many numbers that began").await;
}

#[tokio::test]
async fn a_number_that_begins_is_a_certain_match_before_the_pass_has_run() {
    if !e2e_enabled() {
        return;
    }
    let harness = Harness::start(synthetic_seeds()).await;
    let named = zoned(&harness, "Europe/Amsterdam").await;
    assert_eq!(StatusCode::OK, named.status, "{}", named.body);
    renumbered(&harness, (0, "2999-12-31"), (1, "3000-01-01")).await;
    let mut clock = Clock::of(&harness);
    clock.before_the_pass(at("2999-12-31T22:30:00Z")).await;
    assert_eq!(vec!["certain"], graded_by(&harness, 0, true).await);
    assert_eq!(vec!["possible"], graded_by(&harness, 1, false).await);
    clock.before_the_pass(at(BEGUN)).await;
    for passed in [false, true] {
        assert_eq!(
            vec!["certain"],
            graded_by(&harness, 1, true).await,
            "the number of today, the pass has run: {passed}"
        );
        assert_eq!(
            vec!["possible"],
            graded_by(&harness, 0, false).await,
            "the number that is over, the pass has run: {passed}"
        );
        ended::step(&harness.store).await.expect("a step");
    }
}

#[tokio::test]
async fn a_number_that_begins_for_another_patient_finds_that_one_alone_before_the_pass_has_run() {
    if !e2e_enabled() {
        return;
    }
    let harness = Harness::start(synthetic_seeds()).await;
    let named = zoned(&harness, "Europe/Amsterdam").await;
    assert_eq!(StatusCode::OK, named.status, "{}", named.body);
    for (domain, own, given, period) in [
        (HOSPITAL_DOMAIN, "H-1", "Mira", json!({"end": "2999-12-31"})),
        (
            LABORATORY_DOMAIN,
            "L-1",
            "Ilse",
            json!({"start": "3000-01-01"}),
        ),
    ] {
        let number = [valid(BSN_SYSTEM, bsn(0).expose(), &period)];
        fed(&harness, (domain, own, given), &number).await;
    }
    let before = owner(&harness, HOSPITAL_DOMAIN, "H-1").await;
    let after = owner(&harness, LABORATORY_DOMAIN, "L-1").await;
    assert_ne!(before, after, "two patients");
    let mut clock = Clock::of(&harness);
    let last = at("2999-12-31T22:30:00Z");
    clock.before_the_pass(last).await;
    assert_finds(&harness, 0, &before, true, last).await;
    clock.before_the_pass(at(BEGUN)).await;
    assert_finds(&harness, 0, &after, true, at(BEGUN)).await;
    assert_eq!(Vec::<String>::new(), numbers_of(&harness, "H-1").await);
}

#[tokio::test]
async fn in_hl7_v2_a_number_that_begins_finds_its_patient_before_the_pass_has_run() {
    if !e2e_enabled() {
        return;
    }
    let v2 = Box::pin(V2::start(Cursors::default())).await;
    let named = zoned(&v2.pix, "Europe/Amsterdam").await;
    assert_eq!(StatusCode::OK, named.status, "{}", named.body);
    let pid3 = format!(
        "H-1^^^HOSP~{}^^^^29991231~{}^^^30000101",
        bsn_cx(0),
        bsn_cx(1)
    );
    let answer = v2.send(&adt("A01", "B-1", &pid3, 0, "19800229")).await;
    assert_eq!("AA", code(&answer), "{answer}");
    let mut clock = Clock::of(&v2.pix);
    clock.before_the_pass(at(BEGUN)).await;
    let hospital = format!("{HOSPITAL_DOMAIN}|H-1");
    let begun = format!("{BSN_SYSTEM}|{}", bsn(1).expose());
    let iti_9 = v2.send(&pix_query("B-2", &bsn_cx(1), "")).await;
    let iti_21 = format!(
        "@PID.3.1^{}~@PID.3.4.2^{BSN_SYSTEM}~@PID.3.4.3^URI",
        bsn(1).expose()
    );
    let iti_21 = v2
        .send(&pdq_query("B-3", "T-3", &iti_21, "", "", None))
        .await;
    for answer in [iti_9, iti_21] {
        assert_eq!("AA", code(&answer), "{answer}");
        let found = pid_identifiers(&answer);
        assert_eq!(1, found.len(), "one patient: {answer}");
        assert!(found[0].contains(&hospital), "{answer}");
        assert!(
            !found[0].contains(&format!("{BSN_SYSTEM}|{}", bsn(0).expose())),
            "the old number is over: {answer}"
        );
        // ITI-9 may leave out the number asked by.
        assert!(found[0].contains(&begun) || found[0].len() == 1, "{answer}");
    }
}
