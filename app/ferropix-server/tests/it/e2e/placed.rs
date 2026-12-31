// SPDX-FileCopyrightText: Cadasto B.V.
// SPDX-License-Identifier: BUSL-1.1

//! What a steward says afterwards of a pseudonym nobody could place (#1466), over PostgreSQL
//! 18 and 19.
//!
//! Behind `FERROPIX_E2E`: the list, each answer as ITI-83 shows it, the undo of a merge a
//! pseudonym was made in, and the upgrade of a store with records taken out before. Every
//! name, date and identifier is synthetic.

use ferropix_operator_api::overview::Overview;
use ferropix_operator_api::pseudonym::{PlaceAnswered, PseudonymQuestions, QuestionedPatient};
use ferropix_operator_api::reveal::Revealed;
use ferropix_server::store::schema;
use ferropix_testkit::containers::e2e_enabled;
use ferropix_testkit::synthetic::PRACTICE_DOMAIN;
use http::StatusCode;

use super::admin;
use super::apart::{HOSPITAL, LABORATORY, feed, latest_merge, page, person_of, separate};
use super::merges::{merge, preview, revert, revert_preview};
use super::numbers_at_upgrade::queries;
use super::operator::{document, get, post};
use super::pixm::{Answer, Harness};
use super::pseudonyms::{current_and_old, started};
use super::taken_out::{
    HOSPITAL_FIRST, LABORATORY_FIRST, asked, made_while_one, merged, only, open_questions,
    taken_out_as,
};

/// The open questions as the steward's list reads them.
async fn listed(harness: &Harness) -> PseudonymQuestions {
    let list = get(harness, "/operator/pseudonyms/questions").await;
    document(&list, "the list")
}

/// Answers the question `id` with `whose`.
async fn answered(harness: &Harness, id: &str, whose: &str) -> Answer {
    let uri = format!("/operator/pseudonyms/questions/{id}/answer");
    let body = format!(r#"{{"whose":"{whose}","reason":"read in the record"}}"#);
    post(harness, &uri, &body).await
}

/// The pseudonym of the question `id`, revealed at the patient of the record `value`.
async fn revealed(harness: &Harness, value: &str, id: &str) -> String {
    let person = person_of(harness, value).await;
    let uri = format!("/operator/persons/{person}/reveal");
    let body = format!(r#"{{"target":{{"question":"{id}"}},"reason":"to look it up"}}"#);
    let answer: Revealed = document(&post(harness, &uri, &body).await, "the reveal");
    answer.value.0
}

/// Whether ITI-83 names `pseudonym` at the patient of `record`, current or old.
async fn names(harness: &Harness, record: (&str, &str), pseudonym: &str) -> bool {
    let (current, old) = current_and_old(&asked(harness, record).await);
    assert_eq!(1, current.len(), "{record:?} has one current pseudonym");
    current.iter().chain(&old).any(|one| one == pseudonym)
}

/// At whom ITI-83 names `pseudonym`: the hospital's patient, the laboratory's.
async fn named_at(harness: &Harness, pseudonym: &str) -> (bool, bool) {
    (
        names(harness, HOSPITAL, pseudonym).await,
        names(harness, LABORATORY, pseudonym).await,
    )
}

#[tokio::test]
async fn the_answer_gives_the_pseudonym_to_the_patient_it_names() {
    if !e2e_enabled() {
        return;
    }
    for (whose, at) in [
        ("first", (true, false)),
        ("second", (false, true)),
        ("neither", (false, false)),
    ] {
        let (harness, made) = made_while_one(HOSPITAL_FIRST).await;
        let taken = taken_out_as(&harness, "unknown").await;
        assert_eq!(StatusCode::OK, taken.status, "{}", taken.body);
        assert_eq!((false, false), named_at(&harness, &made).await);
        let list = listed(&harness).await;
        assert_eq!((1, 1), (list.total, list.rows.len()));
        let row = &list.rows[0];
        assert!(row.aside, "named at nobody");
        assert!(made.ends_with(&row.last.0) && made != row.last.0, "masked");
        assert_eq!(made, revealed(&harness, "H-1", &row.id).await);
        assert_eq!(made, revealed(&harness, "L-1", &row.id).await);
        let person =
            |one: &Option<QuestionedPatient>| one.as_ref().expect("a patient").person.clone();
        assert_eq!(
            person(&row.first),
            person_of(&harness, "H-1").await.to_string()
        );
        assert_eq!(
            person(&row.second),
            person_of(&harness, "L-1").await.to_string()
        );
        let answer = answered(&harness, &row.id, whose).await;
        let placed: PlaceAnswered = document(&answer, "the answer");
        assert_eq!(whose != "neither", placed.merge.is_some(), "{whose}");
        assert_eq!(at, named_at(&harness, &made).await, "{whose}");
        assert_eq!(0, listed(&harness).await.total, "{whose}: it is answered");
        let again = answered(&harness, &row.id, whose).await;
        assert_eq!(StatusCode::CONFLICT, again.status, "{}", again.body);
    }
}

#[tokio::test]
async fn an_open_question_is_counted_with_the_others() {
    if !e2e_enabled() {
        return;
    }
    let (harness, _made) = made_while_one(HOSPITAL_FIRST).await;
    let taken = taken_out_as(&harness, "unknown").await;
    assert_eq!(StatusCode::OK, taken.status, "{}", taken.body);
    let overview: Overview = document(&get(&harness, "/operator/overview").await, "the overview");
    assert_eq!((1, 0), (overview.questions.open, overview.questions.deaths));
}

#[tokio::test]
async fn an_answer_to_no_question_is_not_found() {
    if !e2e_enabled() {
        return;
    }
    let harness = started().await;
    let answer = answered(&harness, "00000000-0000-7000-8000-000000000000", "first").await;
    assert_eq!(StatusCode::NOT_FOUND, answer.status, "{}", answer.body);
}

/// Two persons a steward merged, and the pseudonym made since.
async fn made_while_merged() -> (Harness, String) {
    let harness = started().await;
    feed(&harness, HOSPITAL, "Ada", None).await;
    feed(&harness, LABORATORY, "Bea", None).await;
    let hospital = person_of(&harness, "H-1").await.to_string();
    let laboratory = person_of(&harness, "L-1").await.to_string();
    let seen = preview(&harness, &hospital, &laboratory).await;
    let done = merge(&harness, &seen).await;
    assert_eq!(StatusCode::OK, done.status, "{}", done.body);
    let made = only(&harness, HOSPITAL).await;
    (harness, made)
}

#[tokio::test]
async fn the_undo_of_a_merge_asks_whose_a_pseudonym_made_in_it_is() {
    if !e2e_enabled() {
        return;
    }
    for (whose, at) in [
        ("this-patient", (true, false)),
        ("other-patient", (false, true)),
        ("unknown", (false, false)),
    ] {
        let (harness, made) = made_while_merged().await;
        let merge = latest_merge(&harness).await;
        let seen = revert_preview(&harness, &merge).await;
        let refused = revert(&harness, &merge, &seen).await;
        assert_eq!(StatusCode::CONFLICT, refused.status, "{}", refused.body);
        assert!(refused.body.contains("whose-pseudonym"), "{}", refused.body);
        assert_eq!((true, true), named_at(&harness, &made).await, "unchanged");
        let body = format!(
            r#"{{"survivor_version":"{}","pseudonyms":"{whose}","reason":"two patients"}}"#,
            seen.survivor.version
        );
        let undone = post(&harness, &format!("/operator/merges/{merge}/revert"), &body).await;
        assert_eq!(StatusCode::OK, undone.status, "{}", undone.body);
        assert_eq!(at, named_at(&harness, &made).await, "{whose}");
        let open = i64::from(whose == "unknown");
        assert_eq!(open, open_questions(&harness).await, "{whose}");
    }
}

#[tokio::test]
async fn a_record_an_earlier_merge_brought_waits_for_the_undo_of_the_later_one() {
    if !e2e_enabled() {
        return;
    }
    let (harness, hospital, laboratory) = merged(HOSPITAL_FIRST).await;
    feed(&harness, (PRACTICE_DOMAIN, "P-1"), "Cor", None).await;
    let first = person_of(&harness, "H-1").await.to_string();
    let third = person_of(&harness, "P-1").await.to_string();
    let seen = preview(&harness, &first, &third).await;
    let done = merge(&harness, &seen).await;
    assert_eq!(StatusCode::OK, done.status, "{}", done.body);
    let before = page(&harness, "H-1").await;
    let version = before
        .records
        .iter()
        .find(|record| record.domain.system == LABORATORY.0)
        .expect("the laboratory's record")
        .version;
    let taken = separate(&harness, &before, version, "two patients").await;
    assert_eq!(StatusCode::CONFLICT, taken.status, "{}", taken.body);
    assert!(taken.body.contains("later-merge"), "{}", taken.body);
    let (current, old) = current_and_old(&asked(&harness, HOSPITAL).await);
    assert_eq!(
        (vec![hospital], vec![laboratory]),
        (current, old),
        "as it was"
    );
}

/// Sets the store back to where 0117 left it.
async fn before_the_upgrade(harness: &Harness) {
    let owner = admin(harness.postgres()).await;
    for statement in [
        "DROP TABLE pix.pseudonym_question",
        "DROP FUNCTION pix.hand_over(uuid, uuid, boolean)",
        "ALTER TABLE pix.pseudonym DROP COLUMN minted_for",
        "DELETE FROM pix._sqlx_migrations WHERE version IN (118, 119)",
    ] {
        sqlx::query(statement)
            .execute(&owner)
            .await
            .expect("the store is set back to where 0117 left it");
    }
}

/// Takes the laboratory's record out as the versions before 0118 did, which left every
/// pseudonym where it stood, and upgrades the store. Returns what the query of the upgrade page
/// counts before it: the questions, and those about one that is then shown at nobody.
async fn taken_out_before(harness: &Harness) -> (i64, i64) {
    before_the_upgrade(harness).await;
    for statement in [
        "WITH moved AS (
             UPDATE pix.link SET valid = tstzrange(lower(valid), clock_timestamp())
             WHERE upper_inf(valid)
               AND record_id = (SELECT id FROM pix.source_record WHERE identifier_value = 'L-1')
             RETURNING record_id, person_id
         ), made AS (
             INSERT INTO pix.person DEFAULT VALUES RETURNING id
         )
         INSERT INTO pix.steward_action (kind, actor, person_id, second_person_id, record_id, reason)
         SELECT 'separate', 'synthetic-steward', m.person_id, p.id, m.record_id, 'two patients'
         FROM moved m, made p",
        "INSERT INTO pix.link (record_id, person_id, kind, valid, made_by)
         SELECT record_id, second_person_id, 'steward', tstzrange(clock_timestamp(), NULL), actor
         FROM pix.steward_action WHERE kind = 'separate'",
    ] {
        sqlx::query(statement)
            .execute(harness.store.pool())
            .await
            .expect("the record is taken out");
    }
    let query = queries().pop().expect("the last query of the page");
    let counted = sqlx::query_as(sqlx::AssertSqlSafe(query))
        .fetch_one(harness.store.pool())
        .await
        .expect("the query of the page runs");
    schema::apply(&harness.store)
        .await
        .expect("the store upgrades");
    counted
}

#[tokio::test]
async fn the_upgrade_asks_whose_a_current_pseudonym_is_and_leaves_it_until_the_answer() {
    if !e2e_enabled() {
        return;
    }
    for (order, whose, at) in [
        (HOSPITAL_FIRST, "first", (true, false)),
        (HOSPITAL_FIRST, "second", (false, true)),
        (LABORATORY_FIRST, "second", (false, true)),
        (LABORATORY_FIRST, "neither", (false, false)),
    ] {
        let (harness, made) = made_while_one(order).await;
        assert_eq!(
            (1, 0),
            taken_out_before(&harness).await,
            "the page counts it"
        );
        assert_eq!((true, false), named_at(&harness, &made).await, "it stays");
        let list = listed(&harness).await;
        assert_eq!(1, list.total, "a steward is asked");
        assert!(!list.rows[0].aside, "the first patient has it meanwhile");
        let answer = answered(&harness, &list.rows[0].id, whose).await;
        assert_eq!(StatusCode::OK, answer.status, "{}", answer.body);
        assert_eq!(at, named_at(&harness, &made).await, "{whose}");
        assert_eq!(0, open_questions(&harness).await, "{whose}");
    }
}

#[tokio::test]
async fn the_upgrade_takes_a_former_pseudonym_from_the_other_patient_and_asks() {
    if !e2e_enabled() {
        return;
    }
    let (harness, hospital, laboratory) = merged(HOSPITAL_FIRST).await;
    assert!(names(&harness, HOSPITAL, &laboratory).await, "as old");
    assert_eq!(
        (1, 1),
        taken_out_before(&harness).await,
        "the page counts it"
    );
    assert_eq!((true, false), named_at(&harness, &hospital).await);
    assert_eq!((false, false), named_at(&harness, &laboratory).await);
    let list = listed(&harness).await;
    assert_eq!(1, list.total);
    assert!(list.rows[0].aside, "it is named at nobody");
    let answer = answered(&harness, &list.rows[0].id, "second").await;
    assert_eq!(StatusCode::OK, answer.status, "{}", answer.body);
    assert_eq!((false, true), named_at(&harness, &laboratory).await);
}
