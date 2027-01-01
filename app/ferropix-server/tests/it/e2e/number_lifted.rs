// SPDX-FileCopyrightText: Cadasto B.V.
// SPDX-License-Identifier: BUSL-1.1

//! Whose a number is after its last day was taken back once it was over, by a message that does
//! not say that it is the later one (#1437), over ITI-104 and ITI-8, behind `FERROPIX_E2E`. No
//! specification governs this: our own design. Every name, date and number is synthetic.

use ferropix_testkit::containers::e2e_enabled;
use http::StatusCode;

use super::fed_message::{FACES, Face, ILSE, MIRA, Message, Sent};
use super::numbers_at_upgrade::queries;
use super::waiting_person::{another, asked, one, questions};

/// The number from its first day on.
const OPEN: (&str, &str) = ("2015-03-01", "");

/// The number with a last day that is over.
const ENDED: (&str, &str) = ("2015-03-01", "2020-12-31");

/// The next patient, who shares her given name with the one before.
const NEXT: Message = ILSE.given("Mira");

/// The one before, married.
const MARRIED: Message = MIRA.family("Smit");

const KEPT: &str = "kept-for-data-steward";

/// Sends `message`, which is applied.
async fn applied(sent: &mut Sent, message: Message) {
    let told = sent.send(message).await;
    assert!(told.is_some(), "{message:?} is applied");
}

/// A server that was sent Mira with her first day, with her last day, and with her first day
/// alone again.
async fn lifted(face: Face) -> Sent {
    let mut sent = Sent::start(face).await;
    applied(&mut sent, MIRA.on(OPEN)).await;
    applied(&mut sent, MIRA.on(ENDED)).await;
    sent.taken(MIRA.on(OPEN), &["number"]).await;
    sent
}

/// Answers the one question there is with "one patient".
async fn joined(sent: &Sent) {
    let asked = asked(sent, 1).await;
    let answer = one(sent, &asked).await;
    assert_eq!(StatusCode::OK, answer.status, "{}", answer.body);
}

#[tokio::test]
async fn the_next_patient_is_not_written_over_one_whose_last_day_was_taken_back() {
    if !e2e_enabled() {
        return;
    }
    for face in FACES {
        let mut sent = lifted(face).await;
        sent.refused_for(NEXT, KEPT).await;
        sent.has(MIRA, 1).await;
        sent.refused_for(NEXT, KEPT).await;
        assert_eq!(1, questions(&sent).await.len(), "{face:?}: asked once");
        // The last day again, and the number is the next patient's: nothing is left to ask.
        applied(&mut sent, MIRA.on(ENDED)).await;
        applied(&mut sent, NEXT).await;
        sent.has(NEXT, 2).await;
        assert!(questions(&sent).await.is_empty(), "{face:?}");
    }
}

#[tokio::test]
async fn the_query_of_the_upgrade_page_counts_the_numbers_it_reaches() {
    if !e2e_enabled() {
        return;
    }
    let query = queries().pop().expect("the query");
    let mut sent = lifted(Face::Fhir).await;
    let count = async |sent: &Sent| -> (i64, i64) {
        sqlx::query_as(sqlx::AssertSqlSafe(query.clone()))
            .fetch_one(sent.store().pool())
            .await
            .expect("the query reads")
    };
    assert_eq!((1, 0), count(&sent).await);
    applied(&mut sent, MIRA.on(ENDED)).await;
    assert_eq!((1, 1), count(&sent).await);
}

#[tokio::test]
async fn one_answer_about_a_marriage_settles_the_messages_after_it() {
    if !e2e_enabled() {
        return;
    }
    for face in FACES {
        let mut sent = lifted(face).await;
        sent.refused_for(MARRIED, KEPT).await;
        // Her old name meanwhile leaves the question as it is.
        applied(&mut sent, MIRA).await;
        joined(&sent).await;
        sent.has(MARRIED, 1).await;
        applied(&mut sent, MARRIED).await;
        // An old message of hers, and the new one again.
        applied(&mut sent, MIRA).await;
        applied(&mut sent, MARRIED).await;
        sent.has(MARRIED, 1).await;
        let states: Vec<String> = questions(&sent)
            .await
            .into_iter()
            .map(|one| one.1)
            .collect();
        assert_eq!(vec!["one"], states, "{face:?}: nothing is asked anew");
    }
}

#[tokio::test]
async fn one_answer_about_a_corrected_birth_date_settles_the_messages_after_it() {
    if !e2e_enabled() {
        return;
    }
    let corrected = MIRA.born("1950-01-20");
    for face in FACES {
        let mut sent = lifted(face).await;
        sent.refused_for(corrected, KEPT).await;
        joined(&sent).await;
        sent.has(corrected, 1).await;
        applied(&mut sent, corrected).await;
        assert_eq!(1, questions(&sent).await.len(), "{face:?}");
    }
}

#[tokio::test]
async fn a_patient_a_steward_said_is_another_one_is_not_asked_about_again_and_a_marriage_is() {
    if !e2e_enabled() {
        return;
    }
    for face in FACES {
        let mut sent = lifted(face).await;
        sent.refused_for(NEXT, KEPT).await;
        let question = asked(&sent, 1).await;
        another(&sent, &question).await;
        sent.refused_for(NEXT, "said-another-patient").await;
        // Her marriage to somebody of the family of that other patient is not that patient.
        sent.refused_for(MIRA.family("Verschuur"), KEPT).await;
        sent.has(MIRA, 1).await;
        assert_eq!(2, questions(&sent).await.len(), "{face:?}");
    }
}

#[tokio::test]
async fn a_source_that_states_the_first_day_settles_the_question_itself() {
    if !e2e_enabled() {
        return;
    }
    for face in FACES {
        let mut sent = lifted(face).await;
        sent.refused_for(MARRIED, KEPT).await;
        applied(&mut sent, MIRA.on(OPEN)).await;
        assert_eq!(
            1,
            questions(&sent).await.len(),
            "{face:?}: she is as before"
        );
        applied(&mut sent, MARRIED.on(OPEN)).await;
        sent.has(MARRIED, 1).await;
        assert!(questions(&sent).await.is_empty(), "{face:?}");
    }
}

#[tokio::test]
async fn a_death_of_the_next_patient_that_waits_is_not_lost_when_the_number_passes_on() {
    if !e2e_enabled() {
        return;
    }
    for face in FACES {
        let mut sent = lifted(face).await;
        sent.refused_for(NEXT.died(), KEPT).await;
        applied(&mut sent, MIRA.on(ENDED)).await;
        applied(&mut sent, NEXT).await;
        sent.has(NEXT, 2).await;
        // It says nothing of the death, so a steward still sees the message that does.
        asked(&sent, 1).await;
    }
}
