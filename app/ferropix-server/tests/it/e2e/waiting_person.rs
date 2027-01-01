// SPDX-FileCopyrightText: Cadasto B.V.
// SPDX-License-Identifier: BUSL-1.1

//! A message about another person under a number of a `local` domain, which waits for a
//! steward, behind `FERROPIX_E2E` (#1428). No specification governs this: our own design.
//! Every name, date and identifier is synthetic.

use ferropix_operator_api::problem::Problem;
use ferropix_operator_api::question::{self, Kind, Verdict};
use ferropix_server::feed::waiting::answer::{self, Answer};
use ferropix_server::feed::{Context, Feeder};
use ferropix_server::store::record::Channel;
use ferropix_server::store::{Store, reseal};
use ferropix_testkit::containers::e2e_enabled;
use ferropix_testkit::synthetic::HOSPITAL_DOMAIN;
use http::{Method, StatusCode};
use uuid::Uuid;

use super::decisions::patient;
use super::fed_message::{FACES, Face, ILSE, MIRA, Message, Sent};
use super::feeds::condition;
use super::operator::{document, get, post};
use super::pixm;
use super::pseudonyms::{EHR, NAMESPACE, ask, pseudonyms, started};
use super::{APP_ROLE, fresh_key, settings};

/// What a question is on and how much waits for its answer: its id, its state, the version of
/// its record, its last message and how many wait.
pub(super) type Question = (Uuid, String, i32, Option<Uuid>, i64);

/// The questions, the first asked first.
pub(super) async fn questions(sent: &Sent) -> Vec<Question> {
    sqlx::query_as(
        "SELECT q.id, q.state, r.head_version,
                (SELECT m.id FROM pix.waiting_message m WHERE m.question_id = q.id
                 ORDER BY m.id DESC LIMIT 1),
                (SELECT count(*) FROM pix.waiting_message m WHERE m.question_id = q.id)
         FROM pix.holder_question q JOIN pix.source_record r ON r.id = q.record_id
         ORDER BY q.id",
    )
    .fetch_all(sent.store().pool())
    .await
    .expect("the questions read")
}

/// The one question there is, and the answer of a steward who was shown it.
pub(super) async fn asked(sent: &Sent, waiting: i64) -> Answer {
    let questions = questions(sent).await;
    let [(question, state, version, Some(message), count)] = questions.as_slice() else {
        panic!("one question: {questions:?}");
    };
    assert_eq!(("open", waiting), (state.as_str(), *count));
    Answer {
        question: *question,
        version: *version,
        message: *message,
        reason: String::from("looked at the papers"),
    }
}

/// The steward.
fn steward() -> Context {
    Context {
        actor: String::from("steward"),
        channel: Channel::Fhir,
        request_id: None,
        zone: None,
    }
}

/// Posts the `verdict` of `answer` as a steward.
pub(super) async fn answered(sent: &Sent, answer: &Answer, verdict: Verdict) -> pixm::Answer {
    let body = question::Answer {
        verdict,
        version: answer.version,
        message: answer.message.to_string(),
        reason: answer.reason.clone(),
    };
    let body = serde_json::to_string(&body).expect("an answer serializes");
    let uri = format!("/operator/questions/{}/answer", answer.question);
    post(sent.pix(), &uri, &body).await
}

/// Says that both are one patient.
pub(super) async fn one(sent: &Sent, answer: &Answer) -> pixm::Answer {
    answered(sent, answer, Verdict::OnePatient).await
}

/// Says that they are two, which is taken.
pub(super) async fn another(sent: &Sent, answer: &Answer) {
    let answered = answered(sent, answer, Verdict::AnotherPatient).await;
    assert_eq!(StatusCode::OK, answered.status, "{}", answered.body);
}

/// Undoes the answer to `question`, as a steward who sees the record as it is now.
pub(super) async fn undo(sent: &Sent, question: Uuid) -> pixm::Answer {
    let body = question::Undo {
        version: version(sent, question).await,
        reason: String::from("a mistake"),
    };
    let body = serde_json::to_string(&body).expect("an undo serializes");
    let uri = format!("/operator/questions/{question}/undo");
    post(sent.pix(), &uri, &body).await
}

/// The version the record of `question` has now.
async fn version(sent: &Sent, question: Uuid) -> i32 {
    let questions = questions(sent).await;
    let found = questions.iter().find(|row| row.0 == question);
    found.expect("the question").2
}

/// Mira under a number of the hospital, and a message of Ilse that waits.
pub(super) async fn asking(face: Face) -> Sent {
    let mut sent = Sent::start(face).await;
    sent.taken(MIRA.local(), &[]).await;
    sent.refused(ILSE.local()).await;
    sent
}

#[tokio::test]
async fn one_patient_is_taken_once_and_a_third_person_is_asked_about() {
    if !e2e_enabled() {
        return;
    }
    for face in FACES {
        let mut sent = asking(face).await;
        let answered = one(&sent, &asked(&sent, 1).await).await;
        assert_eq!(StatusCode::OK, answered.status, "{}", answered.body);
        sent.has(ILSE.local(), 1).await;
        sent.taken(ILSE.local(), &[]).await;
        sent.refused(ILSE.given("Oda").born("1931-05-06").local())
            .await;
        assert_eq!(2, questions(&sent).await.len(), "{face:?}");
    }
}

#[tokio::test]
async fn a_death_and_an_address_wait_with_the_correction_and_are_applied_with_it() {
    if !e2e_enabled() {
        return;
    }
    let sent = asking(Face::V2).await;
    let death = ILSE.local().born("").adt("W-1");
    let death = death.replacen("|F\rPV1", &format!("|F{}Y\rPV1", "|".repeat(22)), 1);
    sent.waits(&death).await;
    let address = MIRA.local().given("").born("").adt("W-2");
    let address = address.replacen("Zandvliet^^^^^^L", "", 1);
    let address = address.replacen("|F\rPV1", "|F|||Lindelaan 1^^Utrecht\rPV1", 1);
    sent.waits(&address).await;
    let answered = one(&sent, &asked(&sent, 3).await).await;
    assert_eq!(StatusCode::OK, answered.status, "{}", answered.body);
    let (given, dead, city): (String, bool, String) = sqlx::query_as(
        "SELECT v.demographics #>> '{name,0,given,0}',
                v.demographics ? 'deceasedBoolean' OR v.demographics ? 'deceasedDateTime',
                v.demographics #>> '{address,0,city}'
         FROM pix.source_record r JOIN pix.source_record_version v
           ON v.record_id = r.id AND v.version = r.head_version",
    )
    .fetch_one(sent.store().pool())
    .await
    .expect("the record reads");
    assert_eq!(
        ("Ilse", true, "Utrecht"),
        (given.as_str(), dead, city.as_str())
    );
}

#[tokio::test]
async fn when_one_kept_message_fails_none_is_applied_and_the_question_stays() {
    if !e2e_enabled() {
        return;
    }
    let sent = asking(Face::V2).await;
    let address = MIRA.local().given("").born("").adt("W-1");
    sent.waits(&address.replacen("|F\rPV1", "|F|||Lindelaan 1^^Utrecht\rPV1", 1))
        .await;
    sqlx::raw_sql(
        "ALTER TABLE pix.source_record_version ADD CONSTRAINT third CHECK (version < 3) NOT VALID",
    )
    .execute(sent.store().pool())
    .await
    .expect("the second of the two fails");
    let answer = asked(&sent, 2).await;
    let failed = one(&sent, &answer).await;
    assert_eq!(StatusCode::INTERNAL_SERVER_ERROR, failed.status);
    sent.has(MIRA.local(), 1).await;
    asked(&sent, 2).await;
}

#[tokio::test]
async fn one_patient_says_why_a_kept_message_is_refused_and_changes_nothing() {
    if !e2e_enabled() {
        return;
    }
    // A number that had another patient, as one of a domain that was `authoritative` before, and
    // a domain that was retired while the message waited.
    let reissued = "UPDATE pix.source_record SET reissued = true";
    let retired = "UPDATE pix.identifier_domain SET retired_at = now() WHERE kind = 'local'";
    for face in FACES {
        for (before, refusal, says) in [
            (reissued, "message-refused", "does not say which"),
            (retired, "retired", "was retired"),
        ] {
            let sent = asking(face).await;
            let answer = asked(&sent, 1).await;
            sqlx::raw_sql(before)
                .execute(sent.store().pool())
                .await
                .expect("what changed since the message came");
            let refused = one(&sent, &answer).await;
            assert_eq!(StatusCode::CONFLICT, refused.status, "{}", refused.body);
            let problem: Problem = serde_json::from_str(&refused.body).expect("a problem");
            assert_eq!(Some(refusal), problem.slug(), "{face:?}");
            let detail = problem.detail.unwrap_or_default();
            assert!(detail.contains(says) && detail.contains("nothing was changed"));
            assert!(
                !detail.contains("Ilse") && !detail.contains("H-1"),
                "{detail}"
            );
            sent.has(MIRA.local(), 1).await;
            asked(&sent, 1).await;
        }
    }
}

#[tokio::test]
async fn another_patient_is_refused_from_then_on_and_nothing_of_them_is_kept() {
    if !e2e_enabled() {
        return;
    }
    for face in FACES {
        let mut sent = asking(face).await;
        another(&sent, &asked(&sent, 1).await).await;
        sent.refused(ILSE.local()).await;
        let questions = questions(&sent).await;
        assert!(
            matches!(questions.as_slice(), [(_, state, _, None, 0)] if state == "another"),
            "{questions:?}"
        );
        sent.taken(MIRA.family("Verschuur").local(), &[]).await;
        // Undone, the next message of that person asks again.
        let undone = undo(&sent, questions[0].0).await;
        assert_eq!(StatusCode::OK, undone.status, "{}", undone.body);
        sent.refused(ILSE.local()).await;
        asked(&sent, 1).await;
    }
}

#[tokio::test]
async fn one_patient_is_undone_and_the_first_one_is_back() {
    if !e2e_enabled() {
        return;
    }
    for face in FACES {
        let mut sent = asking(face).await;
        let answer = asked(&sent, 1).await;
        let answered = one(&sent, &answer).await;
        assert_eq!(StatusCode::OK, answered.status, "{}", answered.body);
        let undone = undo(&sent, answer.question).await;
        assert_eq!(StatusCode::OK, undone.status, "{}", undone.body);
        sent.has(MIRA.local(), 1).await;
        sent.refused(ILSE.local()).await;
        sent.taken(MIRA.local(), &[]).await;
    }
}

#[tokio::test]
async fn an_answer_on_what_changed_since_is_stale() {
    if !e2e_enabled() {
        return;
    }
    for face in FACES {
        let mut sent = asking(face).await;
        let shown = asked(&sent, 1).await;
        sent.taken(MIRA.family("Verschuur").local(), &[]).await;
        assert_eq!(StatusCode::CONFLICT, one(&sent, &shown).await.status);
        let shown = asked(&sent, 1).await;
        sent.refused(ILSE.local()).await;
        assert_eq!(StatusCode::CONFLICT, one(&sent, &shown).await.status);
        sent.has(MIRA.family("Verschuur").local(), 1).await;
    }
}

#[tokio::test]
async fn a_source_that_sends_the_correction_in_two_messages_answers_the_question() {
    if !e2e_enabled() {
        return;
    }
    for face in FACES {
        let mut sent = asking(face).await;
        sent.taken(MIRA.given("Ilse").local(), &["name"]).await;
        assert!(questions(&sent).await.is_empty(), "{face:?}");
        sent.taken(MIRA.given("Ilse").born("1950-11-30").local(), &[])
            .await;
    }
}

#[tokio::test]
async fn a_nameless_child_does_not_become_an_adult() {
    if !e2e_enabled() {
        return;
    }
    for face in FACES {
        let mut sent = Sent::start(face).await;
        let child: Message = MIRA.given("Baby").born("2026-10-20").named("temp").local();
        sent.taken(child, &[]).await;
        sent.refused(ILSE.local()).await;
        asked(&sent, 1).await;
    }
}

#[tokio::test]
async fn what_waits_and_who_was_held_before_are_opened_by_the_new_key() {
    if !e2e_enabled() {
        return;
    }
    let mut sent = asking(Face::V2).await;
    let first = asked(&sent, 1).await;
    let answered = one(&sent, &first).await;
    assert_eq!(StatusCode::OK, answered.status, "{}", answered.body);
    let oda = ILSE.given("Oda").born("1931-05-06").local();
    sent.refused(oda).await;
    let url = sent.pix().postgres().url();
    let url = url.replacen(
        "pix_super:pix_super@",
        &format!("{APP_ROLE}:{APP_ROLE}@"),
        1,
    );
    let new = Store::connect(&settings(&url, &fresh_key(), true)).await;
    let new = new.expect("the store connects");
    reseal::run(&new, sent.store().sealer(), 3)
        .await
        .expect("resealed");
    // The router of the harness has the old key, so these two answers go past the route.
    let feeder = Feeder::new(new, &sent.pix().matching);
    let undo = answer::Undo {
        question: first.question,
        version: version(&sent, first.question).await,
        reason: String::from("a mistake"),
    };
    let undone = answer::undo(&feeder, &undo, &steward()).await;
    let (transaction, _) = undone.expect("undone");
    transaction.commit().await.expect("the undo is committed");
    sent.has(MIRA.local(), 1).await;
    let questions = questions(&sent).await;
    let [_, (question, _, version, Some(message), 1)] = questions.as_slice() else {
        panic!("the second question: {questions:?}");
    };
    let second = Answer {
        question: *question,
        version: *version,
        message: *message,
        ..first
    };
    let answered = answer::one(&feeder, &second, &steward()).await;
    let (transaction, _) = answered.expect("the message opens");
    transaction.commit().await.expect("the answer is committed");
    sent.has(oda, 1).await;
}

#[tokio::test]
async fn one_message_sent_twice_at_once_is_one_question_and_waits_once() {
    if !e2e_enabled() {
        return;
    }
    let mut sent = Sent::start(Face::V2).await;
    sent.taken(MIRA.local(), &[]).await;
    let (one, two) = (ILSE.local().adt("W-1"), ILSE.local().adt("W-2"));
    tokio::join!(sent.waits(&one), sent.waits(&two));
    asked(&sent, 1).await;
}

#[tokio::test]
async fn a_removed_number_sent_again_for_another_person_has_another_pseudonym() {
    if !e2e_enabled() {
        return;
    }
    let harness = started().await;
    let fed = |family, given, born| patient(HOSPITAL_DOMAIN, "H-1", family, given, born);
    let mira = fed("Zandvliet", "Mira", "1950-01-02");
    let ilse = fed("Verschuur", "Ilse", "1950-11-30");
    let answer = harness.feed(HOSPITAL_DOMAIN, "H-1", &mira).await;
    assert!(answer.status.is_success(), "{}", answer.body);
    let first = pseudonyms(&ask(&harness, EHR, "H-1", &[NAMESPACE]).await);
    let answer = harness.feed(HOSPITAL_DOMAIN, "H-1", &ilse).await;
    assert_eq!(422, answer.status.as_u16(), "{}", answer.body);
    assert_eq!(
        first,
        pseudonyms(&ask(&harness, EHR, "H-1", &[NAMESPACE]).await),
        "a message that waits changes nothing"
    );
    let uri = format!("/fhir/Patient?{}", condition(HOSPITAL_DOMAIN, "H-1"));
    let source = harness.source();
    let removed = harness
        .send(Method::DELETE, &uri, Some(&source), &[], None)
        .await;
    assert!(removed.status.is_success(), "{}", removed.body);
    let left: i64 = sqlx::query_scalar("SELECT count(*) FROM pix.holder_question")
        .fetch_one(harness.store.pool())
        .await
        .expect("the questions count");
    assert_eq!(0, left, "the question ends with the number");
    let answer = harness.feed(HOSPITAL_DOMAIN, "H-1", &ilse).await;
    assert!(answer.status.is_success(), "{}", answer.body);
    let second = pseudonyms(&ask(&harness, EHR, "H-1", &[NAMESPACE]).await);
    assert_eq!((1, 1), (first.len(), second.len()));
    assert_ne!(first, second, "one pseudonym for each person");
}

/// Holds that each second message is taken over the first, and that a steward is asked nothing.
pub(super) async fn nothing_asked(day: &[(&str, Message, Message)]) {
    for face in FACES {
        for (what, before, after) in day.iter().copied() {
            let mut sent = Sent::start(face).await;
            sent.taken(before, &[]).await;
            let told = sent.send(after).await;
            assert!(told.is_some(), "{what}, {face:?}");
            sent.has(after, 1).await;
            assert!(questions(&sent).await.is_empty(), "{what}, {face:?}");
        }
    }
}

#[tokio::test]
async fn an_ordinary_day_asks_a_steward_nothing() {
    if !e2e_enabled() {
        return;
    }
    let mira = MIRA.local();
    let day = [
        ("a marriage", mira, mira.family("Verschuur")),
        ("a mistyped digit", mira, mira.born("1950-01-03")),
        ("a mistyped year", mira, mira.born("1960-01-02")),
    ];
    nothing_asked(&day).await;
}

#[tokio::test]
async fn a_name_put_right_or_given_later_asks_a_steward_nothing() {
    if !e2e_enabled() {
        return;
    }
    let mira = MIRA.local();
    let newborn = mira.given("Baby girl").born("2026-10-20").named("temp");
    let noor = newborn.given("Noor").named("official");
    let day = [
        ("a name spelled right", mira, mira.given("Myra")),
        ("a newborn named", newborn, noor),
        ("the same again", mira, mira),
    ];
    nothing_asked(&day).await;
}

#[tokio::test]
async fn an_unknown_patient_with_an_exact_date_or_another_sex_is_asked_about() {
    if !e2e_enabled() {
        return;
    }
    let unknown = MIRA.given("Unknown").named("temp").local();
    for held in [
        unknown.born("1960-03-04"),
        unknown.born("1960-01-01").sex("male"),
    ] {
        for face in FACES {
            let mut sent = Sent::start(face).await;
            sent.taken(held, &[]).await;
            sent.refused(ILSE.local()).await;
            asked(&sent, 1).await;
        }
    }
}

#[tokio::test]
async fn a_death_is_told_with_its_day_also_when_a_later_message_denies_it() {
    if !e2e_enabled() {
        return;
    }
    let sent = asking(Face::V2).await;
    let read = async || {
        let uri = format!("/operator/questions/{}", questions(&sent).await[0].0);
        let question: question::Question = document(&get(sent.pix(), &uri).await, "the question");
        let kinds: Vec<Vec<Kind>> = question.messages.into_iter().map(|one| one.kinds).collect();
        (question.death.map(|death| death.date), kinds)
    };
    assert_eq!((None, vec![vec![Kind::Correction]]), read().await);
    // PID-29 and PID-30 behind the sex of PID-8.
    let ended = |control: &str, died: &str| {
        let message = ILSE.local().born("").adt(control);
        message.replacen("|F\rPV1", &format!("|F{}{died}\rPV1", "|".repeat(21)), 1)
    };
    sent.waits(&ended("W-1", "|Y")).await;
    let both = vec![Kind::Death, Kind::Correction];
    let kinds = vec![vec![Kind::Correction], both];
    assert_eq!((Some(None), kinds.clone()), read().await);
    sent.waits(&ended("W-2", "20261220")).await;
    assert_eq!(Some(Some("2026-12-20".to_owned())), read().await.0);
    sent.waits(&ended("W-3", "|N")).await;
    let (death, kinds) = read().await;
    let day = Some(Some("2026-12-20".to_owned()));
    let denied = vec![Kind::Lives, Kind::Correction];
    assert_eq!((day, Some(&denied)), (death, kinds.last()));
}
