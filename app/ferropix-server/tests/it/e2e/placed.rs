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
use ferropix_testkit::synthetic::{HOSPITAL_DOMAIN, LABORATORY_DOMAIN, PRACTICE_DOMAIN};
use http::StatusCode;

use super::admin;
use super::apart::{
    HOSPITAL, LABORATORY, feed, latest_merge, merged_by, page, person_of, separate, undo_latest,
};
use super::merges::{merge, preview, revert, revert_preview};
use super::numbers_at_upgrade::queries;
use super::operator::{document, get, post};
use super::pixm::{Answer, Harness};
use super::pseudonyms::{current_and_old, started};
use super::returned::posted;
use super::taken_out::{
    HOSPITAL_FIRST, LABORATORY_FIRST, asked, asked_about, made_while_one, merged, only,
    open_questions, taken_out,
};

/// The open questions as the steward's list reads them.
pub(super) async fn listed(harness: &Harness) -> PseudonymQuestions {
    let list = get(harness, "/operator/pseudonyms/questions").await;
    document(&list, "the list")
}

/// What the answer `whose` to the question `id` sends: `other` is the one other patient.
pub(super) async fn whose_it_is(harness: &Harness, id: &str, whose: &str) -> String {
    if whose != "other" {
        return whose.to_owned();
    }
    let list = listed(harness).await;
    let mut rows = list.rows.iter().chain(&list.answered);
    let row = rows.find(|row| row.id == id).expect("the question");
    assert_eq!(1, row.others.len(), "one other patient");
    row.others[0].person.clone()
}

/// Answers the question `id` with `whose`, as [`whose_it_is`] reads it.
pub(super) async fn answered(harness: &Harness, id: &str, whose: &str) -> Answer {
    let whose = whose_it_is(harness, id, whose).await;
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
pub(super) async fn named_at(harness: &Harness, pseudonym: &str) -> (bool, bool) {
    (
        names(harness, HOSPITAL, pseudonym).await,
        names(harness, LABORATORY, pseudonym).await,
    )
}

/// Whether the question shows a number of `domain` at the patient, masked to one character.
fn numbered(patient: Option<&QuestionedPatient>, domain: &str) -> bool {
    let numbers = &patient.expect("a patient").numbers;
    numbers
        .iter()
        .any(|one| one.domain.system == domain && one.last.0 == "1")
}

#[tokio::test]
async fn the_answer_gives_the_pseudonym_to_the_patient_it_names() {
    if !e2e_enabled() {
        return;
    }
    for (whose, at) in [
        ("first", (true, false)),
        ("other", (false, true)),
        ("neither", (false, false)),
    ] {
        let (harness, made) = made_while_one(HOSPITAL_FIRST).await;
        let taken = taken_out(&harness).await;
        assert_eq!(StatusCode::OK, taken.status, "{}", taken.body);
        assert_eq!((true, false), named_at(&harness, &made).await, "it stays");
        let list = listed(&harness).await;
        assert_eq!((1, 1), (list.total, list.rows.len()));
        let row = &list.rows[0];
        assert!(!row.aside, "the first patient has it meanwhile");
        assert!(made.ends_with(&row.last.0) && made != row.last.0, "masked");
        assert_eq!(made, revealed(&harness, "H-1", &row.id).await);
        assert_eq!(made, revealed(&harness, "L-1", &row.id).await);
        let person = |one: Option<&QuestionedPatient>| one.expect("a patient").person.clone();
        assert_eq!(
            person(row.first.as_ref()),
            person_of(&harness, "H-1").await.to_string()
        );
        assert_eq!(
            person(row.others.first()),
            person_of(&harness, "L-1").await.to_string()
        );
        assert!(
            numbered(row.first.as_ref(), HOSPITAL_DOMAIN)
                && numbered(row.others.first(), LABORATORY_DOMAIN)
        );
        assert!(
            !numbered(row.first.as_ref(), LABORATORY_DOMAIN)
                && !numbered(row.others.first(), HOSPITAL_DOMAIN)
        );
        let sent = whose_it_is(&harness, &row.id, whose).await;
        let answer = answered(&harness, &row.id, &sent).await;
        let placed: PlaceAnswered = document(&answer, "the answer");
        assert_eq!(whose == "other", placed.merge.is_some(), "{whose}");
        assert_eq!(at, named_at(&harness, &made).await, "{whose}");
        assert_eq!(0, listed(&harness).await.total, "{whose}: it is answered");
        let again = answered(&harness, &row.id, &sent).await;
        assert_eq!(StatusCode::CONFLICT, again.status, "{}", again.body);
    }
}

#[tokio::test]
async fn an_open_question_is_counted_with_the_others() {
    if !e2e_enabled() {
        return;
    }
    let (harness, _made) = made_while_one(HOSPITAL_FIRST).await;
    let taken = taken_out(&harness).await;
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
        ("first", (true, false)),
        ("other", (false, true)),
        ("neither", (false, false)),
    ] {
        let (harness, made) = made_while_merged().await;
        let merge = latest_merge(&harness).await;
        let seen = revert_preview(&harness, &merge).await;
        let undone = revert(&harness, &merge, &seen).await;
        assert_eq!(StatusCode::OK, undone.status, "{}", undone.body);
        assert_eq!((true, false), named_at(&harness, &made).await, "it stays");
        let rows = asked_about(&harness, &undone).await;
        assert_eq!((1, false), (rows.len(), rows[0].aside));
        let answer = answered(&harness, &rows[0].id, whose).await;
        assert_eq!(StatusCode::OK, answer.status, "{}", answer.body);
        assert_eq!(at, named_at(&harness, &made).await, "{whose}");
        assert_eq!(0, open_questions(&harness).await, "{whose}");
    }
}

/// Leaves the pseudonym in question on `harness`, which its first patient has, at nobody, by
/// the undo of an answer that gave it to the second.
pub(super) async fn set_aside(harness: &Harness) {
    let asked = listed(harness).await.rows[0].id.clone();
    let answer = answered(harness, &asked, "other").await;
    assert_eq!(StatusCode::OK, answer.status, "{}", answer.body);
    undo_latest(harness).await;
    let list = listed(harness).await;
    assert_eq!((&asked, true), (&list.rows[0].id, list.rows[0].aside));
}

#[tokio::test]
async fn the_list_reads_the_questions_an_act_named_alone() {
    if !e2e_enabled() {
        return;
    }
    let (harness, _hospital, _laboratory) = merged(HOSPITAL_FIRST).await;
    let taken = taken_out(&harness).await;
    let rows = asked_about(&harness, &taken).await;
    assert_eq!(2, rows.len(), "one for each patient's own");
    for row in &rows {
        let uri = format!("/operator/pseudonyms/questions?ids={}", row.id);
        let list: PseudonymQuestions = document(&get(&harness, &uri).await, "the list");
        assert_eq!((1, &row.id), (list.total, &list.rows[0].id));
    }
    let refused = get(&harness, "/operator/pseudonyms/questions?ids=one").await;
    assert_eq!(StatusCode::BAD_REQUEST, refused.status, "{}", refused.body);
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
        "DROP TABLE pix.pseudonym_question_other, pix.pseudonym_question",
        "DROP FUNCTION pix.question_stated()",
        "ALTER TABLE pix.outbox DROP COLUMN decides",
        "ALTER TABLE pix.pseudonym_load DROP COLUMN questions",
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

/// Takes the laboratory's record out as the versions before 0118 did by an action of `kind`,
/// which left every pseudonym where it stood.
pub(super) async fn taken_out_before(harness: &Harness, kind: &str) {
    left_before(harness, kind, "L-1").await;
}

/// Takes the record `value` out by an action of `kind`, as [`taken_out_before`] does.
pub(super) async fn left_before(harness: &Harness, kind: &str, value: &str) {
    for statement in [
        "WITH moved AS (
             UPDATE pix.link SET valid = tstzrange(lower(valid), clock_timestamp())
             WHERE upper_inf(valid)
               AND record_id = (SELECT id FROM pix.source_record WHERE identifier_value = $2)
             RETURNING record_id, person_id
         ), made AS (
             INSERT INTO pix.person DEFAULT VALUES RETURNING id
         )
         INSERT INTO pix.steward_action (kind, actor, person_id, second_person_id, record_id, reason)
         SELECT $1, 'synthetic-steward', m.person_id, p.id, m.record_id, 'two patients'
         FROM moved m, made p",
        "INSERT INTO pix.link (record_id, person_id, kind, valid, made_by)
         SELECT a.record_id, a.second_person_id, 'steward', tstzrange(clock_timestamp(), NULL), a.actor
         FROM pix.steward_action a JOIN pix.source_record r ON r.id = a.record_id
         WHERE a.kind = $1 AND r.identifier_value = $2",
    ] {
        sqlx::query(statement)
            .bind(kind)
            .bind(value)
            .execute(harness.store.pool())
            .await
            .expect("the record is taken out");
    }
}

/// Undoes the latest merge as the versions before 0118 did: the records it moved go back, and
/// the pseudonyms stay where they stood.
async fn undone_before(harness: &Harness) {
    for statement in [
        "WITH back AS (
             UPDATE pix.link l SET valid = tstzrange(lower(l.valid), clock_timestamp())
             FROM pix.merge_effect e JOIN pix.merge m ON m.id = e.merge_id
             WHERE m.reverted_at IS NULL AND l.record_id = e.record_id AND upper_inf(l.valid)
               AND l.person_id = m.survivor_id
             RETURNING l.record_id, e.from_person
         )
         INSERT INTO pix.link (record_id, person_id, kind, valid, made_by)
         SELECT record_id, from_person, 'steward', tstzrange(clock_timestamp(), NULL),
                'synthetic-steward'
         FROM back",
        "WITH undone AS (
             UPDATE pix.merge SET reverted_at = now(), reverted_by = 'synthetic-steward',
                 revert_reason = 'two patients'
             WHERE reverted_at IS NULL RETURNING merged_id
         )
         UPDATE pix.person SET status = 'active', merged_into = NULL
         WHERE id IN (SELECT merged_id FROM undone)",
    ] {
        sqlx::query(statement)
            .execute(harness.store.pool())
            .await
            .expect("the merge is undone");
    }
}

/// Upgrades the store from 0117. Returns what the query of the upgrade page counts before it:
/// the questions, and those about one that is then shown at nobody.
pub(super) async fn upgraded(harness: &Harness) -> (i64, i64) {
    before_the_upgrade(harness).await;
    let mut queries = queries().into_iter();
    let query = queries
        .find(|query| query.starts_with("WITH RECURSIVE same"))
        .expect("the query about the questions");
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
        (HOSPITAL_FIRST, "other", (false, true)),
        (LABORATORY_FIRST, "other", (false, true)),
        (LABORATORY_FIRST, "neither", (false, false)),
    ] {
        let (harness, made) = made_while_one(order).await;
        taken_out_before(&harness, "separate").await;
        assert_eq!((1, 0), upgraded(&harness).await, "the page counts it");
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
    taken_out_before(&harness, "separate").await;
    assert_eq!((2, 1), upgraded(&harness).await, "the page counts it");
    assert_eq!((true, false), named_at(&harness, &hospital).await);
    assert_eq!((false, false), named_at(&harness, &laboratory).await);
    let list = listed(&harness).await;
    assert_eq!(2, list.total, "the hospital's own was in use too");
    assert!(!list.rows[0].aside, "and stays");
    assert!(list.rows[1].aside, "it is named at nobody");
    let answer = answered(&harness, &list.rows[1].id, "other").await;
    assert_eq!(StatusCode::OK, answer.status, "{}", answer.body);
    assert_eq!((false, true), named_at(&harness, &laboratory).await);
}

/// Asserts that the upgrade asks about the laboratory's former pseudonym `value`, with
/// `counted` on the page, that the patient of the record `at` is the second of the question, and that the answer gives it
/// to them. Returns the first patient the question names.
async fn asked_at_the_upgrade(
    harness: &Harness,
    counted: (i64, i64),
    (value, at): (&str, &str),
) -> Option<String> {
    assert_eq!(counted, upgraded(harness).await, "the page counts it");
    let list = listed(harness).await;
    assert_eq!(counted.0.unsigned_abs(), list.total, "a steward is asked");
    let mut rows = list.rows.iter();
    let row = rows.find(|row| value.ends_with(&row.last.0));
    let row = row.expect("the question about it");
    assert!(row.aside, "it is named at nobody");
    let second = row.others.first().expect("whose record was taken out");
    assert_eq!(second.person, person_of(harness, at).await.to_string());
    assert!(!names(harness, HOSPITAL, value).await, "not at the first");
    let answer = answered(harness, &row.id, "other").await;
    assert_eq!(StatusCode::OK, answer.status, "{}", answer.body);
    row.first.as_ref().map(|first| first.person.clone())
}

#[tokio::test]
async fn the_upgrade_asks_about_a_first_patient_who_was_merged_on_since() {
    if !e2e_enabled() {
        return;
    }
    let (harness, _hospital, laboratory) = merged(HOSPITAL_FIRST).await;
    taken_out_before(&harness, "separate").await;
    feed(&harness, (PRACTICE_DOMAIN, "P-1"), "Cor", None).await;
    let first = person_of(&harness, "H-1").await.to_string();
    let survivor = person_of(&harness, "P-1").await.to_string();
    let seen = preview(&harness, &survivor, &first).await;
    let done = merge(&harness, &seen).await;
    assert_eq!(StatusCode::OK, done.status, "{}", done.body);
    assert_eq!(survivor, person_of(&harness, "H-1").await.to_string());
    let named = asked_at_the_upgrade(&harness, (2, 2), (&laboratory, "L-1")).await;
    assert_eq!(Some(survivor), named, "who the first patient is now");
    assert_eq!((false, true), named_at(&harness, &laboratory).await);
}

#[tokio::test]
async fn the_upgrade_asks_about_a_record_its_source_replaced_since() {
    if !e2e_enabled() {
        return;
    }
    let (harness, _hospital, laboratory) = merged(HOSPITAL_FIRST).await;
    taken_out_before(&harness, "separate").await;
    merged_by(&harness, LABORATORY_DOMAIN, "L-1", "L-2").await;
    let first = person_of(&harness, "H-1").await.to_string();
    let named = asked_at_the_upgrade(&harness, (2, 1), (&laboratory, "L-2")).await;
    assert_eq!(Some(first), named);
    assert!(names(&harness, (LABORATORY_DOMAIN, "L-2"), &laboratory).await);
}

#[tokio::test]
async fn the_upgrade_asks_about_a_pseudonym_the_undo_of_the_merge_left_without_a_record() {
    if !e2e_enabled() {
        return;
    }
    for (order, counted) in [(HOSPITAL_FIRST, (2, 1)), (LABORATORY_FIRST, (1, 1))] {
        let (harness, hospital, laboratory) = merged(order).await;
        taken_out_before(&harness, "separate").await;
        undone_before(&harness).await;
        let named = asked_at_the_upgrade(&harness, counted, (&laboratory, "L-1")).await;
        assert_eq!(None, named, "{order:?}: it was made for the second alone");
        assert_eq!((false, true), named_at(&harness, &laboratory).await);
        assert_eq!((true, false), named_at(&harness, &hospital).await);
    }
}

#[tokio::test]
async fn the_upgrade_asks_about_a_record_that_left_by_a_corrected_number() {
    if !e2e_enabled() {
        return;
    }
    let (harness, made) = made_while_one(HOSPITAL_FIRST).await;
    taken_out_before(&harness, "correct-number").await;
    assert_eq!((1, 0), upgraded(&harness).await, "the page counts it");
    let list = listed(&harness).await;
    assert_eq!((1, false), (list.total, list.rows[0].aside));
    assert_eq!((true, false), named_at(&harness, &made).await);
}

#[tokio::test]
async fn the_upgrade_asks_whoever_the_pseudonym_was_made_for() {
    if !e2e_enabled() {
        return;
    }
    for (kind, [first, second]) in [
        ("correct-number", HOSPITAL_FIRST),
        ("correct-number", LABORATORY_FIRST),
        ("separate", HOSPITAL_FIRST),
        ("separate", LABORATORY_FIRST),
    ] {
        let harness = started().await;
        feed(&harness, first, "Ada", Some(0)).await;
        let made = only(&harness, first).await;
        feed(&harness, second, "Ada", Some(0)).await;
        taken_out_before(&harness, kind).await;
        let counted = upgraded(&harness).await;
        assert_eq!((1, 0), counted, "{first:?}: the page counts it");
        let list = listed(&harness).await;
        assert_eq!((1, false), (list.total, list.rows[0].aside), "{first:?}");
        assert_eq!((true, false), named_at(&harness, &made).await, "{first:?}");
    }
}

#[tokio::test]
async fn the_undo_of_an_answer_opens_its_question_again() {
    if !e2e_enabled() {
        return;
    }
    let (harness, made) = made_while_one(HOSPITAL_FIRST).await;
    let taken = taken_out(&harness).await;
    assert_eq!(StatusCode::OK, taken.status, "{}", taken.body);
    let asked = listed(&harness).await.rows[0].id.clone();
    for (whose, at) in [("other", (false, true)), ("first", (true, false))] {
        let answer = answered(&harness, &asked, whose).await;
        assert_eq!(StatusCode::OK, answer.status, "{}", answer.body);
        assert_eq!(at, named_at(&harness, &made).await, "{whose}");
        undo_latest(&harness).await;
        assert_eq!((false, false), named_at(&harness, &made).await, "{whose}");
        let list = listed(&harness).await;
        assert_eq!(1, list.total, "{whose}: it is asked again");
        assert_eq!((&asked, true), (&list.rows[0].id, list.rows[0].aside));
        let overview = get(&harness, "/operator/overview").await;
        let overview: Overview = document(&overview, "the overview");
        assert_eq!(1, overview.questions.open, "{whose}: and counted");
    }
}

#[tokio::test]
async fn the_undo_of_an_answer_to_the_upgrade_opens_its_question_again() {
    if !e2e_enabled() {
        return;
    }
    let (harness, made) = made_while_one(HOSPITAL_FIRST).await;
    taken_out_before(&harness, "separate").await;
    assert_eq!((1, 0), upgraded(&harness).await, "the page counts it");
    let asked = listed(&harness).await.rows[0].id.clone();
    let answer = answered(&harness, &asked, "other").await;
    assert_eq!(StatusCode::OK, answer.status, "{}", answer.body);
    undo_latest(&harness).await;
    assert_eq!((false, false), named_at(&harness, &made).await);
    let list = listed(&harness).await;
    assert_eq!(1, list.total, "it is asked again");
    assert!(list.rows[0].aside, "the first patient has another one now");
    let answer = answered(&harness, &asked, "first").await;
    assert_eq!(StatusCode::OK, answer.status, "{}", answer.body);
    assert_eq!((true, false), named_at(&harness, &made).await);
}

#[tokio::test]
async fn the_undo_of_a_pseudonym_given_back_opens_the_question_it_closed() {
    if !e2e_enabled() {
        return;
    }
    let (harness, made) = made_while_one(HOSPITAL_FIRST).await;
    let taken = taken_out(&harness).await;
    assert_eq!(StatusCode::OK, taken.status, "{}", taken.body);
    set_aside(&harness).await;
    let given = posted(&harness, "H-1", &made).await;
    assert_eq!(StatusCode::OK, given.status, "{}", given.body);
    assert_eq!(0, open_questions(&harness).await, "it is answered");
    undo_latest(&harness).await;
    assert_eq!((false, false), named_at(&harness, &made).await);
    assert_eq!(1, open_questions(&harness).await, "it is asked again");
}

#[tokio::test]
async fn a_question_answered_with_neither_stays_closed() {
    if !e2e_enabled() {
        return;
    }
    let (harness, made) = made_while_one(HOSPITAL_FIRST).await;
    let taken = taken_out(&harness).await;
    assert_eq!(StatusCode::OK, taken.status, "{}", taken.body);
    let asked = listed(&harness).await.rows[0].id.clone();
    let answer = answered(&harness, &asked, "neither").await;
    assert_eq!(StatusCode::OK, answer.status, "{}", answer.body);
    let given = posted(&harness, "H-1", &made).await;
    assert_eq!(StatusCode::OK, given.status, "{}", given.body);
    undo_latest(&harness).await;
    assert_eq!((false, false), named_at(&harness, &made).await);
    assert_eq!(0, open_questions(&harness).await, "somebody looked");
}
