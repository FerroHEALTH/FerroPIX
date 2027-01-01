// SPDX-FileCopyrightText: Cadasto B.V.
// SPDX-License-Identifier: BUSL-1.1

//! Whose record a message means that is fed under a number two patients had (#1374),
//! behind `FERROPIX_E2E`. No patient is ever written over another: a message that does
//! not say whose it is begins a patient of its own, which a steward is shown, or is
//! refused, and its Source is told either way. No specification governs this: our own
//! design.
//!
//! Mira has the number at `0` until 31 January 2020 and Ilse from 1 February. Every name,
//! date and identifier is synthetic.
#![expect(
    clippy::disallowed_types,
    reason = "the test seam: the bodies and answers are JSON values"
)]

use ferropix_server::feed::unclear::Unclear;
use ferropix_server::hl7v2::cursor::Cursors;
use ferropix_testkit::containers::e2e_enabled;
use ferropix_testkit::synthetic::HOSPITAL_DOMAIN;
use http::{Method, StatusCode};
use serde_json::{Value, json};

use super::decisions::{candidate, queue};
use super::feeds::condition;
use super::hl7v2::left_out::told;
use super::hl7v2::{V2, adt, bsn_cx, code};
use super::leak::without_ids;
use super::one_number::removed;
use super::own_number::{ended, named, number_of, reference};
use super::periods::valid;
use super::pixm::{Answer, Harness, synthetic_seeds};
use super::told::warned;
use super::undone::owner;
use super::{BSN_SYSTEM, assert_blocks_mirror, bsn};

/// The period of the next holder.
fn next() -> Value {
    json!({"start": "2020-02-01"})
}

/// The period of the former holder with its first day.
fn whole() -> Value {
    json!({"start": "2019-01-01", "end": "2020-01-31"})
}

/// The number at `0`, valid for each of `periods`.
fn listed(periods: &[Value]) -> Vec<Value> {
    let number = bsn(0);
    periods
        .iter()
        .map(|period| valid(BSN_SYSTEM, number.expose(), period))
        .collect()
}

/// Mira, with the number for each of `periods`.
fn mira(periods: &[Value]) -> Value {
    json!({
        "resourceType": "Patient",
        "identifier": listed(periods),
        "name": [{"family": "Zandvliet", "given": ["Mira"]}],
        "gender": "female",
        "birthDate": "1950-01-02"
    })
}

/// Ilse, with the number for each of `periods`.
fn ilse(periods: &[Value]) -> Value {
    with(
        &mira(periods),
        &json!({"name": [{"family": "Zandvliet", "given": ["Ilse"]}], "birthDate": "1987-11-30"}),
    )
}

/// `patient` with the elements of `changed` in place of its own.
fn with(patient: &Value, changed: &Value) -> Value {
    let mut patient = patient.clone();
    for (name, value) in changed.as_object().expect("elements") {
        patient[name] = value.clone();
    }
    patient
}

/// The answer to `patient` fed under the number at `index`.
async fn sent_under(harness: &Harness, index: usize, patient: &Value) -> Answer {
    let body = serde_json::from_value(patient.clone()).expect("a patient");
    harness.feed(BSN_SYSTEM, bsn(index).expose(), &body).await
}

/// Feeds `patient` under the number at `0`, and returns the types of the warnings.
async fn taken(harness: &Harness, patient: &Value) -> Vec<String> {
    let warnings = heard(harness, patient).await;
    warnings.into_iter().map(|(_, kind)| kind).collect()
}

/// Feeds `patient` under the number at `0`, and returns the warnings.
async fn heard(harness: &Harness, patient: &Value) -> Vec<(String, String)> {
    let answer = sent_under(harness, 0, patient).await;
    assert!(answer.status.is_success(), "{}", answer.body);
    warned(&answer.json()["issue"])
}

/// The warnings for a change of `places`, which say who the patient is.
fn changed(places: &[&str]) -> Vec<(String, String)> {
    let told = |place: &&str| ((*place).to_owned(), String::from("business-rule"));
    places.iter().map(told).collect()
}

/// Holds that `answer` is the refusal that says `why`.
fn refused(answer: &Answer, why: Unclear) {
    assert_eq!(
        StatusCode::UNPROCESSABLE_ENTITY,
        answer.status,
        "{}",
        answer.body
    );
    let issue = &answer.json()["issue"][0];
    assert_eq!("business-rule", issue["code"]);
    assert_eq!(why.in_fhir(), issue["diagnostics"]);
}

/// How many records the store holds.
async fn records(harness: &Harness) -> i64 {
    sqlx::query_scalar("SELECT count(*) FROM pix.source_record")
        .fetch_one(harness.store.pool())
        .await
        .expect("the records count")
}

/// A server with Mira, whose number is over, and Ilse, who has it now.
async fn passed_on() -> Harness {
    let harness = Harness::start(synthetic_seeds()).await;
    taken(&harness, &mira(&[ended()])).await;
    taken(&harness, &ilse(&[next()])).await;
    harness
}

/// Holds that Ilse is as she was fed and found by the number.
async fn ilse_stands(harness: &Harness) {
    let ilse = named(harness, "Ilse").await;
    assert_eq!("1987-11-30", ilse["birthDate"]);
    assert_eq!(Value::Null, ilse["deceasedBoolean"]);
    assert_eq!(
        reference(&ilse),
        owner(harness, BSN_SYSTEM, bsn(0).expose()).await
    );
}

#[tokio::test]
async fn a_late_death_of_the_former_holder_is_written_on_no_other_patient() {
    if !e2e_enabled() {
        return;
    }
    let harness = passed_on().await;
    let dead = json!({"deceasedBoolean": true});
    let number = json!({"system": BSN_SYSTEM, "value": bsn(0).expose()});
    let unsaid = with(&with(&mira(&[]), &dead), &json!({"identifier": [number]}));
    refused(&sent_under(&harness, 0, &unsaid).await, Unclear::Whose);
    ilse_stands(&harness).await;
    assert_eq!(
        Value::Null,
        named(&harness, "Mira").await["deceasedBoolean"]
    );

    taken(&harness, &with(&mira(&[ended()]), &dead)).await;
    ilse_stands(&harness).await;
    let mira = named(&harness, "Mira").await;
    assert_eq!(
        json!(true),
        mira["deceasedBoolean"],
        "her period says whose it is"
    );
    assert_eq!("old", number_of(&mira)["use"]);
    assert_eq!(2, records(&harness).await);
    assert_blocks_mirror(harness.store.pool(), "a former holder revised").await;
}

#[tokio::test]
async fn a_removal_of_a_number_that_passed_on_removes_nobody() {
    if !e2e_enabled() {
        return;
    }
    let harness = passed_on().await;
    let uri = format!("/fhir/Patient?{}", condition(BSN_SYSTEM, bsn(0).expose()));
    let answer = harness
        .send(Method::DELETE, &uri, Some(&harness.source()), &[], None)
        .await;
    refused(&answer, Unclear::Removal);
    ilse_stands(&harness).await;
}

#[tokio::test]
async fn an_end_of_the_next_holder_that_has_come_is_not_the_former_holders() {
    if !e2e_enabled() {
        return;
    }
    let harness = Harness::start(synthetic_seeds()).await;
    taken(&harness, &mira(&[ended()])).await;
    let backlog = json!({"start": "2020-02-01", "end": "2021-01-31"});
    taken(&harness, &ilse(&[backlog])).await;
    assert_eq!("1950-01-02", named(&harness, "Mira").await["birthDate"]);
    assert_eq!("1987-11-30", named(&harness, "Ilse").await["birthDate"]);
    assert_eq!(2, records(&harness).await);
}

#[tokio::test]
async fn the_next_holder_sent_before_the_first_day_is_refused() {
    if !e2e_enabled() {
        return;
    }
    let harness = Harness::start(synthetic_seeds()).await;
    taken(&harness, &mira(&[json!({"end": "2999-12-31"})])).await;
    let ahead = ilse(&[json!({"start": "3000-01-01"})]);
    refused(&sent_under(&harness, 0, &ahead).await, Unclear::Early);
    let found = named(&harness, "Mira").await;
    assert_eq!("1950-01-02", found["birthDate"]);
    assert_eq!(
        reference(&found),
        owner(&harness, BSN_SYSTEM, bsn(0).expose()).await
    );
    let renewed = mira(&[json!({"start": "3000-01-01"})]);
    taken(&harness, &renewed).await;
    assert_eq!(1, records(&harness).await, "her own next period is hers");
}

/// The number at `0` without a period.
fn undated() -> Value {
    json!([{"system": BSN_SYSTEM, "value": bsn(0).expose()}])
}

#[tokio::test]
async fn the_next_holder_is_not_written_over_one_who_was_sent_without_a_last_day() {
    if !e2e_enabled() {
        return;
    }
    let harness = Harness::start(synthetic_seeds()).await;
    let present = with(&mira(&[]), &json!({"identifier": undated()}));
    taken(&harness, &present).await;
    let unsaid = with(&ilse(&[]), &json!({"identifier": undated()}));
    for next in [ilse(&[next()]), unsaid] {
        refused(&sent_under(&harness, 0, &next).await, Unclear::Another);
        assert_eq!(1, records(&harness).await);
        let found = named(&harness, "Mira").await;
        assert_eq!("1950-01-02", found["birthDate"]);
        assert_eq!(
            reference(&found),
            owner(&harness, BSN_SYSTEM, bsn(0).expose()).await
        );
    }

    taken(&harness, &mira(&[ended()])).await;
    assert_eq!(
        vec!["business-rule"],
        taken(&harness, &ilse(&[next()])).await
    );
    ilse_stands(&harness).await;
    assert_eq!("1950-01-02", named(&harness, "Mira").await["birthDate"]);
    assert_eq!(1, queue(&harness, "").await.total, "the steward sees both");
}

#[tokio::test]
async fn a_correction_of_one_patient_is_taken_and_of_name_and_birth_year_in_two_requests() {
    if !e2e_enabled() {
        return;
    }
    let harness = Harness::start(synthetic_seeds()).await;
    let present = with(&mira(&[]), &json!({"identifier": undated()}));
    taken(&harness, &present).await;
    for (what, change, places) in changes() {
        let told = heard(&harness, &with(&present, &change)).await;
        assert_eq!(changed(places), told, "{what}");
        let back = heard(&harness, &present).await;
        assert_eq!(changed(places), back, "{what}, and back");
    }

    let right = with(&ilse(&[]), &json!({"identifier": undated()}));
    refused(&sent_under(&harness, 0, &right).await, Unclear::Another);
    taken(&harness, &with(&right, &json!({"birthDate": "1950-01-02"}))).await;
    taken(&harness, &right).await;
    assert_eq!(1, records(&harness).await);
    ilse_stands(&harness).await;
}

#[tokio::test]
async fn a_merge_into_an_ended_number_joins_no_other_patient_to_its_former_holder() {
    if !e2e_enabled() {
        return;
    }
    let harness = Harness::start(synthetic_seeds()).await;
    taken(&harness, &mira(&[ended()])).await;
    let numbered = |patient: Value, index: usize| {
        let number = json!({"system": BSN_SYSTEM, "value": bsn(index).expose()});
        with(&patient, &json!({"identifier": [number]}))
    };
    let replaced = |index: usize| {
        let survivor = json!({"system": BSN_SYSTEM, "value": bsn(0).expose()});
        json!({
            "resourceType": "Patient",
            "active": false,
            "identifier": [{"system": BSN_SYSTEM, "value": bsn(index).expose()}],
            "link": [{"type": "replaced-by", "other": {"identifier": survivor}}]
        })
    };
    for (index, patient) in [(1, ilse(&[])), (2, mira(&[]))] {
        let fed = sent_under(&harness, index, &numbered(patient, index)).await;
        assert!(fed.status.is_success(), "{}", fed.body);
    }
    refused(&sent_under(&harness, 1, &replaced(1)).await, Unclear::Merge);
    let ilse = named(&harness, "Ilse").await;
    assert_eq!(
        reference(&ilse),
        owner(&harness, BSN_SYSTEM, bsn(1).expose()).await,
        "she stands"
    );
    let same = sent_under(&harness, 2, &replaced(2)).await;
    assert_eq!(StatusCode::OK, same.status, "Mira twice: {}", same.body);
}

/// The changes that make one patient look like two, each with the places it is told at.
fn changes() -> [(&'static str, Value, &'static [&'static str]); 5] {
    [
        (
            "a marriage",
            json!({"name": [{"family": "Verschuur", "given": ["Mira"]}]}),
            &[],
        ),
        (
            "a new name and sex",
            json!({"name": [{"family": "Zandvliet", "given": ["Milan"]}], "gender": "male"}),
            &["Patient.name"],
        ),
        (
            "another day of birth",
            json!({"birthDate": "1950-01-20"}),
            &[],
        ),
        (
            "another year of birth",
            json!({"birthDate": "1959-01-02"}),
            &["Patient.birthDate"],
        ),
        (
            "a newborn who gets a name",
            json!({"name": [{"family": "Zandvliet", "given": ["Mirabel"]}]}),
            &["Patient.name"],
        ),
    ]
}

#[tokio::test]
async fn whoever_could_be_one_patient_or_two_waits_for_a_steward_and_the_source_is_told() {
    if !e2e_enabled() {
        return;
    }
    for (what, change, _places) in changes() {
        let harness = Harness::start(synthetic_seeds()).await;
        taken(&harness, &mira(&[ended()])).await;
        let told = taken(&harness, &with(&mira(&[next()]), &change)).await;
        assert_eq!(vec!["business-rule"], told, "{what}: the Source is told");
        assert_eq!(2, records(&harness).await, "{what}");
        let waiting = queue(&harness, "").await;
        assert_eq!(1, waiting.total, "{what}: one pair waits");
        let pair = candidate(&harness, &waiting.rows[0].id).await;
        assert_eq!(
            Some("number_passed_on"),
            pair.evidence.conflicts.first().map(String::as_str),
            "{what}: {:?}",
            pair.evidence.conflicts
        );
        // The next message of the new patient scores the pair again.
        taken(&harness, &with(&mira(&[next()]), &change)).await;
        assert_eq!(1, queue(&harness, "").await.total, "{what}: again");
        let pair = candidate(&harness, &pair.id).await;
        assert!(
            pair.evidence
                .conflicts
                .iter()
                .any(|conflict| conflict == "number_passed_on"),
            "{what}: it keeps its reason: {:?}",
            pair.evidence.conflicts
        );
    }
}

#[tokio::test]
async fn a_number_listed_with_its_old_period_and_its_new_one_keeps_one_patient() {
    if !e2e_enabled() {
        return;
    }
    for (what, change, places) in changes() {
        let harness = Harness::start(synthetic_seeds()).await;
        taken(&harness, &mira(&[whole()])).await;
        let before = owner_by_name(&harness, "Mira").await;
        let renewed = with(&mira(&[whole(), next()]), &change);
        let told = heard(&harness, &renewed).await;
        assert_eq!(changed(places), told, "{what}");
        assert_eq!(1, records(&harness).await, "{what}");
        assert_eq!(
            before,
            owner(&harness, BSN_SYSTEM, bsn(0).expose()).await,
            "{what}: found by it again"
        );
        assert_eq!(0, queue(&harness, "").await.total, "{what}");
    }
}

// A whole insurer can state one last day, so it says nothing of the patient.
#[tokio::test]
async fn a_number_listed_with_an_old_last_day_alone_and_its_new_period_begins_a_second_patient() {
    if !e2e_enabled() {
        return;
    }
    for (what, change, _places) in changes() {
        let harness = Harness::start(synthetic_seeds()).await;
        taken(&harness, &mira(&[ended()])).await;
        let renewed = with(&mira(&[ended(), next()]), &change);
        let told = heard(&harness, &renewed).await;
        assert_eq!(1, told.len(), "{what}: the Source is told: {told:?}");
        assert_eq!(2, records(&harness).await, "{what}");
        assert_eq!(1, queue(&harness, "").await.total, "{what}");
    }
}

/// The reference of the only patient of the given name `given`.
async fn owner_by_name(harness: &Harness, given: &str) -> Vec<String> {
    reference(&named(harness, given).await)
}

#[tokio::test]
async fn a_new_name_beside_the_former_one_keeps_one_patient() {
    if !e2e_enabled() {
        return;
    }
    let harness = Harness::start(synthetic_seeds()).await;
    taken(&harness, &mira(&[ended()])).await;
    let names = json!({"name": [
        {"family": "Verschuur", "given": ["Mira"]},
        {"use": "maiden", "family": "Zandvliet", "given": ["Mira"]}
    ]});
    let told = taken(&harness, &with(&mira(&[next()]), &names)).await;
    assert!(told.is_empty(), "{told:?}");
    assert_eq!(1, records(&harness).await);
}

#[tokio::test]
async fn a_third_holder_and_a_correction_of_the_first_write_over_nobody() {
    if !e2e_enabled() {
        return;
    }
    let harness = Harness::start(synthetic_seeds()).await;
    taken(&harness, &mira(&[ended()])).await;
    let second = json!({"start": "2020-02-01", "end": "2021-01-31"});
    taken(&harness, &ilse(std::slice::from_ref(&second))).await;
    let nora = json!({
        "name": [{"family": "Zandvliet", "given": ["Nora"]}],
        "birthDate": "2001-05-06"
    });
    let third = with(&mira(&[json!({"start": "2021-02-01"})]), &nora);
    assert_eq!(vec!["business-rule"], taken(&harness, &third).await);
    assert_eq!(3, records(&harness).await);
    assert_eq!(
        owner_by_name(&harness, "Nora").await,
        owner(&harness, BSN_SYSTEM, bsn(0).expose()).await
    );

    let dead = json!({"deceasedBoolean": true});
    taken(&harness, &with(&mira(&[ended()]), &dead)).await;
    taken(
        &harness,
        &with(&ilse(&[second]), &json!({"birthDate": "1987-11-13"})),
    )
    .await;
    assert_eq!(3, records(&harness).await);
    assert_eq!(
        json!(true),
        named(&harness, "Mira").await["deceasedBoolean"]
    );
    assert_eq!("1987-11-13", named(&harness, "Ilse").await["birthDate"]);
    let nora = named(&harness, "Nora").await;
    assert_eq!("2001-05-06", nora["birthDate"]);
    assert_eq!(Value::Null, nora["deceasedBoolean"]);
}

#[tokio::test]
async fn in_iti_8_an_event_before_the_end_and_what_was_known_of_the_former_holder_prove_nothing() {
    if !e2e_enabled() {
        return;
    }
    let registry = |message: &str| message.replacen("|ADT|EAST|", "|REGISTRY|CITY|", 1);
    let until = format!("{}^^^^20200131", bsn_cx(0));
    let from = format!("{}^^^20200201", bsn_cx(0));
    let first = registry(&adt("A01", "W-1", &until, 0, "19800229"));
    // Registered in January, and sent when the number of the former holder is over.
    let queued = registry(&adt("A01", "W-2", &from, 3, "19700101")).replacen(
        "EVN||20261025100000",
        "EVN||20200115100000",
        1,
    );
    // A namesake of the former holder whose birth date is not known.
    let namesake = registry(&adt("A01", "W-3", &from, 0, ""));
    for next in [queued, namesake] {
        let v2 = Box::pin(V2::start(Cursors::default())).await;
        assert_eq!("AA", code(&v2.send(&first).await));
        let answer = v2.send(&next).await;
        assert_eq!("AA", code(&answer), "{answer}");
        assert_eq!(2, records(&v2.pix).await, "nobody is written over");
        assert_eq!(1, told(&answer).len(), "the Source is told: {answer}");
        assert_eq!(1, queue(&v2.pix, "").await.total);
    }
}

#[tokio::test]
async fn in_iti_8_another_patient_under_a_number_without_a_last_day_is_refused() {
    if !e2e_enabled() {
        return;
    }
    let registry = |message: &str| message.replacen("|ADT|EAST|", "|REGISTRY|CITY|", 1);
    let v2 = Box::pin(V2::start(Cursors::default())).await;
    let sent =
        |control: &str, name, born: &str| registry(&adt("A08", control, &bsn_cx(0), name, born));
    assert_eq!("AA", code(&v2.send(&sent("N-1", 0, "19800229")).await));
    let answer = v2.send(&sent("N-2", 3, "19700101")).await;
    assert_eq!("AE", code(&answer), "{answer}");
    let fault = ["PID^1^3^1^1", "207", "E"].map(str::to_owned);
    assert_eq!(vec![fault], told(&answer));
    for (control, born) in [("N-3", "19800229"), ("N-4", "19700101")] {
        let answer = v2.send(&sent(control, 3, born)).await;
        assert_eq!("AA", code(&answer), "one change at a time: {answer}");
    }
    assert_eq!(1, records(&v2.pix).await);
}

#[tokio::test]
async fn in_iti_8_a_message_that_is_refused_holds_up_no_other_and_passes_once_it_says_whose_it_is()
{
    if !e2e_enabled() {
        return;
    }
    let registry = |message: &str| message.replacen("|ADT|EAST|", "|REGISTRY|CITY|", 1);
    let until = format!("{}^^^^20200131", bsn_cx(0));
    let from = format!("{}^^^20200201", bsn_cx(0));
    let v2 = Box::pin(V2::start(Cursors::default())).await;
    for (control, number, name, born) in [
        ("Q-1", &until, 0, "19800229"),
        ("Q-2", &from, 3, "19700101"),
    ] {
        let answer = v2
            .send(&registry(&adt("A01", control, number, name, born)))
            .await;
        assert_eq!("AA", code(&answer), "{answer}");
    }
    let unsaid = registry(&adt("A08", "Q-3", &bsn_cx(0), 0, "19800229"));
    let answer = v2.send(&unsaid).await;
    assert_eq!("AE", code(&answer), "{answer}");
    let fault = ["PID^1^3^1^1", "207", "E"].map(str::to_owned);
    assert_eq!(vec![fault], told(&answer));
    assert_eq!(
        "AE",
        code(&v2.send(&unsaid).await),
        "sent again as it is, it stays refused"
    );
    let another = registry(&adt("A01", "Q-4", &bsn_cx(5), 5, "19600101"));
    assert_eq!("AA", code(&v2.send(&another).await), "the next one passes");
    let said = registry(&adt("A08", "Q-5", &until, 0, "19800229"));
    let answer = v2.send(&said).await;
    assert_eq!("AA", code(&answer), "with her period: {answer}");
    assert_eq!(3, records(&v2.pix).await);
}

/// Another patient than Mira and Ilse, with the number for each of `periods`.
fn nora(periods: &[Value]) -> Value {
    let other = json!({
        "name": [{"family": "Zandvliet", "given": ["Nora"]}],
        "birthDate": "2001-05-06"
    });
    with(&mira(periods), &other)
}

// One insurer gives all its patients one period, so a mistyped number has the period held.
#[tokio::test]
async fn a_period_another_patient_shares_writes_over_neither_holder() {
    if !e2e_enabled() {
        return;
    }
    let harness = Harness::start(synthetic_seeds()).await;
    taken(&harness, &mira(&[whole()])).await;
    let mistyped = nora(&[whole(), next()]);
    refused(&sent_under(&harness, 0, &mistyped).await, Unclear::Another);
    assert_eq!("1950-01-02", named(&harness, "Mira").await["birthDate"]);

    let year = json!({"start": "2020-02-01", "end": "2999-12-31"});
    taken(&harness, &ilse(std::slice::from_ref(&year))).await;
    for period in [year, whole()] {
        let mistyped = nora(&[period]);
        refused(&sent_under(&harness, 0, &mistyped).await, Unclear::Another);
    }
    ilse_stands(&harness).await;
    assert_eq!("1950-01-02", named(&harness, "Mira").await["birthDate"]);
    assert_eq!(2, records(&harness).await);
}

#[tokio::test]
async fn a_former_holder_who_sends_the_number_for_now_is_not_written_over_a_twin() {
    if !e2e_enabled() {
        return;
    }
    let harness = Harness::start(synthetic_seeds()).await;
    taken(&harness, &mira(&[ended()])).await;
    let born = json!({"birthDate": "1950-01-02"});
    let year = json!({"start": "2020-02-01", "end": "2999-12-31"});
    let twin = |period: &Value| with(&ilse(std::slice::from_ref(period)), &born);
    assert_eq!(vec!["business-rule"], taken(&harness, &twin(&year)).await);
    for renewed in [json!({"start": "2021-01-01"}), year] {
        let renewed = mira(&[renewed]);
        refused(&sent_under(&harness, 0, &renewed).await, Unclear::Returned);
        let found = named(&harness, "Ilse").await;
        assert_eq!(
            reference(&found),
            owner(&harness, BSN_SYSTEM, bsn(0).expose()).await
        );
    }

    // The way out the refusal names: the end of the twin's, and then the renewal.
    taken(
        &harness,
        &twin(&json!({"start": "2020-02-01", "end": "2020-02-02"})),
    )
    .await;
    let renewed = mira(&[json!({"start": "2021-01-01"})]);
    assert_eq!(vec!["business-rule"], taken(&harness, &renewed).await);
    assert_eq!("1950-01-02", named(&harness, "Ilse").await["birthDate"]);
    assert_eq!(3, records(&harness).await, "a steward joins the two of her");
}

#[tokio::test]
async fn a_twin_or_a_parent_under_a_number_without_a_last_day_is_told_and_audited() {
    if !e2e_enabled() {
        return;
    }
    for (what, change, place, field) in [
        (
            "a twin",
            json!({"name": [{"family": "Zandvliet", "given": ["Ilse"]}]}),
            "Patient.name",
            "given name of Patient/",
        ),
        (
            "a child of one name",
            json!({"birthDate": "1987-11-30"}),
            "Patient.birthDate",
            "birth date of Patient/",
        ),
    ] {
        let harness = Harness::start(synthetic_seeds()).await;
        let present = with(&mira(&[]), &json!({"identifier": undated()}));
        assert_eq!(changed(&[]), heard(&harness, &present).await);
        let told = heard(&harness, &with(&present, &change)).await;
        assert_eq!(changed(&[place]), told, "{what}");
        assert_eq!(1, records(&harness).await, "{what}: it is stored");
        let described: Vec<String> = harness
            .audit_texts()
            .await
            .iter()
            .filter_map(|record| {
                let record: Value = serde_json::from_str(record).expect("JSON");
                Some(record["outcomeDesc"].as_str()?.to_owned())
            })
            .collect();
        assert_eq!(1, described.len(), "{what}: {described:?}");
        assert!(described[0].starts_with(field), "{what}: {described:?}");
        let said = without_ids(&described[0]);
        for value in ["Mira", "Ilse", "1950", "1987"] {
            assert!(!said.contains(value), "no value is recorded");
        }
    }
}

#[tokio::test]
async fn a_registration_under_a_wrong_person_is_removed_and_sent_again() {
    if !e2e_enabled() {
        return;
    }
    let harness = Harness::start(synthetic_seeds()).await;
    let undated = json!({"identifier": undated()});
    let laboratory = json!({
        "resourceType": "Patient",
        "identifier": [
            {"system": HOSPITAL_DOMAIN, "value": "H-1"},
            {"system": BSN_SYSTEM, "value": bsn(0).expose()}
        ],
        "name": [{"family": "Zandvliet", "given": ["Mira"]}],
        "gender": "female",
        "birthDate": "1950-01-02"
    });
    let body = serde_json::from_value(laboratory).expect("a patient");
    let answer = harness.feed(HOSPITAL_DOMAIN, "H-1", &body).await;
    assert!(answer.status.is_success(), "{}", answer.body);
    taken(&harness, &with(&mira(&[]), &undated)).await;
    let wrong = owner(&harness, HOSPITAL_DOMAIN, "H-1").await;

    let uri = format!("/fhir/Patient?{}", condition(BSN_SYSTEM, bsn(0).expose()));
    let answer = harness
        .send(Method::DELETE, &uri, Some(&harness.source()), &[], None)
        .await;
    assert!(answer.status.is_success(), "{}", answer.body);
    let told = heard(&harness, &with(&ilse(&[]), &undated)).await;
    assert!(told.is_empty(), "she begins anew: {told:?}");
    assert_eq!(wrong, owner(&harness, HOSPITAL_DOMAIN, "H-1").await);
    let mira = named(&harness, "Mira").await;
    assert_eq!(wrong, reference(&mira), "the other person is as before");
    assert_eq!("1950-01-02", mira["birthDate"]);
}

#[tokio::test]
async fn a_merge_into_a_number_that_was_removed_once_needs_two_who_agree() {
    if !e2e_enabled() {
        return;
    }
    let survivor = json!({"system": BSN_SYSTEM, "value": bsn(0).expose()});
    let first = with(&mira(&[]), &json!({"identifier": [survivor]}));
    for another in [false, true] {
        let harness = Harness::start(synthetic_seeds()).await;
        taken(&harness, &first).await;
        let gone = removed(&harness).await;
        assert!(gone.status.is_success(), "{}", gone.body);
        taken(&harness, &first).await;
        let national = bsn(1);
        let own = json!([{"system": BSN_SYSTEM, "value": national.expose()}]);
        let patient = if another { ilse(&[]) } else { mira(&[]) };
        let fed = sent_under(&harness, 1, &with(&patient, &json!({"identifier": own}))).await;
        assert!(fed.status.is_success(), "{}", fed.body);
        let replaced = json!({
            "resourceType": "Patient",
            "active": false,
            "identifier": own,
            "link": [{"type": "replaced-by", "other": {"identifier": survivor}}]
        });
        let answer = sent_under(&harness, 1, &replaced).await;
        if another {
            refused(&answer, Unclear::Merge);
        } else {
            assert_eq!(StatusCode::OK, answer.status, "{}", answer.body);
        }
    }
}
