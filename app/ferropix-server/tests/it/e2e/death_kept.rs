// SPDX-FileCopyrightText: Cadasto B.V.
// SPDX-License-Identifier: BUSL-1.1

//! A death that a steward's "one patient" kept, when the Source sends what waited again (#1495),
//! over ITI-104 and ITI-8, behind `FERROPIX_E2E`. No specification governs this: our own
//! design. Every name, date and number is synthetic.

use ferropix_operator_api::question::{Question, Questions};
use ferropix_server::feed::waiting::answer::Answer;
use ferropix_testkit::containers::e2e_enabled;
use ferropix_testkit::synthetic::HOSPITAL_DOMAIN;
use http::StatusCode;

use super::fed_message::{FACES, Face, ILSE, MIRA, Message, Sent};
use super::operator::{document, get};
use super::waiting_kept::dead;
use super::waiting_person::{another, asked, one, questions, undo};

const KEPT: &str = "kept-for-data-steward";

/// Mira under a number of the hospital, who died, and Ilse, who is said to be the same patient
/// by a message that waited.
async fn joined(face: Face, held: Message, waited: Message) -> Sent {
    let mut sent = Sent::start(face).await;
    sent.taken(held.died(), &[]).await;
    sent.refused_for(waited, KEPT).await;
    let answered = one(&sent, &asked(&sent, 1).await).await;
    assert_eq!(StatusCode::OK, answered.status, "{}", answered.body);
    assert!(dead(&sent).await, "{face:?}: the answer keeps the death");
    sent
}

/// The patient the record has now. Every feed writes a version, also one that changes nothing.
async fn stored(sent: &Sent) -> String {
    sqlx::query_scalar(
        "SELECT v.demographics::text FROM pix.source_record r
         JOIN pix.source_record_version v ON v.record_id = r.id AND v.version = r.head_version",
    )
    .fetch_one(sent.store().pool())
    .await
    .expect("the patient reads")
}

#[tokio::test]
async fn what_waited_sent_again_changes_nothing_and_keeps_the_death() {
    if !e2e_enabled() {
        return;
    }
    for face in FACES {
        for waited in [ILSE.local(), ILSE.local().lives()] {
            let mut sent = joined(face, MIRA.local(), waited).await;
            let before = stored(&sent).await;
            for _again in 0..2 {
                sent.taken(waited, &[]).await;
                assert!(dead(&sent).await, "{face:?}: {waited:?}");
            }
            assert_eq!(before, stored(&sent).await, "{face:?}: {waited:?}");
            assert_eq!(1, questions(&sent).await.len(), "{face:?}");
        }
    }
}

#[tokio::test]
async fn a_word_whose_place_a_later_one_took_while_it_waited_is_nothing_new_either() {
    if !e2e_enabled() {
        return;
    }
    let first = ILSE.local().lives();
    for face in FACES {
        // An HL7 v2 message that leaves a part out does not take the place of one that states it.
        let beside = if matches!(face, Face::V2) { 2 } else { 1 };
        for (then, waiting) in [
            (first.family("Smit"), 1),
            (ILSE.local().family("Smit"), beside),
        ] {
            let mut sent = Sent::start(face).await;
            sent.taken(MIRA.local().died(), &[]).await;
            sent.refused_for(first, KEPT).await;
            sent.refused_for(then, KEPT).await;
            let answered = one(&sent, &asked(&sent, waiting).await).await;
            assert_eq!(StatusCode::OK, answered.status, "{}", answered.body);
            // The Source sends its queue again.
            for again in [first, then] {
                sent.taken(again, &[]).await;
                assert!(dead(&sent).await, "{face:?}: {again:?} after {then:?}");
            }
        }
    }
}

#[tokio::test]
async fn a_new_registration_without_a_word_on_the_death_is_applied_and_keeps_it() {
    if !e2e_enabled() {
        return;
    }
    for face in FACES {
        let mut sent = joined(face, MIRA.local(), ILSE.local()).await;
        let married = ILSE.local().family("Smit");
        sent.taken(married, &[]).await;
        sent.has(married, 1).await;
        assert!(dead(&sent).await, "{face:?}");
    }
}

#[tokio::test]
async fn a_new_word_that_the_patient_lives_takes_the_death_out() {
    if !e2e_enabled() {
        return;
    }
    for face in FACES {
        for waited in [ILSE.local(), ILSE.local().lives()] {
            let mut sent = joined(face, MIRA.local(), waited).await;
            let married = ILSE.local().family("Smit");
            sent.taken(married.lives(), &[]).await;
            assert!(!dead(&sent).await, "{face:?}: {waited:?}");
            sent.taken(married, &[]).await;
            assert!(!dead(&sent).await, "{face:?}: {waited:?}");
        }
    }
}

#[tokio::test]
async fn a_later_event_is_a_new_word_and_a_new_message_id_is_not() {
    if !e2e_enabled() {
        return;
    }
    let sent = joined(Face::V2, MIRA.local(), ILSE.local().lives()).await;
    let again = ILSE.local().lives().adt("AGAIN-1");
    sent.takes(&again.replacen("|20261025100000|", "|20261025113000|", 1))
        .await;
    assert!(dead(&sent).await, "the same word in another envelope");
    let later = ILSE.local().lives().adt("LATER-1");
    let later = later.replacen("EVN||20261025100000", "EVN||20261026100000", 1);
    sent.takes(&later).await;
    assert!(!dead(&sent).await, "a word of the day after");
}

#[tokio::test]
async fn another_resource_id_and_version_make_no_new_word() {
    if !e2e_enabled() {
        return;
    }
    let lives = ILSE.local().lives();
    let sent = joined(Face::Fhir, MIRA.local(), lives).await;
    let mut patient = lives.patient();
    patient["id"] = "again".into();
    patient["meta"]["versionId"] = "2".into();
    patient["meta"]["lastUpdated"] = "2026-10-27T10:00:00Z".into();
    let patient = serde_json::from_value(patient).expect("a patient");
    let answer = sent.pix().feed(HOSPITAL_DOMAIN, "H-1", &patient).await;
    assert!(answer.status.is_success(), "{}", answer.body);
    assert!(dead(&sent).await);
}

#[tokio::test]
async fn a_source_that_said_the_death_itself_takes_it_back_by_saying_that_they_live() {
    if !e2e_enabled() {
        return;
    }
    let mut sent = joined(Face::Fhir, MIRA.local(), ILSE.local()).await;
    sent.taken(ILSE.local().died(), &[]).await;
    // NOTE: FHIR R4 Patient.deceased[x], Comments: no value is "no statement" on the death.
    sent.taken(ILSE.local(), &["death"]).await;
    assert!(dead(&sent).await, "it said nothing of it");
    sent.taken(ILSE.local().lives(), &[]).await;
    assert!(!dead(&sent).await, "it took back what it had said");
}

#[tokio::test]
async fn an_undo_takes_the_word_of_its_answer_back() {
    if !e2e_enabled() {
        return;
    }
    for face in FACES {
        let mut sent = joined(face, MIRA.local(), ILSE.local()).await;
        let undone = undo(&sent, questions(&sent).await[0].0).await;
        assert_eq!(StatusCode::OK, undone.status, "{}", undone.body);
        assert!(dead(&sent).await, "{face:?}");
        sent.refused(ILSE.local()).await;
        sent.taken(MIRA.local().lives(), &[]).await;
        assert!(!dead(&sent).await, "{face:?}: as before the answer");
    }
}

/// Mira under her national number, whose last day was taken back, and who died.
async fn national(face: Face) -> Sent {
    let open = MIRA.on(("2020-01-01", ""));
    let mut sent = Sent::start(face).await;
    for message in [open, MIRA.on(("2020-01-01", "2020-12-31")), open.died()] {
        assert!(sent.send(message).await.is_some(), "{message:?}");
    }
    sent.refused_for(ILSE, KEPT).await;
    assert_eq!((false, false), told(&sent).await, "{face:?}: whose it is");
    let answered = one(&sent, &asked(&sent, 1).await).await;
    assert_eq!(StatusCode::OK, answered.status, "{}", answered.body);
    assert!(dead(&sent).await, "{face:?}");
    sent
}

/// What the list and the page of the one open question say of whether the patient lives.
async fn told(sent: &Sent) -> (bool, bool) {
    let page = get(sent.pix(), "/operator/questions").await;
    let page: Questions = document(&page, "the questions");
    assert_eq!(1, page.rows.len());
    let uri = format!("/operator/questions/{}", page.rows[0].id);
    let question: Question = document(&get(sent.pix(), &uri).await, "the question");
    (page.rows[0].lives, question.lives)
}

#[tokio::test]
async fn under_a_national_number_the_repeat_keeps_the_death() {
    if !e2e_enabled() {
        return;
    }
    for face in FACES {
        let mut sent = national(face).await;
        assert!(sent.send(ILSE).await.is_some(), "{face:?}");
        assert!(dead(&sent).await, "{face:?}");
    }
}

#[tokio::test]
async fn that_the_patient_of_a_national_number_lives_is_asked_once() {
    if !e2e_enabled() {
        return;
    }
    for face in FACES {
        for lives in [true, false] {
            let mut sent = national(face).await;
            sent.refused_for(ILSE.lives(), KEPT).await;
            sent.refused_for(ILSE.lives(), KEPT).await;
            assert_eq!((true, true), told(&sent).await, "{face:?}");
            // Another message of the patient does not answer it.
            assert!(sent.send(ILSE).await.is_some(), "{face:?}");
            assert!(dead(&sent).await, "{face:?}");
            let questions = questions(&sent).await;
            let open: Vec<_> = questions.iter().filter(|row| row.1 == "open").collect();
            let [(question, _, version, Some(message), _)] = open.as_slice() else {
                panic!("one open question: {questions:?}");
            };
            let answer = Answer {
                question: *question,
                version: *version,
                message: *message,
                reason: String::from("asked the registry"),
            };
            if lives {
                let answered = one(&sent, &answer).await;
                assert_eq!(StatusCode::OK, answered.status, "{}", answered.body);
            } else {
                another(&sent, &answer).await;
            }
            assert_eq!(!lives, dead(&sent).await, "{face:?}");
            for again in [ILSE.lives(), ILSE] {
                assert!(sent.send(again).await.is_some(), "{face:?}: {again:?}");
                assert_eq!(!lives, dead(&sent).await, "{face:?}: {again:?}");
            }
        }
    }
}
