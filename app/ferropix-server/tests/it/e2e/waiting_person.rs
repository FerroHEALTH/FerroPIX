// SPDX-FileCopyrightText: Cadasto B.V.
// SPDX-License-Identifier: BUSL-1.1

//! A message about another person under a number of a `local` domain, which waits for a
//! steward, behind `FERROPIX_E2E` (#1428). No specification governs this: our own design.
//! Every name, date and identifier is synthetic.

use ferropix_server::feed::steward::DecideError;
use ferropix_server::feed::waiting::{self, Answer};
use ferropix_server::feed::{Context, Feeder};
use ferropix_server::store::record::Channel;
use ferropix_testkit::containers::e2e_enabled;
use uuid::Uuid;

use super::number_past::{FACES, Face, ILSE, MIRA, Message, Sent};

/// What a question is on and how much waits for its answer: its id, its state, the version of
/// its record, its last message and how many wait.
type Question = (Uuid, String, i32, Option<Uuid>, i64);

/// The questions, the first asked first.
async fn questions(sent: &Sent) -> Vec<Question> {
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
async fn asked(sent: &Sent, waiting: i64) -> Answer {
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

/// Says that both are one patient.
async fn one(feeder: &Feeder, answer: &Answer) -> Result<(), DecideError> {
    let (transaction, _) = waiting::one(feeder, answer, &steward()).await?;
    transaction.commit().await.expect("the answer is committed");
    Ok(())
}

/// Says that they are two.
async fn another(feeder: &Feeder, answer: &Answer) {
    let answered = waiting::another(feeder, answer, &steward()).await;
    let (transaction, _) = answered.expect("two patients");
    transaction.commit().await.expect("the answer is committed");
}

/// Mira under a number of the hospital, and a message of Ilse that waits.
async fn asking(face: Face) -> Sent {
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
        let feeder = sent.feeder();
        one(&feeder, &asked(&sent, 1).await).await.expect("one");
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
    let mut sent = asking(Face::V2).await;
    let feeder = sent.feeder();
    let death = ILSE.local().born("").adt("W-1");
    let death = death.replacen("|F\rPV1", &format!("|F{}Y\rPV1", "|".repeat(22)), 1);
    sent.waits(&death).await;
    let address = MIRA.local().given("").born("").adt("W-2");
    let address = address.replacen("|F\rPV1", "|F|||Lindelaan 1^^Utrecht\rPV1", 1);
    sent.waits(&address).await;
    one(&feeder, &asked(&sent, 3).await).await.expect("one");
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
    let mut sent = asking(Face::V2).await;
    let feeder = sent.feeder();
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
    assert!(matches!(
        one(&feeder, &answer).await,
        Err(DecideError::Feed(_))
    ));
    sent.has(MIRA.local(), 1).await;
    asked(&sent, 2).await;
}

#[tokio::test]
async fn another_patient_is_refused_from_then_on_and_nothing_of_them_is_kept() {
    if !e2e_enabled() {
        return;
    }
    for face in FACES {
        let mut sent = asking(face).await;
        let feeder = sent.feeder();
        another(&feeder, &asked(&sent, 1).await).await;
        sent.refused(ILSE.local()).await;
        let questions = questions(&sent).await;
        assert!(
            matches!(questions.as_slice(), [(_, state, _, None, 0)] if state == "another"),
            "{questions:?}"
        );
        sent.taken(MIRA.family("Verschuur").local(), &[]).await;
    }
}

#[tokio::test]
async fn one_patient_is_undone_and_the_first_one_is_back() {
    if !e2e_enabled() {
        return;
    }
    for face in FACES {
        let mut sent = asking(face).await;
        let feeder = sent.feeder();
        let answer = asked(&sent, 1).await;
        one(&feeder, &answer).await.expect("one");
        let undone = waiting::undo(&feeder, answer.question, "a mistake", &steward()).await;
        let (transaction, _) = undone.expect("undone");
        transaction.commit().await.expect("committed");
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
        let feeder = sent.feeder();
        let shown = asked(&sent, 1).await;
        sent.taken(MIRA.family("Verschuur").local(), &[]).await;
        assert!(matches!(
            one(&feeder, &shown).await,
            Err(DecideError::Stale)
        ));
        let shown = asked(&sent, 1).await;
        sent.refused(ILSE.local()).await;
        assert!(matches!(
            one(&feeder, &shown).await,
            Err(DecideError::Stale)
        ));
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
