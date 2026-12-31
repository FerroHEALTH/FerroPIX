// SPDX-FileCopyrightText: Cadasto B.V.
// SPDX-License-Identifier: BUSL-1.1

//! What a message says of a pseudonym that can be of either of two patients (#1470).
//!
//! Behind `FERROPIX_E2E`: the extension `pseudonym-in-question` on the Patient of each, by the
//! messages a subscriber receives. Every number is synthetic.
#![expect(
    clippy::disallowed_types,
    reason = "the test seam: the bodies are JSON values"
)]

use std::collections::BTreeMap;
use std::time::Duration;

use ferropix_operator_api::delivery::Deliveries;
use ferropix_operator_api::pseudonym::PseudonymQuestions;
use ferropix_server::feed::load;
use ferropix_testkit::containers::e2e_enabled;
use ferropix_testkit::synthetic::{HOSPITAL_DOMAIN, LABORATORY_DOMAIN};
use http::{Method, StatusCode, header};
use serde_json::{Value, json};
use wiremock::MockServer;

use super::super::apart::{HOSPITAL, LABORATORY, feed, person_of, undo_latest};
use super::super::erase::{asked, erased};
use super::super::operator::{document, get, post};
use super::super::pixm::{Answer, Harness};
use super::super::placed::{taken_out_before, upgraded, whose_it_is};
use super::super::silent::carrying;
use super::super::taken_out::taken_out;
use super::super::unread::fed;
use super::pseudonyms::{
    EHR, NAMESPACE, bodies, carried, loaded, minted_of, of, settled, started, subscribe,
};
use super::{rows, sender};

/// The extension as its definition names it.
const IN_QUESTION: &str = "https://ferropix.eu/fhir/StructureDefinition/pseudonym-in-question";

/// What the Patients of `body` say of each pseudonym, by patient and pseudonym: its state, and
/// since when.
pub(super) fn all_said(body: &str) -> BTreeMap<(String, String), (String, String)> {
    let message: Value = serde_json::from_str(body).expect("a JSON message");
    let text = |value: &Value| value.as_str().unwrap_or_default().to_owned();
    let mut found = BTreeMap::new();
    for entry in message["entry"][1]["resource"]["entry"]
        .as_array()
        .into_iter()
        .flatten()
    {
        let patient = &entry["resource"];
        for extension in patient["extension"].as_array().into_iter().flatten() {
            if extension["url"] != IN_QUESTION {
                continue;
            }
            let part = |name: &str| {
                let parts = extension["extension"].as_array().into_iter().flatten();
                let mut named = parts.filter(|part| part["url"] == name);
                named.next().expect("each part is there")
            };
            let identifier = &part("identifier")["valueIdentifier"];
            assert_eq!(NAMESPACE, identifier["system"]);
            let since = text(&part("since")["valueDateTime"]);
            assert_eq!(32, since.len(), "microseconds and an offset: {since}");
            let state = text(&part("state")["valueCode"]);
            let named = (text(&patient["id"]), text(&identifier["value"]));
            let before = found.insert(named, (state, since));
            assert_eq!(None, before, "one for each pseudonym");
        }
    }
    found
}

/// What the Patients of `body` say of `pseudonym`, by patient, where `body` speaks of no other.
fn said(body: &str, pseudonym: &str) -> BTreeMap<String, (String, String)> {
    let mut found = BTreeMap::new();
    for ((patient, named), what) in all_said(body) {
        assert_eq!(pseudonym, named);
        found.insert(patient, what);
    }
    found
}

/// The states of [`said`] alone.
pub(super) fn states(body: &str, pseudonym: &str) -> BTreeMap<String, String> {
    said(body, pseudonym)
        .into_iter()
        .map(|(patient, (state, _since))| (patient, state))
        .collect()
}

/// `each` patient with the state of its extension.
pub(super) fn each<const N: usize>(each: [(&String, &str); N]) -> BTreeMap<String, String> {
    each.map(|(patient, state)| (patient.clone(), state.to_owned()))
        .into()
}

/// Answers the question that `list` shows with `whose`.
async fn answered(harness: &Harness, again: bool, whose: &str) {
    let list = get(harness, "/operator/pseudonyms/questions").await;
    let list: PseudonymQuestions = document(&list, "the list");
    let row = if again {
        &list.answered[0]
    } else {
        &list.rows[0]
    };
    let uri = format!("/operator/pseudonyms/questions/{}/answer", row.id);
    let whose = whose_it_is(harness, &row.id, whose).await;
    let body = json!({"whose": whose, "reason": "read in the record"}).to_string();
    let answer = post(harness, &uri, &body).await;
    assert_eq!(StatusCode::OK, answer.status, "{}", answer.body);
}

/// The patients of the hospital's record and of the laboratory's.
async fn patients(harness: &Harness) -> (String, String) {
    (
        person_of(harness, HOSPITAL.1).await.to_string(),
        person_of(harness, LABORATORY.1).await.to_string(),
    )
}

/// Two records of one patient with a pseudonym, and a subscriber that was sent it, `/ehr`.
async fn one_patient() -> (Harness, MockServer, String) {
    let (harness, stub) = started().await;
    feed(&harness, HOSPITAL, "Ada", Some(0)).await;
    feed(&harness, LABORATORY, "Ada", Some(0)).await;
    let made = minted_of(&harness, HOSPITAL).await;
    subscribe(&harness.store, &stub, "/ehr", Some(EHR)).await;
    loaded(&harness, 1).await;
    (harness, stub, made)
}

/// The same, once a steward took the laboratory's record out.
async fn in_doubt() -> (Harness, MockServer, String) {
    let (harness, stub, made) = one_patient().await;
    let taken = taken_out(&harness).await;
    assert_eq!(StatusCode::OK, taken.status, "{}", taken.body);
    settled(&harness, 2).await;
    (harness, stub, made)
}

#[tokio::test]
async fn an_open_question_is_in_every_message_of_either_patient_and_its_answer_in_one() {
    if !e2e_enabled() {
        return;
    }
    let (harness, stub, made) = in_doubt().await;
    let (hospital, laboratory) = patients(&harness).await;
    let sent = bodies(&stub, "/ehr").await;
    assert!(said(&sent[0], &made).is_empty(), "nothing was in doubt");
    let open = each([(&hospital, "open"), (&laboratory, "open")]);
    assert_eq!(open, states(&sent[1], &made));
    assert!(
        carried(&sent[1]).contains(&of(&hospital, &made, false)),
        "it stays the first patient's meanwhile"
    );

    feed(&harness, HOSPITAL, "Ada Maria", Some(0)).await;
    settled(&harness, 3).await;
    let sent = bodies(&stub, "/ehr").await;
    assert_eq!(each([(&hospital, "open")]), states(&sent[2], &made));
    assert_eq!(
        said(&sent[1], &made)[&hospital],
        said(&sent[2], &made)[&hospital],
        "it is so since the same moment"
    );
    for other in [&laboratory, LABORATORY.1] {
        assert!(
            !sent[2].contains(other),
            "nothing more of the other patient"
        );
    }

    answered(&harness, false, "other").await;
    settled(&harness, 4).await;
    let sent = bodies(&stub, "/ehr").await;
    let decided = each([(&hospital, "other-patient"), (&laboratory, "this-patient")]);
    assert_eq!(decided, states(&sent[3], &made));
    assert!(
        carried(&sent[3]).contains(&of(&laboratory, &made, true)),
        "and it is an identifier of theirs"
    );
    assert!(
        said(&sent[1], &made)[&hospital].1 < said(&sent[3], &made)[&hospital].1,
        "the answer is later than the question"
    );

    feed(&harness, HOSPITAL, "Ada", Some(0)).await;
    settled(&harness, 5).await;
    let sent = bodies(&stub, "/ehr").await;
    assert!(said(&sent[4], &made).is_empty(), "an answer is told once");
}

#[tokio::test]
async fn neither_is_told_of_both_and_an_undone_answer_is_open_again() {
    if !e2e_enabled() {
        return;
    }
    let (harness, stub, made) = in_doubt().await;
    let (hospital, laboratory) = patients(&harness).await;
    answered(&harness, false, "other").await;
    settled(&harness, 3).await;
    let sent = bodies(&stub, "/ehr").await;
    let decided = each([(&hospital, "other-patient"), (&laboratory, "this-patient")]);
    assert_eq!(decided, states(&sent[2], &made));

    undo_latest(&harness).await;
    settled(&harness, 5).await;
    let sent = bodies(&stub, "/ehr").await;
    let mut open = states(&sent[3], &made);
    open.append(&mut states(&sent[4], &made));
    assert_eq!(each([(&hospital, "open"), (&laboratory, "open")]), open);

    answered(&harness, false, "neither").await;
    settled(&harness, 6).await;
    let sent = bodies(&stub, "/ehr").await;
    let decided = each([(&hospital, "neither"), (&laboratory, "neither")]);
    assert_eq!(decided, states(&sent[5], &made));
}

#[tokio::test]
async fn a_corrected_number_tells_both_patients_and_a_wrong_first_is_answered_again() {
    if !e2e_enabled() {
        return;
    }
    let (harness, stub) = started().await;
    fed(&harness, HOSPITAL_DOMAIN, "H-1", &json!({})).await;
    fed(&harness, LABORATORY_DOMAIN, "L-1", &carrying("H-1")).await;
    let made = minted_of(&harness, HOSPITAL).await;
    subscribe(&harness.store, &stub, "/ehr", Some(EHR)).await;
    loaded(&harness, 1).await;
    fed(&harness, LABORATORY_DOMAIN, "L-1", &carrying("H-2")).await;
    settled(&harness, 2).await;
    let (hospital, laboratory) = patients(&harness).await;
    let sent = bodies(&stub, "/ehr").await;
    let open = each([(&hospital, "open"), (&laboratory, "open")]);
    assert_eq!(open, states(&sent[1], &made));
    assert!(
        carried(&sent[1]).contains(&of(&hospital, &made, false)),
        "it stays the first patient's meanwhile"
    );

    answered(&harness, false, "first").await;
    settled(&harness, 3).await;
    let sent = bodies(&stub, "/ehr").await;
    let first = each([(&hospital, "this-patient"), (&laboratory, "other-patient")]);
    assert_eq!(first, states(&sent[2], &made));

    answered(&harness, true, "other").await;
    settled(&harness, 4).await;
    let sent = bodies(&stub, "/ehr").await;
    let second = each([(&hospital, "other-patient"), (&laboratory, "this-patient")]);
    assert_eq!(second, states(&sent[3], &made));
    let named = carried(&sent[3]);
    assert!(named.contains(&of(&laboratory, &made, true)));
    let own: Vec<_> = named.iter().filter(|one| one.0 == hospital).collect();
    assert_eq!(1, own.len(), "the first patient has another one now");
    assert_ne!(made, own[0].1);
    let list = get(&harness, "/operator/pseudonyms/questions").await;
    let list: PseudonymQuestions = document(&list, "the list");
    assert_eq!(
        (0, 0),
        (list.rows.len(), list.answered.len()),
        "undo it now"
    );
}

#[tokio::test]
async fn a_corrected_number_opens_the_question_whoever_the_pseudonym_was_made_for() {
    if !e2e_enabled() {
        return;
    }
    for hospital_first in [true, false] {
        let (harness, stub) = started().await;
        if hospital_first {
            fed(&harness, HOSPITAL_DOMAIN, "H-1", &json!({})).await;
        } else {
            fed(&harness, LABORATORY_DOMAIN, "L-1", &carrying("H-1")).await;
        }
        let first = if hospital_first { HOSPITAL } else { LABORATORY };
        let made = minted_of(&harness, first).await;
        if hospital_first {
            fed(&harness, LABORATORY_DOMAIN, "L-1", &carrying("H-1")).await;
        } else {
            fed(&harness, HOSPITAL_DOMAIN, "H-1", &json!({})).await;
        }
        subscribe(&harness.store, &stub, "/ehr", Some(EHR)).await;
        loaded(&harness, 1).await;
        fed(&harness, LABORATORY_DOMAIN, "L-1", &carrying("H-2")).await;
        settled(&harness, 2).await;
        let (hospital, laboratory) = patients(&harness).await;
        let sent = bodies(&stub, "/ehr").await;
        let open = each([(&hospital, "open"), (&laboratory, "open")]);
        assert_eq!(open, states(&sent[1], &made), "{first:?}");
        let stays = of(&hospital, &made, false);
        assert!(carried(&sent[1]).contains(&stays), "{first:?}: it stays");
    }
}

/// Erases the hospital's record, and its patient with it.
pub(super) async fn first_erased(harness: &Harness) {
    let mut one = asked(&harness.store, (HOSPITAL.0, HOSPITAL.1, "")).await;
    one.pseudonyms_settled = true;
    erased(&harness.store, &one).await.expect("the first goes");
}

/// Sends what waits and what each load has left, whatever number of messages that is. The
/// sender takes the steps of the loads itself, and one statement reads whether any is left.
pub(super) async fn drained(harness: &Harness) {
    let wake = &harness.store.feed().expect("the feed is on").wake;
    let _stop = sender(&harness.store, wake, &harness.audit);
    for _ in 0..400 {
        let left: bool = sqlx::query_scalar(
            "SELECT EXISTS (SELECT 1 FROM pix.outbox
                            WHERE channel = 'pmir' AND delivered_at IS NULL AND abandoned_at IS NULL)
                 OR EXISTS (SELECT 1 FROM pix.pseudonym_load
                            WHERE domain_id IS NOT NULL AND done_at IS NULL)",
        )
        .fetch_one(harness.store.pool())
        .await
        .expect("what is left reads");
        if !left {
            return;
        }
        tokio::time::sleep(Duration::from_millis(25)).await;
    }
    panic!(
        "messages or loads are left: {:?}",
        rows(&harness.store).await
    );
}

/// The last state `patient` was said to have of `pseudonym` on `route`.
pub(super) async fn last_word(
    stub: &MockServer,
    route: &str,
    pseudonym: &str,
    patient: &str,
) -> String {
    let mut words: Vec<String> = bodies(stub, route)
        .await
        .iter()
        .filter_map(|body| states(body, pseudonym).remove(patient))
        .collect();
    words.pop().unwrap_or_default()
}

#[tokio::test]
async fn an_answer_that_waits_still_arrives_when_the_other_patient_is_erased() {
    if !e2e_enabled() {
        return;
    }
    let (harness, stub, made) = in_doubt().await;
    let (_hospital, laboratory) = patients(&harness).await;
    answered(&harness, false, "other").await;
    first_erased(&harness).await;
    drained(&harness).await;
    assert_eq!(
        "this-patient",
        last_word(&stub, "/ehr", &made, &laboratory).await
    );
}

#[tokio::test]
async fn a_last_word_in_a_load_that_waits_still_arrives_when_the_other_patient_is_erased() {
    if !e2e_enabled() {
        return;
    }
    let (harness, stub, made) = in_doubt().await;
    let (_hospital, laboratory) = patients(&harness).await;
    answered(&harness, false, "other").await;
    settled(&harness, 3).await;
    subscribe(&harness.store, &stub, "/later", Some(EHR)).await;
    let written = load::step(&harness.store).await.expect("the load goes on");
    assert!(written, "its message waits");
    first_erased(&harness).await;
    drained(&harness).await;
    assert_eq!(
        "this-patient",
        last_word(&stub, "/later", &made, &laboratory).await
    );
}

/// Returns once `count` sessions of the store wait for a lock.
async fn sessions_wait(harness: &Harness, count: i64) {
    let waiting = "SELECT count(*) FROM pg_stat_activity
                   WHERE datname = current_database() AND wait_event_type = 'Lock'";
    while sqlx::query_scalar::<_, i64>(waiting)
        .fetch_one(harness.store.pool())
        .await
        .expect("the sessions read")
        < count
    {
        tokio::task::yield_now().await;
    }
}

#[tokio::test]
async fn an_erasure_waits_for_a_load_under_way_and_the_other_patient_has_the_last_word() {
    if !e2e_enabled() {
        return;
    }
    let (harness, stub, made) = in_doubt().await;
    let (_hospital, laboratory) = patients(&harness).await;
    answered(&harness, false, "other").await;
    settled(&harness, 3).await;
    subscribe(&harness.store, &stub, "/later", Some(EHR)).await;
    // The record of the one who stays, which the load locks before it writes its message.
    let mut held = harness.store.pool().begin().await.expect("a transaction");
    sqlx::query("SELECT 1 FROM pix.source_record WHERE identifier_value = $1 FOR UPDATE")
        .bind(LABORATORY.1)
        .execute(&mut *held)
        .await
        .expect("the record is locked");
    let mut step = std::pin::pin!(load::step(&harness.store));
    tokio::select! {
        _ = &mut step => panic!("the load did not wait for the record"),
        () = sessions_wait(&harness, 1) => {}
    }
    let mut erasure = std::pin::pin!(first_erased(&harness));
    tokio::select! {
        () = &mut erasure => panic!("the erasure did not wait for the load"),
        () = sessions_wait(&harness, 2) => {}
    }
    held.commit().await.expect("the record is free");
    let (written, ()) = tokio::join!(step, erasure);
    assert!(written.expect("the load goes on"), "its message was first");
    let withdrawn = rows(&harness.store)
        .await
        .iter()
        .filter(|row| row.3)
        .count();
    assert_eq!(1, withdrawn, "it named the patient who went");
    drained(&harness).await;
    assert_eq!(
        "this-patient",
        last_word(&stub, "/later", &made, &laboratory).await
    );
}

#[tokio::test]
async fn a_later_subscription_is_sent_the_last_word_on_each() {
    if !e2e_enabled() {
        return;
    }
    let (harness, stub, made) = in_doubt().await;
    let (hospital, laboratory) = patients(&harness).await;
    answered(&harness, false, "neither").await;
    settled(&harness, 3).await;
    subscribe(&harness.store, &stub, "/later", Some(EHR)).await;
    settled(&harness, 4).await;
    let sent = bodies(&stub, "/later").await;
    let decided = each([(&hospital, "neither"), (&laboratory, "neither")]);
    assert_eq!(decided, states(&sent[0], &made));
}

#[tokio::test]
async fn a_load_reaches_a_patient_in_question_after_two_with_many_questions() {
    if !e2e_enabled() {
        return;
    }
    let (harness, stub, made) = in_doubt().await;
    answered(&harness, false, "neither").await;
    let (without, holder) = ((HOSPITAL_DOMAIN, "H-8"), (HOSPITAL_DOMAIN, "H-9"));
    feed(&harness, without, "Bea", Some(1)).await;
    feed(&harness, holder, "Cleo", Some(2)).await;
    let theirs = minted_of(&harness, holder).await;
    let first = person_of(&harness, HOSPITAL.1).await;
    let second = person_of(&harness, LABORATORY.1).await;
    let without = person_of(&harness, without.1).await;
    let holder = person_of(&harness, holder.1).await;
    assert!(
        first.max(second) < without && without < holder,
        "the load goes by the patient's id, and the one without a pseudonym is between"
    );
    sqlx::query(
        "WITH asked AS (
             INSERT INTO pix.pseudonym_question
             (value, first_person, aside, state, answered_at)
             SELECT $1::uuid, $2, true, 'neither', now() FROM generate_series(1, $4)
             RETURNING id
         )
         INSERT INTO pix.pseudonym_question_other (question, person) SELECT id, $3 FROM asked",
    )
    .bind(&made)
    .bind(first)
    .bind(second)
    .bind(i32::try_from(load::STEP).expect("a small step"))
    .execute(harness.store.pool())
    .await
    .expect("closed questions about the same two");
    sqlx::query(
        "WITH asked AS (
             INSERT INTO pix.pseudonym_question (value, first_person, aside)
             VALUES ($1::uuid, $2, false) RETURNING id
         )
         INSERT INTO pix.pseudonym_question_other (question, person) SELECT id, $3 FROM asked",
    )
    .bind(&theirs)
    .bind(holder)
    .bind(without)
    .execute(harness.store.pool())
    .await
    .expect("an open question");
    subscribe(&harness.store, &stub, "/later", Some(EHR)).await;
    drained(&harness).await;
    let sent = bodies(&stub, "/later").await;
    for patient in [holder, without] {
        let named = (patient.to_string(), theirs.clone());
        let mut words = sent.iter().filter_map(|body| all_said(body).remove(&named));
        let (word, _since) = words.next_back().unwrap_or_default();
        assert_eq!("open", word, "both patients of the open question are told");
    }
}

#[tokio::test]
async fn the_upgrade_tells_the_patients_in_question_and_no_other() {
    if !e2e_enabled() {
        return;
    }
    let (harness, stub, made) = one_patient().await;
    let elsewhere = (HOSPITAL_DOMAIN, "H-9");
    feed(&harness, elsewhere, "Bea", Some(1)).await;
    let _theirs = minted_of(&harness, elsewhere).await;
    let before = rows(&harness.store).await.len();
    settled(&harness, before).await;
    taken_out_before(&harness, "separate").await;
    assert_eq!((1, 0), upgraded(&harness).await, "one question");
    settled(&harness, before + 1).await;
    let (hospital, laboratory) = patients(&harness).await;
    let sent = bodies(&stub, "/ehr").await;
    let open = each([(&hospital, "open"), (&laboratory, "open")]);
    assert_eq!(open, states(&sent[before], &made));
    let other = person_of(&harness, elsewhere.1).await.to_string();
    assert!(!sent[before].contains(&other), "nobody else is sent");
}

#[tokio::test]
async fn a_subscriber_without_the_pseudonyms_learns_of_no_question() {
    if !e2e_enabled() {
        return;
    }
    let (harness, stub, made) = one_patient().await;
    subscribe(&harness.store, &stub, "/plain", None).await;
    let taken = taken_out(&harness).await;
    assert_eq!(StatusCode::OK, taken.status, "{}", taken.body);
    settled(&harness, 3).await;
    let plain = bodies(&stub, "/plain").await;
    assert_eq!(1, plain.len(), "it is told of the two patients");
    assert!(!plain[0].contains(IN_QUESTION), "and of no question");
    assert!(!plain[0].contains(&made), "nor of the pseudonym");
    answered(&harness, false, "other").await;
    settled(&harness, 4).await;
    let plain = bodies(&stub, "/plain").await;
    assert_eq!(1, plain.len(), "an answer changes nothing for it");
}

/// Passes over the message `id` as an administrator, by `body`.
async fn skipped(harness: &Harness, id: &str, body: &Value) -> Answer {
    harness
        .send(
            Method::POST,
            &format!("/operator/deliveries/{id}/skip"),
            Some(&harness.admin()),
            &[(header::CONTENT_TYPE, "application/json")],
            Some(body.to_string()),
        )
        .await
}

/// A question answered with the second patient, whose message the subscriber refuses, and the
/// id of that message.
async fn refused_answer() -> (Harness, MockServer, String, String) {
    let (harness, stub, made) = in_doubt().await;
    answered(&harness, false, "other").await;
    sqlx::query(
        "UPDATE pix.outbox SET last_failure = 'refused', attempts = 1, next_at = 'infinity'
         WHERE delivered_at IS NULL",
    )
    .execute(harness.store.pool())
    .await
    .expect("the subscriber refuses the answer");
    let behind = get(&harness, "/operator/deliveries").await;
    let behind: Deliveries = document(&behind, "the deliveries");
    let first = &behind.behind[0];
    assert!(first.decides, "it says whose a pseudonym is");
    let id = first.id.clone();
    (harness, stub, made, id)
}

#[tokio::test]
async fn passing_over_an_answer_without_a_load_leaves_the_subscriber_without_it() {
    if !e2e_enabled() {
        return;
    }
    let (harness, stub, _made, id) = refused_answer().await;
    let body = json!({ "reason": "the subscriber is told by hand", "load": false });
    let passed = skipped(&harness, &id, &body).await;
    assert_eq!(StatusCode::NO_CONTENT, passed.status, "{}", passed.body);
    drained(&harness).await;
    assert_eq!(3, rows(&harness.store).await.len(), "no load was asked for");
    assert_eq!(2, bodies(&stub, "/ehr").await.len(), "nor is one sent");
}

#[tokio::test]
async fn passing_over_an_answer_asks_whether_the_last_words_are_sent_again() {
    if !e2e_enabled() {
        return;
    }
    let (harness, stub, made, id) = refused_answer().await;
    let (hospital, laboratory) = patients(&harness).await;
    let reason = "the subscriber refuses this message";
    let warned = skipped(&harness, &id, &json!({ "reason": reason })).await;
    assert_eq!(StatusCode::CONFLICT, warned.status, "{}", warned.body);
    assert!(warned.body.contains("answer-in-message"), "{}", warned.body);
    let passed = json!({ "reason": reason, "load": true });
    let passed = skipped(&harness, &id, &passed).await;
    assert_eq!(StatusCode::NO_CONTENT, passed.status, "{}", passed.body);

    settled(&harness, 4).await;
    let sent = bodies(&stub, "/ehr").await;
    assert_eq!(3, sent.len(), "the answer itself never arrives");
    let decided = each([(&hospital, "other-patient"), (&laboratory, "this-patient")]);
    assert_eq!(decided, states(&sent[2], &made), "the last word does");
}
