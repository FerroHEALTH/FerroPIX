// SPDX-FileCopyrightText: Cadasto B.V.
// SPDX-License-Identifier: BUSL-1.1

//! A data steward is asked whose a number is that had another holder before or was removed once,
//! when a message fits the patient who has it and does not say that it is theirs (#1515), over
//! ITI-104 and ITI-8, behind `FERROPIX_E2E`. No specification governs this: our own design. Every
//! name, date and number is synthetic.

use ferropix_testkit::containers::e2e_enabled;
use http::StatusCode;
use uuid::Uuid;

use ferropix_operator_api::question::Questions;
use ferropix_server::feed::waiting::answer::Answer;

use super::fed_message::{AHEAD, FACES, Face, ILSE, MIRA, Message, Sent};
use super::hl7v2::bsn_cx;
use super::operator::{document, get};
use super::waiting_person::{another, one, questions, undo};

/// The first day of the number, and a period of it that is over.
pub(super) const SINCE: (&str, &str) = ("2021-01-01", "");
pub(super) const OVER: (&str, &str) = ("2010-01-01", "2020-01-31");

/// Mira without a full birth date, and without a given name.
pub(super) const LITTLE: [Message; 2] = [MIRA.born("1950"), MIRA.given("")];

/// A child born lately who has no name yet.
pub(super) const CHILD: Message = MIRA.given("").born("2026-12-20");

/// The code of a message that waits for a data steward.
pub(super) const KEPT: &str = "kept-for-data-steward";

/// Sends `message`, which is applied.
pub(super) async fn applied(sent: &mut Sent, message: Message) {
    assert!(sent.send(message).await.is_some(), "{message:?}");
}

/// The open questions, each with the answer of a steward who was shown it.
pub(super) async fn open(sent: &Sent) -> Vec<Answer> {
    let all = questions(sent).await.into_iter();
    all.filter(|(_, state, ..)| state == "open")
        .map(|(question, _, version, message, _)| Answer {
            question,
            version,
            message: message.expect("a message waits"),
            reason: String::from("looked at the papers"),
        })
        .collect()
}

/// The one open question.
pub(super) async fn the_one(sent: &Sent) -> Answer {
    let mut all = open(sent).await;
    assert_eq!(1, all.len(), "one question: {all:?}");
    all.remove(0)
}

/// Says of the one open question that both are one patient.
pub(super) async fn said_one(sent: &Sent) -> Uuid {
    let asked = the_one(sent).await;
    let answer = one(sent, &asked).await;
    assert_eq!(StatusCode::OK, answer.status, "{}", answer.body);
    asked.question
}

/// Says of the one open question that they are two patients.
pub(super) async fn said_another(sent: &Sent) -> Uuid {
    let asked = the_one(sent).await;
    another(sent, &asked).await;
    asked.question
}

/// How many records there are, and how many pairs wait.
pub(super) async fn counted(sent: &Sent) -> (i64, i64) {
    sqlx::query_as(
        "SELECT (SELECT count(*) FROM pix.source_record), (SELECT count(*) FROM pix.candidate)",
    )
    .fetch_one(sent.store().pool())
    .await
    .expect("the store reads")
}

/// The period and the death held of the patient who has the number.
pub(super) async fn held_now(sent: &Sent) -> (Option<String>, bool) {
    sqlx::query_as(
        "SELECT r.own_period, coalesce(v.demographics ->> 'deceasedBoolean' = 'true', false)
                OR v.demographics ? 'deceasedDateTime'
         FROM pix.source_record r
         JOIN pix.source_record_version v ON v.record_id = r.id AND v.version = r.head_version
         WHERE r.former = 0",
    )
    .fetch_one(sent.store().pool())
    .await
    .expect("the store reads")
}

/// A server whose number a nameless child has, after a former twin or after a removal.
pub(super) async fn nameless(sent: &mut Sent, removed: bool) {
    if removed {
        applied(sent, CHILD).await;
        sent.remove(CHILD).await;
    } else {
        applied(sent, CHILD.on(OVER)).await;
    }
    applied(sent, CHILD).await;
    assert_eq!(2, counted(sent).await.0, "the child has a record");
    for _ in 0..2 {
        sent.refused_for(CHILD, KEPT).await;
    }
}

#[tokio::test]
async fn a_nameless_child_after_a_twin_or_a_removal_is_asked_about_once() {
    if !e2e_enabled() {
        return;
    }
    for face in FACES {
        for removed in [false, true] {
            let mut sent = Sent::start(face).await;
            nameless(&mut sent, removed).await;
            said_one(&sent).await;
            sent.taken(CHILD, &[]).await;
            assert!(open(&sent).await.is_empty(), "the child again asks nothing");
            // The first day is new, and with it the child can be named.
            sent.refused_for(CHILD.on(SINCE), KEPT).await;
            said_one(&sent).await;
            applied(&mut sent, CHILD.given("Nora").on(SINCE)).await;
            sent.has(CHILD.given("Nora"), 2).await;
            assert!(open(&sent).await.is_empty(), "{face:?}");
        }
    }
}

#[tokio::test]
async fn another_nameless_child_gets_the_number_and_a_record() {
    if !e2e_enabled() {
        return;
    }
    for face in FACES {
        for removed in [false, true] {
            let mut sent = Sent::start(face).await;
            nameless(&mut sent, removed).await;
            let pairs = counted(&sent).await.1;
            said_another(&sent).await;
            let (records, now) = counted(&sent).await;
            assert_eq!(3, records, "{face:?}: a record of their own");
            assert!(now > pairs, "{face:?}: the two wait as a pair");
            sent.taken(CHILD, &[]).await;
            assert!(open(&sent).await.is_empty(), "the child again asks nothing");
        }
    }
}

#[tokio::test]
async fn a_first_day_sent_later_is_held_when_a_steward_says_that_it_is_theirs() {
    if !e2e_enabled() {
        return;
    }
    for face in FACES {
        for who in LITTLE {
            let mut sent = Sent::start(face).await;
            applied(&mut sent, ILSE.on(OVER)).await;
            applied(&mut sent, who).await;
            sent.taken(who, &[]).await;
            sent.refused_for(who.on(SINCE), KEPT).await;
            assert_eq!((None, false), held_now(&sent).await, "{face:?}");
            said_one(&sent).await;
            let (period, _) = held_now(&sent).await;
            assert_eq!(Some("2021-01-01/"), period.as_deref(), "{face:?}");
            applied(&mut sent, who.family("Proefsma").on(SINCE)).await;
            sent.has(who.family("Proefsma"), 2).await;
        }
    }
}

#[tokio::test]
async fn a_death_waits_with_the_question_and_is_named_in_it() {
    if !e2e_enabled() {
        return;
    }
    for face in FACES {
        for who in LITTLE {
            for theirs in [true, false] {
                let mut sent = Sent::start(face).await;
                applied(&mut sent, ILSE.on(OVER)).await;
                applied(&mut sent, who).await;
                sent.refused_for(who.died(), KEPT).await;
                let death: bool = sqlx::query_scalar("SELECT death FROM pix.holder_question")
                    .fetch_one(sent.store().pool())
                    .await
                    .expect("the question reads");
                assert!(death, "{face:?}: a steward reads it first");
                assert!(!held_now(&sent).await.1, "{face:?}: nobody died yet");
                if theirs {
                    said_one(&sent).await;
                } else {
                    said_another(&sent).await;
                }
                assert!(held_now(&sent).await.1, "{face:?}: the one meant died");
                let records = if theirs { 2 } else { 3 };
                assert_eq!(records, counted(&sent).await.0, "{face:?}");
            }
        }
    }
}

#[tokio::test]
async fn what_waits_goes_to_the_next_patient_in_its_order() {
    if !e2e_enabled() {
        return;
    }
    for face in FACES {
        let mut sent = Sent::start(face).await;
        applied(&mut sent, ILSE.on(OVER)).await;
        applied(&mut sent, MIRA.given("")).await;
        sent.refused_for(MIRA, KEPT).await;
        // Without a name it fits either of the two, so it waits too.
        sent.refused_for(MIRA.given(""), KEPT).await;
        sent.refused_for(MIRA.on(SINCE), KEPT).await;
        sent.has(MIRA.given(""), 2).await;
        let question = said_another(&sent).await;
        sent.has(MIRA, 3).await;
        assert_eq!(Some("2021-01-01/"), held_now(&sent).await.0.as_deref());
        applied(&mut sent, MIRA.family("Proefsma").on(SINCE)).await;
        sent.has(MIRA.family("Proefsma"), 3).await;
        // The number is not taken from them by an undo.
        let refused = undo(&sent, question).await;
        assert_eq!(StatusCode::CONFLICT, refused.status, "{}", refused.body);
        sent.has(MIRA.family("Proefsma"), 3).await;
    }
}

#[tokio::test]
async fn two_who_wait_are_asked_about_one_after_the_other() {
    if !e2e_enabled() {
        return;
    }
    for face in FACES {
        let mut sent = Sent::start(face).await;
        applied(&mut sent, ILSE.on(OVER)).await;
        applied(&mut sent, CHILD).await;
        sent.refused_for(CHILD.given("Mira"), KEPT).await;
        sent.refused_for(CHILD.given("Nora"), KEPT).await;
        let all = open(&sent).await;
        assert_eq!(2, all.len(), "{face:?}: {all:?}");
        another(&sent, all.first().expect("Mira's")).await;
        sent.has(CHILD.given("Mira"), 3).await;
        // Nora is asked about beside the one who has the number now.
        said_another(&sent).await;
        sent.has(CHILD.given("Nora"), 4).await;
        assert!(open(&sent).await.is_empty(), "{face:?}");
    }
}

#[tokio::test]
async fn one_patient_is_undone_and_can_be_asked_about_again() {
    if !e2e_enabled() {
        return;
    }
    for face in FACES {
        let mut sent = Sent::start(face).await;
        applied(&mut sent, ILSE.on(OVER)).await;
        applied(&mut sent, MIRA.given("")).await;
        sent.refused_for(MIRA, KEPT).await;
        let question = said_one(&sent).await;
        sent.has(MIRA, 2).await;
        let undone = undo(&sent, question).await;
        assert_eq!(StatusCode::OK, undone.status, "{}", undone.body);
        sent.has(MIRA.given(""), 2).await;
        sent.refused_for(MIRA, KEPT).await;
        said_another(&sent).await;
        sent.has(MIRA, 3).await;
    }
}

#[tokio::test]
async fn a_message_of_neither_patient_is_refused_and_asks_nobody() {
    if !e2e_enabled() {
        return;
    }
    for face in FACES {
        for who in LITTLE {
            let mut sent = Sent::start(face).await;
            applied(&mut sent, ILSE.on(OVER)).await;
            applied(&mut sent, who).await;
            sent.refused_for(who.sex("male"), "holder-unclear").await;
            sent.refused_for(who.born("1949-05-06"), "holder-unclear")
                .await;
            assert!(questions(&sent).await.is_empty(), "{face:?}");
            sent.has(who, 2).await;
        }
    }
}

/// The questions as the page lists them that are open.
pub(super) async fn page(sent: &Sent) -> Questions {
    document(
        &get(sent.pix(), "/operator/questions").await,
        "the questions",
    )
}

/// Answers the one open question on a record that lost its number since: "one patient" is refused,
/// and "another patient" makes no record.
pub(super) async fn only_another(sent: &Sent) {
    let asked = the_one(sent).await;
    let refused = one(sent, &asked).await;
    assert_eq!(StatusCode::CONFLICT, refused.status, "{}", refused.body);
    let before = counted(sent).await;
    another(sent, &asked).await;
    assert_eq!(before, counted(sent).await, "no record is made");
    assert!(open(sent).await.is_empty(), "the question is answered");
}

#[tokio::test]
async fn a_removal_takes_away_no_message_that_waits() {
    if !e2e_enabled() {
        return;
    }
    for face in FACES {
        for theirs in [true, false] {
            let who = MIRA.given("");
            let mut sent = Sent::start(face).await;
            applied(&mut sent, who).await;
            sent.remove(who).await;
            applied(&mut sent, who).await;
            sent.refused_for(who.on(SINCE), KEPT).await;
            let refused = sent.removal(who).await;
            assert_eq!(422, refused.status.as_u16(), "{}", refused.body);
            assert!(refused.body.contains("waits for a data steward"));
            if theirs {
                said_one(&sent).await;
                sent.remove(who).await;
            } else {
                said_another(&sent).await;
                assert_eq!(2, counted(&sent).await.0, "{face:?}");
                let (period, _) = held_now(&sent).await;
                assert_eq!(Some("2021-01-01/"), period.as_deref(), "{face:?}");
            }
        }
    }
}

/// A server where the number of Mira, which was removed once, was merged into another one while
/// `waits` waited.
pub(super) async fn merged(waits: Message) -> Sent {
    let mut sent = Sent::start(Face::V2).await;
    applied(&mut sent, MIRA).await;
    sent.remove(MIRA).await;
    applied(&mut sent, MIRA).await;
    sent.refused_for(waits, KEPT).await;
    let second = |text: String| text.replacen(&bsn_cx(0), &bsn_cx(1), 1);
    sent.takes(&second(MIRA.adt("S-1"))).await;
    let merge = second(MIRA.adt("S-2"))
        .replacen("ADT^A08^ADT_A01", "ADT^A40^ADT_A39", 1)
        .replacen("PV1|1|O\r", &format!("MRG|{}\rPV1|1|O\r", bsn_cx(0)), 1);
    sent.takes(&merge).await;
    sent
}

#[tokio::test]
async fn a_message_that_waits_is_shown_after_a_merge_of_the_number() {
    if !e2e_enabled() {
        return;
    }
    // The father who bears the name can have the number now.
    let sent = merged(MIRA.born("").on(SINCE)).await;
    let page = page(&sent).await;
    let joined: Vec<bool> = page.rows.iter().map(|row| row.joined).collect();
    assert_eq!(vec![true], joined, "the page says that the number merged");
    only_another(&sent).await;
}

#[tokio::test]
async fn a_message_that_waits_is_shown_after_the_number_went_to_a_third_patient() {
    if !e2e_enabled() {
        return;
    }
    let third = ILSE.given("Oda").born("1931-05-06");
    for face in FACES {
        let mut sent = Sent::start(face).await;
        applied(&mut sent, ILSE.on(OVER)).await;
        applied(&mut sent, MIRA.given("").on(AHEAD)).await;
        sent.refused_for(MIRA, KEPT).await;
        sent.new_year().await;
        applied(&mut sent, third).await;
        sent.has(third, 3).await;
        let page = page(&sent).await;
        let passed: Vec<bool> = page.rows.iter().map(|row| row.passed).collect();
        assert_eq!(vec![true], passed, "{face:?}: the page says it passed on");
        only_another(&sent).await;
        sent.has(third, 3).await;
    }
}
