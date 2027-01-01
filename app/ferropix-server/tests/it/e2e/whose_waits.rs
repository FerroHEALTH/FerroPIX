// SPDX-FileCopyrightText: Cadasto B.V.
// SPDX-License-Identifier: BUSL-1.1

//! What waits while a data steward is asked whose a number is (#1515), over ITI-104 and ITI-8,
//! behind `FERROPIX_E2E`: a death stays until somebody says that the patient lives or a steward
//! answers, a steward can say that it is of neither patient, and nothing goes without a word when
//! the number passes on. No specification governs this: our own design. Every name, date and
//! number is synthetic.

use std::collections::BTreeSet;

use ferropix_testkit::containers::e2e_enabled;
use http::StatusCode;

use ferropix_operator_api::question::{Kind, Question, Verdict};
use ferropix_server::feed::waiting::answer::Answer;

use super::fed_message::{AHEAD, FACES, Face, ILSE, MIRA, Message, Sent};
use super::operator::{document, get};
use super::waiting_person::{another, answered, one, questions, undo};
use super::whose_asked::{
    CHILD, KEPT, OVER, SINCE, applied, counted, held_now, merged, nameless, only_another, open,
    page, said_another, said_one, the_one,
};

/// The answers that store what waits.
const STORED: [bool; 2] = [true, false];

/// A moment before that of [`MIRA`], one after it, and one after both.
const BEFORE: &str = "20261024100000";
const AFTER: &str = "20261026100000";
const LAST: &str = "20261027100000";

/// Whether a question that is open stands on the list of the deaths.
async fn death_waits(sent: &Sent) -> bool {
    sqlx::query_scalar(
        "SELECT coalesce(bool_or(death), false) FROM pix.holder_question WHERE state = 'open'",
    )
    .fetch_one(sent.store().pool())
    .await
    .expect("the questions read")
}

/// The one open question as its page shows it.
async fn shown(sent: &Sent) -> Question {
    let uri = format!("/operator/questions/{}", the_one(sent).await.question);
    document(&get(sent.pix(), &uri).await, "the question")
}

/// Asserts that the one open question reports a death, in the list and on its page, and that what
/// waits says `words` of it, in this order.
async fn words_wait(sent: &Sent, words: &[Kind]) {
    assert!(death_waits(sent).await, "the death is on the list");
    let question = shown(sent).await;
    assert!(question.death.is_some(), "the page names the death");
    let said = question.messages.iter().flat_map(|one| &one.kinds);
    let said: Vec<Kind> = said
        .filter(|kind| matches!(kind, Kind::Death | Kind::Lives))
        .copied()
        .collect();
    assert_eq!(words, said, "each word waits");
}

/// Asserts whether the page of the one open question says that a death is stored with "one
/// patient" and with "another patient".
async fn stores(sent: &Sent, dies: (bool, bool)) {
    let said = shown(sent).await.stores.expect("a death waits");
    assert_eq!(
        dies,
        (said.one.is_some(), said.another.is_some()),
        "{said:?}"
    );
}

/// Says of the one open question that it is of neither patient, which changes no record.
async fn said_neither(sent: &Sent) -> Answer {
    let asked = the_one(sent).await;
    let before = (sent.held().await, held_now(sent).await, counted(sent).await);
    let done = answered(sent, &asked, Verdict::Neither).await;
    assert_eq!(StatusCode::OK, done.status, "{}", done.body);
    let after = (sent.held().await, held_now(sent).await, counted(sent).await);
    assert_eq!(before, after, "no record changed");
    assert!(open(sent).await.is_empty(), "the question is answered");
    let waiting: i64 = sqlx::query_scalar("SELECT count(*) FROM pix.waiting_message")
        .fetch_one(sent.store().pool())
        .await
        .expect("the store reads");
    assert_eq!(0, waiting, "nothing waits any more");
    asked
}

/// The persons a query by the number answers.
async fn asked_by_number(sent: &Sent) -> Vec<String> {
    let (system, value) = MIRA.number();
    let answer = sent.pix().pix_get(system, &value, &[]).await;
    assert_eq!(StatusCode::OK, answer.status, "{}", answer.body);
    answer.target_ids()
}

/// A server where `who` has the number that Ilse had before.
async fn after_ilse(face: Face, who: Message) -> Sent {
    let mut sent = Sent::start(face).await;
    applied(&mut sent, ILSE.on(OVER)).await;
    applied(&mut sent, who).await;
    sent
}

/// An unchanged message over `face` leaves each message that waits.
async fn unchanged(face: Face) {
    if !e2e_enabled() {
        return;
    }
    let who = MIRA.given("");
    for waits in [who.died(), MIRA, who.on(SINCE)] {
        for theirs in STORED {
            let mut sent = after_ilse(face, who).await;
            sent.refused_for(waits, KEPT).await;
            // It can be of either patient, so it waits too and takes nothing away.
            for _ in 0..3 {
                sent.refused_for(who, KEPT).await;
            }
            assert_eq!(2, shown(&sent).await.messages.len(), "{waits:?}");
            assert_eq!(waits.says_died(), death_waits(&sent).await, "{waits:?}");
            if theirs {
                said_one(&sent).await;
            } else {
                said_another(&sent).await;
            }
            let (period, died) = held_now(&sent).await;
            assert_eq!(waits.says_died(), died, "{face:?}: {waits:?}");
            let first = period.is_some_and(|period| period.starts_with(SINCE.0));
            assert_eq!(waits.says_since(), first, "{face:?}: {waits:?}");
            sent.has(waits, if theirs { 2 } else { 3 }).await;
        }
    }
}

#[tokio::test]
async fn an_unchanged_message_leaves_what_waits_over_iti_104() {
    unchanged(Face::Fhir).await;
}

#[tokio::test]
async fn an_unchanged_message_leaves_what_waits_over_iti_8() {
    unchanged(Face::V2).await;
}

#[tokio::test]
async fn a_later_message_without_a_word_on_it_leaves_the_death_that_waits() {
    if !e2e_enabled() {
        return;
    }
    for face in FACES {
        for theirs in STORED {
            let mut sent = after_ilse(face, MIRA.given("")).await;
            sent.refused_for(MIRA.given("").died(), KEPT).await;
            sent.refused_for(MIRA, KEPT).await;
            sent.refused_for(MIRA.given(""), KEPT).await;
            sent.refused_for(MIRA, KEPT).await;
            assert!(death_waits(&sent).await, "{face:?}: the death is shown");
            let question = shown(&sent).await;
            assert!(question.death.is_some(), "{face:?}: the page names it");
            let names = question.said.expect("a person waits").names;
            let given = names.first().map(|name| name.given.clone());
            assert_eq!(Some(vec![String::from("Mira")]), given, "{face:?}");
            assert_eq!(2, question.messages.len(), "{face:?}: both are shown");
            if theirs {
                said_one(&sent).await;
            } else {
                said_another(&sent).await;
            }
            sent.has(MIRA, if theirs { 2 } else { 3 }).await;
            assert!(held_now(&sent).await.1, "{face:?}: the one meant died");
        }
        // A twin has the number, whose every message can be of either.
        let mut sent = Sent::start(face).await;
        nameless(&mut sent, false).await;
        sent.refused_for(CHILD.died(), KEPT).await;
        sent.refused_for(CHILD, KEPT).await;
        assert!(death_waits(&sent).await, "{face:?}: the death is shown");
        said_another(&sent).await;
        assert!(held_now(&sent).await.1, "{face:?}: the one meant died");
    }
}

#[tokio::test]
async fn under_a_hospital_number_a_later_message_leaves_the_death_that_waits() {
    if !e2e_enabled() {
        return;
    }
    for face in FACES {
        let mut sent = Sent::start(face).await;
        applied(&mut sent, MIRA.local()).await;
        sent.refused_for(ILSE.local().died(), KEPT).await;
        sent.refused_for(ILSE.local(), KEPT).await;
        assert!(death_waits(&sent).await, "{face:?}: the death is shown");
        said_one(&sent).await;
        sent.has(ILSE.local(), 1).await;
        assert!(held_now(&sent).await.1, "{face:?}: the one meant died");
    }
}

/// A death and a word that the patient lives both wait over `face`, until a steward answers.
async fn both_words(face: Face) {
    if !e2e_enabled() {
        return;
    }
    let who = MIRA.given("");
    for lives in [who.lives(), MIRA.lives()] {
        for theirs in STORED {
            let mut sent = after_ilse(face, who).await;
            sent.refused_for(who.died(), KEPT).await;
            // The two can be about two children, so each word stays, whatever is sent after it.
            for message in [lives, MIRA, lives] {
                sent.refused_for(message, KEPT).await;
                words_wait(&sent, &[Kind::Death, Kind::Lives]).await;
            }
            stores(&sent, (false, false)).await;
            if theirs {
                said_one(&sent).await;
            } else {
                said_another(&sent).await;
            }
            assert!(
                !held_now(&sent).await.1,
                "{face:?}: the last word is stored"
            );
        }
    }
    let mut sent = after_ilse(face, who).await;
    sent.refused_for(MIRA.lives(), KEPT).await;
    sent.refused_for(MIRA.died(), KEPT).await;
    words_wait(&sent, &[Kind::Lives, Kind::Death]).await;
    said_neither(&sent).await;
}

#[tokio::test]
async fn a_death_that_waits_stays_beside_a_word_that_the_patient_lives_over_iti_104() {
    both_words(Face::Fhir).await;
}

#[tokio::test]
async fn a_death_that_waits_stays_beside_a_word_that_the_patient_lives_over_iti_8() {
    both_words(Face::V2).await;
}

/// The word recorded last is stored, whichever arrived last, and the page says which one it is: the
/// death at `EVENT` beside a word that the patient lives, recorded at `lives`, that arrives after it.
async fn newest_word(lives: &'static str, dies: bool) {
    if !e2e_enabled() {
        return;
    }
    let who = MIRA.given("");
    for theirs in STORED {
        let mut sent = after_ilse(Face::V2, who).await;
        sent.refused_for(who.died(), KEPT).await;
        sent.refused_for(who.lives().recorded(lives), KEPT).await;
        words_wait(&sent, &[Kind::Death, Kind::Lives]).await;
        stores(&sent, (dies, dies)).await;
        if theirs {
            said_one(&sent).await;
        } else {
            said_another(&sent).await;
        }
        assert_eq!(dies, held_now(&sent).await.1, "one patient: {theirs}");
    }
}

#[tokio::test]
async fn a_word_of_life_older_than_the_death_it_arrives_after_is_not_stored() {
    newest_word(BEFORE, true).await;
}

#[tokio::test]
async fn a_word_of_life_newer_than_the_death_it_arrives_after_is_stored() {
    newest_word(AFTER, false).await;
}

#[tokio::test]
async fn a_death_older_than_a_word_of_life_the_record_has_is_stored_for_another_patient_alone() {
    if !e2e_enabled() {
        return;
    }
    let who = MIRA.given("");
    for theirs in STORED {
        let mut sent = after_ilse(Face::V2, who.lives()).await;
        sent.refused_for(who.died().recorded(BEFORE), KEPT).await;
        stores(&sent, (false, true)).await;
        if theirs {
            said_one(&sent).await;
        } else {
            said_another(&sent).await;
        }
        assert_eq!(!theirs, held_now(&sent).await.1, "one patient: {theirs}");
    }
}

#[tokio::test]
async fn a_death_that_was_not_stored_is_stored_once_it_is_sent_again_after_the_answer() {
    if !e2e_enabled() {
        return;
    }
    let who = MIRA.given("");
    let mut sent = after_ilse(Face::V2, who).await;
    sent.refused_for(who.died(), KEPT).await;
    sent.refused_for(who.lives().recorded(AFTER), KEPT).await;
    said_one(&sent).await;
    assert!(!held_now(&sent).await.1, "the patient is stored as living");
    sent.refused_for(who.died().recorded(LAST), KEPT).await;
    stores(&sent, (true, true)).await;
    said_one(&sent).await;
    assert!(held_now(&sent).await.1, "the death is stored");
}

#[tokio::test]
async fn under_a_hospital_number_both_words_wait_until_a_steward_answers() {
    if !e2e_enabled() {
        return;
    }
    for face in FACES {
        let mut sent = Sent::start(face).await;
        applied(&mut sent, MIRA.local()).await;
        sent.refused_for(ILSE.local().died(), KEPT).await;
        sent.refused_for(ILSE.local().lives(), KEPT).await;
        words_wait(&sent, &[Kind::Death, Kind::Lives]).await;
        said_one(&sent).await;
        assert!(
            !held_now(&sent).await.1,
            "{face:?}: the last word is stored"
        );
    }
}

/// "Neither" over `face` stores nothing and frees the number.
async fn neither(face: Face) {
    if !e2e_enabled() {
        return;
    }
    let (named, dies) = (CHILD.given("Mira"), CHILD.died());
    // A nameless child has the number, one twin is named, and one of the two dies.
    for order in [[named, dies], [dies, named]] {
        let mut sent = after_ilse(face, CHILD).await;
        for message in order {
            sent.refused_for(message, KEPT).await;
        }
        assert!(death_waits(&sent).await, "{face:?}: {order:?}");
        let asked = said_neither(&sent).await;
        sent.has(CHILD, 2).await;
        let (kind, actor, reason): (String, String, String) = sqlx::query_as(
            "SELECT kind, actor, reason FROM pix.steward_action ORDER BY at DESC LIMIT 1",
        )
        .fetch_one(sent.store().pool())
        .await
        .expect("the answer is recorded");
        assert_eq!("neither-patient", kind, "{face:?}");
        assert!(!actor.is_empty(), "{face:?}: who said so");
        assert_eq!(asked.reason, reason, "{face:?}: and why");
        let refused = undo(&sent, asked.question).await;
        assert_eq!(StatusCode::CONFLICT, refused.status, "{}", refused.body);
        // The Source sends it right, and it is asked about anew.
        sent.refused_for(named, KEPT).await;
        said_another(&sent).await;
        sent.has(named, 3).await;
        assert!(!held_now(&sent).await.1, "{face:?}: nobody died");
    }
    // A number that was mistyped is free again: its patient keeps it or is removed.
    let mut sent = after_ilse(face, MIRA.given("")).await;
    sent.refused_for(MIRA.died(), KEPT).await;
    said_neither(&sent).await;
    sent.taken(MIRA.given(""), &[]).await;
    let mut sent = Sent::start(face).await;
    applied(&mut sent, MIRA.given("")).await;
    sent.remove(MIRA).await;
    applied(&mut sent, MIRA.given("")).await;
    sent.refused_for(MIRA.given("").on(SINCE), KEPT).await;
    let refused = sent.removal(MIRA).await;
    assert_eq!(422, refused.status.as_u16(), "{}", refused.body);
    said_neither(&sent).await;
    sent.remove(MIRA).await;
}

#[tokio::test]
async fn neither_patient_stores_nothing_and_frees_the_number_over_iti_104() {
    neither(Face::Fhir).await;
}

#[tokio::test]
async fn neither_patient_stores_nothing_and_frees_the_number_over_iti_8() {
    neither(Face::V2).await;
}

#[tokio::test]
async fn neither_patient_is_no_answer_where_another_patient_stores_nothing() {
    if !e2e_enabled() {
        return;
    }
    for face in FACES {
        let mut sent = Sent::start(face).await;
        applied(&mut sent, MIRA.local()).await;
        sent.refused_for(ILSE.local(), KEPT).await;
        let asked = the_one(&sent).await;
        let refused = answered(&sent, &asked, Verdict::Neither).await;
        assert_eq!(StatusCode::CONFLICT, refused.status, "{}", refused.body);
        assert_eq!(asked.message, the_one(&sent).await.message, "{face:?}");
    }
}

#[tokio::test]
async fn an_answer_is_refused_when_a_message_came_since_it_was_shown() {
    if !e2e_enabled() {
        return;
    }
    let who = MIRA.given("");
    for face in FACES {
        let mut sent = after_ilse(face, who).await;
        sent.refused_for(MIRA, KEPT).await;
        let shown = the_one(&sent).await;
        sent.refused_for(who.died(), KEPT).await;
        let before = (sent.held().await, counted(&sent).await);
        for verdict in [
            Verdict::OnePatient,
            Verdict::AnotherPatient,
            Verdict::Neither,
        ] {
            let refused = answered(&sent, &shown, verdict).await;
            assert_eq!(StatusCode::CONFLICT, refused.status, "{verdict:?}");
            assert!(refused.body.contains("stale"), "{}", refused.body);
        }
        assert_eq!(before, (sent.held().await, counted(&sent).await));
        assert!(death_waits(&sent).await, "{face:?}: the death still waits");
        said_another(&sent).await;
        sent.has(MIRA, 3).await;
        assert!(held_now(&sent).await.1, "{face:?}: the one meant died");
    }
}

#[tokio::test]
async fn a_query_by_the_number_answers_the_patient_who_has_it() {
    if !e2e_enabled() {
        return;
    }
    for face in FACES {
        let mut sent = after_ilse(face, MIRA.given("")).await;
        let before = asked_by_number(&sent).await;
        sent.refused_for(MIRA, KEPT).await;
        assert_eq!(before, asked_by_number(&sent).await, "while it is asked");
        said_neither(&sent).await;
        assert_eq!(before, asked_by_number(&sent).await, "after neither");
        sent.refused_for(MIRA, KEPT).await;
        let question = said_one(&sent).await;
        assert_eq!(before, asked_by_number(&sent).await, "after one patient");
        let undone = undo(&sent, question).await;
        assert_eq!(StatusCode::OK, undone.status, "{}", undone.body);
        sent.refused_for(MIRA, KEPT).await;
        said_another(&sent).await;
        let after = asked_by_number(&sent).await;
        let [both, now] = [&before, &after].map(|ids| ids.iter().collect::<BTreeSet<_>>());
        assert!(!now.is_empty(), "{face:?}: the next patient is found");
        assert!(both.is_disjoint(&now), "{face:?}: and nobody else");
        // A message that can be of the former patient is not written on the next one.
        sent.refused_for(MIRA.given(""), KEPT).await;
        sent.has(MIRA, 3).await;
        assert_eq!(after, asked_by_number(&sent).await);
    }
}

#[tokio::test]
async fn what_waits_stays_for_a_steward_when_a_nameless_child_gets_the_number() {
    if !e2e_enabled() {
        return;
    }
    for face in FACES {
        for waits in [CHILD.given("Mira"), CHILD.died()] {
            let mut sent = after_ilse(face, CHILD.on(AHEAD)).await;
            sent.refused_for(waits, KEPT).await;
            sent.new_year().await;
            applied(&mut sent, CHILD).await;
            assert_eq!(3, counted(&sent).await.0, "{face:?}: a record of their own");
            assert!(!held_now(&sent).await.1, "{face:?}: who did not die");
            let page = page(&sent).await;
            let passed: Vec<bool> = page.rows.iter().map(|row| row.passed).collect();
            assert_eq!(vec![true], passed, "{face:?}: {waits:?} is shown");
            assert_eq!(waits.says_died(), death_waits(&sent).await, "{face:?}");
            let refused = one(&sent, &the_one(&sent).await).await;
            assert_eq!(StatusCode::CONFLICT, refused.status, "{}", refused.body);
            another(&sent, &the_one(&sent).await).await;
            assert_eq!(3, counted(&sent).await.0, "{face:?}: no record is made");
        }
    }
}

#[tokio::test]
async fn a_death_that_waits_is_shown_after_a_merge_of_the_number() {
    if !e2e_enabled() {
        return;
    }
    let sent = merged(MIRA.born("").died()).await;
    assert!(death_waits(&sent).await, "a steward reads it first");
    let page = page(&sent).await;
    let rows: Vec<(bool, bool)> = page
        .rows
        .iter()
        .map(|row| (row.joined, row.death.is_some()))
        .collect();
    assert_eq!(vec![(true, true)], rows, "the page names the death");
    only_another(&sent).await;
    assert_eq!(1, questions(&sent).await.len());
}
