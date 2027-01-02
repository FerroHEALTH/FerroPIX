// SPDX-FileCopyrightText: Cadasto B.V.
// SPDX-License-Identifier: BUSL-1.1

//! Which death a person of several records shows, and that it stays when its record leaves
//! (#1420), behind `FERROPIX_E2E`. No specification says how the records of one person make one
//! `Patient`: our own design. Every name, date and number is synthetic.
#![expect(
    clippy::disallowed_types,
    reason = "the test seam: the bodies and answers are JSON values"
)]

use ferropix_server::feed::load;
use ferropix_server::store::schema;
use ferropix_testkit::containers::e2e_enabled;
use ferropix_testkit::synthetic::{HOSPITAL_DOMAIN, LABORATORY_DOMAIN, PRACTICE_DOMAIN};
use http::{Method, StatusCode};
use serde_json::{Value, json};
use uuid::Uuid;

use super::admin;
use super::erase::{asked, erased};
use super::feed_sender::subscribe;
use super::feeds::condition;
use super::former_pseudonym::take_out;
use super::merges::{merge, preview};
use super::pixm::{Harness, synthetic_seeds};
use super::registry::{read_patient, with_master};
use super::several_records::{master, patient, source};
use super::undone::{merge_of, owner, resolved, undo};

/// The hospital's record.
const HOSPITAL: (&str, &str) = (HOSPITAL_DOMAIN, "H-1");

/// The laboratory's record of the same patient.
const LABORATORY: (&str, &str) = (LABORATORY_DOMAIN, "L-1");

/// When the patient died, as the hospital states it.
const DIED: &str = "2026-12-20";

/// What a message with the hospital's death adds to the patient.
fn dead() -> Value {
    json!({"deceasedDateTime": DIED})
}

/// The id of the person of `record`.
async fn person(harness: &Harness, record: (&str, &str)) -> String {
    let found = owner(harness, record.0, record.1).await;
    found[0].trim_start_matches("Patient/").to_owned()
}

/// `deceasedDateTime` and `deceasedBoolean` of the person `id`, as ITI-78 reads it.
async fn death_of(harness: &Harness, id: &str) -> (Value, Value) {
    let read = read_patient(harness, id).await;
    assert_eq!(StatusCode::OK, read.status, "{}", read.body);
    let read = read.json();
    (
        read["deceasedDateTime"].clone(),
        read["deceasedBoolean"].clone(),
    )
}

/// Holds that the person of `record` shows the death on `date`, or none.
async fn assert_shown(harness: &Harness, record: (&str, &str), date: Option<&str>) {
    let (shown, flag) = death_of(harness, &person(harness, record).await).await;
    assert_eq!(date, shown.as_str(), "{record:?}: {shown} {flag}");
    assert_ne!(json!(true), flag, "{record:?}");
}

/// A server with a patient of two records, of whom the hospital states a death.
async fn of_two() -> Harness {
    let harness = Harness::start(synthetic_seeds()).await;
    source(&harness, HOSPITAL, &dead()).await;
    source(&harness, LABORATORY, &json!({})).await;
    harness
}

/// The hospital removes its record (PIXm 3.1.0 §2:3.104.4.3).
async fn remove(harness: &Harness) {
    let uri = format!("/fhir/Patient?{}", condition(HOSPITAL.0, HOSPITAL.1));
    let answer = harness
        .send(Method::DELETE, &uri, Some(&harness.source()), &[], None)
        .await;
    assert!(answer.status.is_success(), "{}", answer.body);
}

#[tokio::test]
async fn of_two_dates_the_leading_one_is_shown_and_a_date_goes_before_none() {
    if !e2e_enabled() {
        return;
    }
    let harness = of_two().await;
    let later = json!({"deceasedDateTime": "2026-12-22"});
    source(&harness, LABORATORY, &later).await;
    assert_shown(&harness, LABORATORY, Some("2026-12-22")).await;
    source(&harness, LABORATORY, &json!({"deceasedBoolean": true})).await;
    assert_shown(&harness, LABORATORY, Some(DIED)).await;
}

#[tokio::test]
async fn a_death_the_master_identity_alone_states_is_shown_beside_a_later_record() {
    if !e2e_enabled() {
        return;
    }
    let harness = Harness::start(with_master()).await;
    master(&harness, &dead()).await;
    source(&harness, HOSPITAL, &json!({})).await;
    assert_shown(&harness, HOSPITAL, Some(DIED)).await;
}

#[tokio::test]
async fn a_source_that_says_they_live_is_told_of_the_death_another_one_states() {
    if !e2e_enabled() {
        return;
    }
    let harness = of_two().await;
    let told = (
        String::from("Patient.deceased"),
        String::from("business-rule"),
    );
    let lives = json!({"deceasedBoolean": false});
    assert!(
        source(&harness, LABORATORY, &lives).await.contains(&told),
        "the laboratory is told"
    );
    assert!(
        !source(&harness, HOSPITAL, &lives).await.contains(&told),
        "the hospital took its own word back"
    );
    assert_shown(&harness, HOSPITAL, None).await;
}

#[tokio::test]
async fn a_death_stays_when_its_record_is_removed_until_its_source_says_that_they_live() {
    if !e2e_enabled() {
        return;
    }
    let harness = of_two().await;
    remove(&harness).await;
    assert_shown(&harness, LABORATORY, Some(DIED)).await;
    source(&harness, LABORATORY, &json!({})).await;
    assert_shown(&harness, LABORATORY, Some(DIED)).await;
    source(&harness, HOSPITAL, &json!({"deceasedBoolean": false})).await;
    assert_shown(&harness, LABORATORY, None).await;
}

#[tokio::test]
async fn a_death_stays_when_the_domain_of_its_record_is_retired() {
    if !e2e_enabled() {
        return;
    }
    let harness = of_two().await;
    sqlx::query("UPDATE pix.identifier_domain SET retired_at = now() WHERE system = $1")
        .bind(HOSPITAL_DOMAIN)
        .execute(harness.store.pool())
        .await
        .expect("the domain retires");
    assert_shown(&harness, LABORATORY, Some(DIED)).await;
}

#[tokio::test]
async fn a_record_a_steward_takes_out_takes_its_death_along() {
    if !e2e_enabled() {
        return;
    }
    let harness = of_two().await;
    take_out(&harness, HOSPITAL).await;
    assert_ne!(
        person(&harness, HOSPITAL).await,
        person(&harness, LABORATORY).await
    );
    assert_shown(&harness, LABORATORY, None).await;
    assert_shown(&harness, HOSPITAL, Some(DIED)).await;
}

#[tokio::test]
async fn a_death_left_by_a_removed_record_goes_through_a_merge_and_back() {
    if !e2e_enabled() {
        return;
    }
    let harness = of_two().await;
    remove(&harness).await;
    let other = (PRACTICE_DOMAIN, "P-1");
    let mut stated = patient(&[other], &json!({}));
    stated["name"] = json!([{"family": "Oosterveen", "given": ["Saar"]}]);
    stated["birthDate"] = json!("1951-04-02");
    let body = serde_json::from_value(stated).expect("a patient");
    let answer = harness.feed(other.0, other.1, &body).await;
    assert!(answer.status.is_success(), "{}", answer.body);
    assert_shown(&harness, other, None).await;

    let (survivor, merged) = (
        person(&harness, other).await,
        person(&harness, LABORATORY).await,
    );
    let seen = preview(&harness, &survivor, &merged).await;
    let done = merge(&harness, &seen).await;
    assert_eq!(StatusCode::OK, done.status, "{}", done.body);
    assert_shown(&harness, other, Some(DIED)).await;

    undo(&harness, &merge_of(&harness, &merged).await).await;
    assert_shown(&harness, other, None).await;
    assert_shown(&harness, LABORATORY, Some(DIED)).await;
}

#[tokio::test]
async fn an_erased_record_leaves_no_death_behind() {
    if !e2e_enabled() {
        return;
    }
    let harness = of_two().await;
    remove(&harness).await;
    assert_shown(&harness, LABORATORY, Some(DIED)).await;
    let erasure = asked(&harness.store, (HOSPITAL.0, HOSPITAL.1, "")).await;
    erased(&harness.store, &erasure).await.expect("it goes");
    let left: i64 = sqlx::query_scalar("SELECT count(*) FROM pix.death_left")
        .fetch_one(harness.store.pool())
        .await
        .expect("the count");
    assert_eq!(0, left, "nothing is left of it");
    assert_shown(&harness, LABORATORY, None).await;
}

/// Sets the store back to where 0133 left it.
async fn before_the_upgrade(harness: &Harness) {
    let owner = admin(harness.postgres()).await;
    for statement in [
        "DROP TRIGGER person_deaths_merged ON pix.person",
        "DROP TRIGGER source_record_death_left ON pix.source_record",
        "DROP TABLE pix.death_left, pix.death_load",
        "DROP FUNCTION pix.serve_deaths_merged(), pix.serve_deaths_erased(), pix.leave_death(),
             pix.death_taken_back(uuid, uuid, timestamptz), pix.survivors(uuid[]),
             pix.with_death(jsonb, jsonb), pix.death(jsonb)",
        "ALTER TABLE pix.person_served DROP COLUMN deceased",
        "DELETE FROM pix._sqlx_migrations WHERE version IN (134, 135)",
    ] {
        sqlx::query(statement)
            .execute(&owner)
            .await
            .expect("the store is set back");
    }
}

/// The messages that wait for a subscriber, opened, in the order they were written.
async fn waits(harness: &Harness) -> Vec<String> {
    let rows: Vec<(Uuid, Vec<u8>)> = sqlx::query_as(
        "SELECT id, payload_sealed FROM pix.outbox
         WHERE channel = 'pmir' AND delivered_at IS NULL ORDER BY created_at, id",
    )
    .fetch_all(harness.store.pool())
    .await
    .expect("the outbox reads");
    rows.into_iter()
        .map(|(id, sealed)| {
            let payload = harness.store.sealer().open(id, &sealed).expect("it opens");
            payload.expose().to_owned()
        })
        .collect()
}

#[tokio::test]
async fn an_upgrade_shows_the_deaths_and_sends_them_once_while_nothing_else_waits() {
    if !e2e_enabled() {
        return;
    }
    let harness = Harness::start_feeding(synthetic_seeds()).await;
    source(&harness, HOSPITAL, &dead()).await;
    source(&harness, LABORATORY, &json!({})).await;
    subscribe(&harness.store, "Patient", "https://ehr.example.org/pmir").await;
    before_the_upgrade(&harness).await;
    schema::apply(&harness.store)
        .await
        .expect("the store upgrades");
    assert_shown(&harness, LABORATORY, Some(DIED)).await;

    assert!(waits(&harness).await.is_empty(), "the upgrade sends none");
    assert!(load::step(&harness.store).await.expect("a step"));
    let sent = waits(&harness).await;
    assert_eq!(1, sent.len());
    assert!(sent[0].contains(DIED), "the message states the death");
    assert!(
        !load::step(&harness.store).await.expect("a step"),
        "the next message waits for the one before"
    );
    sqlx::query("UPDATE pix.outbox SET delivered_at = now()")
        .execute(harness.store.pool())
        .await
        .expect("it is delivered");
    assert!(load::step(&harness.store).await.expect("the end is found"));
    assert!(!load::step(&harness.store).await.expect("nothing is open"));
    assert!(waits(&harness).await.is_empty(), "each is sent once");
}

#[tokio::test]
async fn a_death_taken_back_does_not_return_when_its_record_goes_again() {
    if !e2e_enabled() {
        return;
    }
    let harness = of_two().await;
    remove(&harness).await;
    source(&harness, HOSPITAL, &json!({"deceasedBoolean": false})).await;
    remove(&harness).await;
    assert_shown(&harness, LABORATORY, None).await;
}

#[tokio::test]
async fn a_death_that_returned_with_its_record_goes_along_when_a_steward_takes_that_out() {
    if !e2e_enabled() {
        return;
    }
    let harness = of_two().await;
    remove(&harness).await;
    source(&harness, HOSPITAL, &dead()).await;
    take_out(&harness, HOSPITAL).await;
    assert_shown(&harness, LABORATORY, None).await;
    assert_shown(&harness, HOSPITAL, Some(DIED)).await;
}

/// The hospital's second number of the same patient.
const SECOND: (&str, &str) = (HOSPITAL_DOMAIN, "H-2");

/// A server whose hospital replaced the record that states the death by a second one, which the
/// patient had as another person, and states nothing of it there.
async fn replaced() -> Harness {
    let harness = of_two().await;
    let body = serde_json::from_value(patient(&[SECOND], &json!({}))).expect("a patient");
    let answer = harness.feed(SECOND.0, SECOND.1, &body).await;
    assert!(answer.status.is_success(), "{}", answer.body);
    assert_shown(&harness, SECOND, None).await;
    resolved(&harness, HOSPITAL.1, SECOND.1, "Zandvliet", "1987-11-30").await;
    harness
}

#[tokio::test]
async fn a_death_stays_when_its_source_replaces_the_record_until_the_survivor_says_a_word() {
    if !e2e_enabled() {
        return;
    }
    let harness = replaced().await;
    assert_shown(&harness, SECOND, Some(DIED)).await;
    assert_shown(&harness, LABORATORY, Some(DIED)).await;
    let says = async |more: &Value| {
        let body = serde_json::from_value(patient(&[SECOND], more)).expect("a patient");
        let answer = harness.feed(SECOND.0, SECOND.1, &body).await;
        assert!(answer.status.is_success(), "{}", answer.body);
    };
    says(&json!({})).await;
    assert_shown(&harness, SECOND, Some(DIED)).await;
    says(&json!({"deceasedBoolean": false})).await;
    assert_shown(&harness, SECOND, None).await;
    says(&json!({})).await;
    assert_shown(&harness, SECOND, None).await;
}

#[tokio::test]
async fn the_undo_of_a_replacement_takes_the_death_back() {
    if !e2e_enabled() {
        return;
    }
    let harness = replaced().await;
    let merge: String =
        sqlx::query_scalar("SELECT id::text FROM pix.merge ORDER BY made_at DESC LIMIT 1")
            .fetch_one(harness.store.pool())
            .await
            .expect("the merge");
    undo(&harness, &merge).await;
    assert_shown(&harness, SECOND, None).await;
    assert_shown(&harness, HOSPITAL, Some(DIED)).await;
    assert_shown(&harness, LABORATORY, Some(DIED)).await;
}

/// A server whose master identity states the death the hospital reported and took back.
async fn taken_back() -> Harness {
    let harness = Harness::start(with_master()).await;
    source(&harness, HOSPITAL, &dead()).await;
    source(&harness, LABORATORY, &json!({})).await;
    master(&harness, &dead()).await;
    assert_shown(&harness, LABORATORY, Some(DIED)).await;
    source(&harness, HOSPITAL, &json!({"deceasedBoolean": false})).await;
    assert_shown(&harness, LABORATORY, None).await;
    harness
}

#[tokio::test]
async fn the_death_a_master_identity_copied_stays_away_when_the_record_that_took_it_back_goes() {
    if !e2e_enabled() {
        return;
    }
    let harness = taken_back().await;
    remove(&harness).await;
    assert_shown(&harness, LABORATORY, None).await;

    let harness = taken_back().await;
    take_out(&harness, HOSPITAL).await;
    assert_shown(&harness, LABORATORY, None).await;
}

#[tokio::test]
async fn the_death_of_a_master_identity_that_is_gone_ends_when_its_source_takes_it_back() {
    if !e2e_enabled() {
        return;
    }
    let harness = Harness::start(with_master()).await;
    source(&harness, HOSPITAL, &dead()).await;
    source(&harness, LABORATORY, &json!({})).await;
    master(&harness, &dead()).await;
    // As a removal leaves the record: it is marked, and its link closes.
    sqlx::query(
        "WITH gone AS (
             UPDATE pix.source_record r SET removed_at = now() FROM pix.identifier_domain d
             WHERE d.id = r.domain_id AND d.kind = 'master' RETURNING r.id)
         SELECT count(*) FROM gone",
    )
    .execute(harness.store.pool())
    .await
    .expect("the master identity goes");
    sqlx::query(
        "UPDATE pix.link l SET valid = tstzrange(lower(l.valid), clock_timestamp())
         FROM pix.source_record r
         WHERE r.id = l.record_id AND r.removed_at IS NOT NULL AND upper_inf(l.valid)",
    )
    .execute(harness.store.pool())
    .await
    .expect("its link closes");
    assert_shown(&harness, LABORATORY, Some(DIED)).await;
    source(&harness, HOSPITAL, &json!({"deceasedBoolean": false})).await;
    assert_shown(&harness, LABORATORY, None).await;
}

#[tokio::test]
async fn a_subscriber_is_told_when_the_erasure_of_a_removed_record_ends_a_death() {
    if !e2e_enabled() {
        return;
    }
    let harness = Harness::start_feeding(synthetic_seeds()).await;
    source(&harness, HOSPITAL, &dead()).await;
    source(&harness, LABORATORY, &json!({})).await;
    remove(&harness).await;
    subscribe(&harness.store, "Patient", "https://ehr.example.org/pmir").await;
    let of = person(&harness, LABORATORY).await;
    let erasure = asked(&harness.store, (HOSPITAL.0, HOSPITAL.1, "")).await;
    erased(&harness.store, &erasure).await.expect("it goes");
    assert_shown(&harness, LABORATORY, None).await;
    let sent = waits(&harness).await;
    assert_eq!(1, sent.len(), "{sent:?}");
    assert!(sent[0].contains(&of), "it is about the patient");
    assert!(!sent[0].contains("deceased"), "{sent:?}");
}

/// The store of `harness` upgraded from 0133: it shows no death of the hospital's for the
/// laboratory's patient, also after a later message, and has none to send.
async fn assert_held_back(harness: &Harness, why: &str) {
    subscribe(&harness.store, "Patient", "https://ehr.example.org/pmir").await;
    before_the_upgrade(harness).await;
    schema::apply(&harness.store)
        .await
        .expect("the store upgrades");
    let shown = async || {
        death_of(harness, &person(harness, LABORATORY).await)
            .await
            .0
    };
    assert_eq!(Value::Null, shown().await, "{why}");
    assert!(
        !load::step(&harness.store).await.expect("a step"),
        "{why}: nothing is sent"
    );
    source(harness, LABORATORY, &json!({"gender": "other"})).await;
    assert_eq!(Value::Null, shown().await, "{why}: after a message");
}

#[tokio::test]
async fn an_upgrade_shows_no_death_of_a_record_that_was_gone_before_it() {
    if !e2e_enabled() {
        return;
    }
    let harness = Harness::start_feeding(synthetic_seeds()).await;
    source(&harness, HOSPITAL, &dead()).await;
    source(&harness, LABORATORY, &json!({})).await;
    remove(&harness).await;
    assert_held_back(&harness, "removed").await;
    // The same source speaks of the patient again, and removes the record after the upgrade.
    source(&harness, HOSPITAL, &dead()).await;
    assert_shown(&harness, LABORATORY, Some(DIED)).await;
    remove(&harness).await;
    assert_shown(&harness, LABORATORY, Some(DIED)).await;

    let harness = Harness::start_feeding(synthetic_seeds()).await;
    source(&harness, HOSPITAL, &dead()).await;
    source(&harness, LABORATORY, &json!({})).await;
    sqlx::query("UPDATE pix.identifier_domain SET retired_at = now() WHERE system = $1")
        .bind(HOSPITAL_DOMAIN)
        .execute(harness.store.pool())
        .await
        .expect("the domain retires");
    assert_held_back(&harness, "retired").await;
}
