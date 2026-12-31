// SPDX-FileCopyrightText: Cadasto B.V.
// SPDX-License-Identifier: BUSL-1.1

//! What a message that waits for a steward, and the answer, outlast, behind `FERROPIX_E2E`
//! (#1428): no ordinary message of the patient held ends a question, the other person does not
//! come in by halves after "another patient", a merge hides nothing, and neither an answer nor
//! its undo takes away what came since. No specification governs this: our own design. Every
//! name, date and identifier is synthetic.

use ferropix_operator_api::overview::Overview;
use ferropix_operator_api::question::{Answered, Questions};
use ferropix_testkit::containers::e2e_enabled;
use ferropix_testkit::synthetic::HOSPITAL_DOMAIN;
use http::{Method, StatusCode};

use super::fed_message::{FACES, Face, ILSE, MIRA, Message, Sent};
use super::feeds::condition;
use super::operator::{document, get};
use super::waiting_person::{another, asked, asking, one, questions, undo};

/// Whether the record says that its patient died.
pub(super) async fn dead(sent: &Sent) -> bool {
    sqlx::query_scalar(
        "SELECT coalesce(v.demographics ->> 'deceasedBoolean', 'true') <> 'false'
                AND (v.demographics ? 'deceasedBoolean' OR v.demographics ? 'deceasedDateTime')
         FROM pix.source_record r JOIN pix.source_record_version v
           ON v.record_id = r.id AND v.version = r.head_version",
    )
    .fetch_one(sent.store().pool())
    .await
    .expect("the record reads")
}

/// The ADT^A08 `control` of `message` with `died` in PID-29 and PID-30.
fn ended(message: Message, control: &str, died: &str) -> String {
    let fields = format!("|F{}{died}\rPV1", "|".repeat(21));
    message.adt(control).replacen("|F\rPV1", &fields, 1)
}

/// Sends that the patient of `message` died, which is taken.
async fn dies(sent: &Sent, face: Face, message: Message) {
    if face == Face::V2 {
        sent.takes(&ended(message, "D-1", "20261220|Y")).await;
        return;
    }
    let mut patient = message.patient();
    patient["deceasedDateTime"] = "2026-12-20".into();
    let patient = serde_json::from_value(patient).expect("a patient");
    let answer = sent.pix().feed(HOSPITAL_DOMAIN, "H-1", &patient).await;
    assert!(answer.status.is_success(), "{}", answer.body);
}

#[tokio::test]
async fn a_second_name_or_an_initial_in_common_ends_no_question() {
    if !e2e_enabled() {
        return;
    }
    for face in FACES {
        for given in ["Mira^Maria", "Mira^M", "Mira^I"] {
            let mut sent = Sent::start(face).await;
            sent.taken(MIRA.local(), &[]).await;
            sent.refused(ILSE.given("Ilse^Maria").local()).await;
            if face == Face::V2 {
                sent.waits(&ended(ILSE.given("Ilse^Maria").local(), "W-1", "|Y"))
                    .await;
            }
            sent.taken(MIRA.given(given).local(), &[]).await;
            let left = questions(&sent).await;
            assert_eq!(1, left.len(), "{face:?} {given}");
            assert_eq!(1, left[0].4, "{face:?} {given}: the message still waits");
            assert!(!dead(&sent).await, "{face:?} {given}: the other one died");
        }
    }
}

#[tokio::test]
async fn after_another_patient_that_person_does_not_come_in_by_halves() {
    if !e2e_enabled() {
        return;
    }
    for face in FACES {
        let mut sent = asking(face).await;
        another(&sent, &asked(&sent, 1).await).await;
        sent.refused(ILSE.born(MIRA_BORN).local()).await;
        sent.refused(ILSE.given("Ilse^M").local()).await;
        sent.refused(ILSE.given("").local()).await;
        sent.refused(ILSE.local()).await;
        assert_eq!(1, questions(&sent).await.len(), "{face:?}: nobody is asked");
        sent.has(MIRA.local(), 1).await;
        sent.taken(MIRA.family("Verschuur").local(), &[]).await;
    }
}

/// The birth date of [`MIRA`].
const MIRA_BORN: &str = "1950-01-02";

#[tokio::test]
async fn a_merge_of_the_number_leaves_the_question_to_answer() {
    if !e2e_enabled() {
        return;
    }
    let sent = asking(Face::V2).await;
    let second = |text: String| text.replacen("H-1^^^", "H-2^^^", 1);
    sent.waits(&ended(ILSE.local(), "W-1", "20261220|Y")).await;
    sent.takes(&second(MIRA.local().adt("S-1"))).await;
    let merge = second(MIRA.local().adt("S-2"))
        .replacen("ADT^A08^ADT_A01", "ADT^A40^ADT_A39", 1)
        .replacen("PV1|1|O\r", "MRG|H-1^^^&2.999.1.1&ISO\rPV1|1|O\r", 1);
    sent.takes(&merge).await;
    let page = get(sent.pix(), "/operator/questions").await;
    let page: Questions = document(&page, "the questions");
    assert_eq!((1, 1), (page.total, page.rows.len()));
    let uri = format!("/operator/questions/{}", page.rows[0].id);
    assert!(get(sent.pix(), &uri).await.status.is_success());
    let overview = get(sent.pix(), "/operator/overview").await;
    let overview: Overview = document(&overview, "the overview");
    assert_eq!((1, 1), (overview.questions.open, overview.questions.deaths));
    let shown = asked(&sent, 1).await;
    let refused = one(&sent, &shown).await;
    assert_eq!(StatusCode::CONFLICT, refused.status, "{}", refused.body);
    another(&sent, &shown).await;
    let overview = get(sent.pix(), "/operator/overview").await;
    let overview: Overview = document(&overview, "the overview");
    assert_eq!((0, 0), (overview.questions.open, overview.questions.deaths));
}

#[tokio::test]
async fn an_undo_writes_nobody_over_the_next_patient_of_a_removed_number() {
    if !e2e_enabled() {
        return;
    }
    let mut sent = asking(Face::Fhir).await;
    let answered = one(&sent, &asked(&sent, 1).await).await;
    assert_eq!(StatusCode::OK, answered.status, "{}", answered.body);
    let uri = format!("/fhir/Patient?{}", condition(HOSPITAL_DOMAIN, "H-1"));
    let pix = sent.pix();
    let removed = pix
        .send(Method::DELETE, &uri, Some(&pix.source()), &[], None)
        .await;
    assert!(removed.status.is_success(), "{}", removed.body);
    let oda = ILSE.given("Oda").born("1931-05-06").local();
    sent.taken(oda, &[]).await;
    assert!(questions(&sent).await.is_empty(), "nothing is left to undo");
    sent.has(oda, 1).await;
}

#[tokio::test]
async fn an_undo_takes_nothing_away_that_the_source_sent_since() {
    if !e2e_enabled() {
        return;
    }
    for face in FACES {
        let sent = asking(face).await;
        let answered = one(&sent, &asked(&sent, 1).await).await;
        assert_eq!(StatusCode::OK, answered.status, "{}", answered.body);
        dies(&sent, face, ILSE.local()).await;
        let refused = undo(&sent, questions(&sent).await[0].0).await;
        assert_eq!(StatusCode::CONFLICT, refused.status, "{face:?}");
        assert!(dead(&sent).await, "{face:?}");
        sent.has(ILSE.local(), 1).await;
    }
}

/// The open questions, each with how many messages wait.
async fn waits(sent: &Sent) -> Vec<i64> {
    let questions = questions(sent).await;
    let open = questions.iter().filter(|question| question.1 == "open");
    open.map(|question| question.4).collect()
}

#[tokio::test]
async fn an_undo_applies_what_came_about_the_patient_who_is_back() {
    if !e2e_enabled() {
        return;
    }
    let noor = MIRA
        .local()
        .given("Noor")
        .family("Terpstra")
        .born("1944-03-04");
    for face in FACES {
        let mut sent = asking(face).await;
        let answer = asked(&sent, 1).await;
        let answered = one(&sent, &answer).await;
        assert_eq!(StatusCode::OK, answered.status, "{}", answered.body);
        // Mira is asked about while the number has Ilse, and so is a third person.
        sent.refused(MIRA.local().family("Verschuur")).await;
        sent.refused(MIRA.local().family("Verschuur").died()).await;
        sent.refused(noor).await;
        assert_eq!(2, waits(&sent).await.len(), "{face:?}");
        let undone = undo(&sent, answer.question).await;
        assert_eq!(StatusCode::OK, undone.status, "{}", undone.body);
        sent.has(MIRA.local().family("Verschuur"), 1).await;
        assert!(dead(&sent).await, "{face:?}: the death is on the record");
        assert_eq!(vec![1], waits(&sent).await, "{face:?}: the third person");
        // Ilse is another patient, and Mira is asked about no more.
        sent.refused(ILSE.local()).await;
        sent.taken(MIRA.local().family("Verschuur").died(), &[])
            .await;
        assert_eq!(vec![1], waits(&sent).await, "{face:?}");
    }
}

#[tokio::test]
async fn an_undo_leaves_a_death_with_another_birth_date_to_a_steward() {
    if !e2e_enabled() {
        return;
    }
    for face in FACES {
        let mut sent = asking(face).await;
        let answer = asked(&sent, 1).await;
        let answered = one(&sent, &answer).await;
        assert_eq!(StatusCode::OK, answered.status, "{}", answered.body);
        sent.refused(MIRA.local().born("1950-01-03").died()).await;
        let undone = undo(&sent, answer.question).await;
        assert_eq!(StatusCode::OK, undone.status, "{}", undone.body);
        sent.has(MIRA.local(), 1).await;
        assert!(
            !dead(&sent).await,
            "{face:?}: nobody said whose death it is"
        );
        assert_eq!(vec![1], waits(&sent).await, "{face:?}");
    }
}

#[tokio::test]
async fn a_message_repeated_since_does_not_stop_an_undo() {
    if !e2e_enabled() {
        return;
    }
    for face in FACES {
        let mut sent = asking(face).await;
        let answered = one(&sent, &asked(&sent, 1).await).await;
        assert_eq!(StatusCode::OK, answered.status, "{}", answered.body);
        sent.taken(ILSE.local(), &[]).await;
        let undone = undo(&sent, questions(&sent).await[0].0).await;
        assert_eq!(StatusCode::OK, undone.status, "{}", undone.body);
        sent.has(MIRA.local(), 1).await;
    }
}

#[tokio::test]
async fn one_patient_takes_no_death_away_that_came_while_the_message_waited() {
    if !e2e_enabled() {
        return;
    }
    for face in FACES {
        let sent = asking(face).await;
        if face == Face::V2 {
            sent.waits(&ended(ILSE.local(), "W-1", "|N")).await;
        }
        dies(&sent, face, MIRA.local()).await;
        let answered = one(&sent, &asked(&sent, 1).await).await;
        assert_eq!(StatusCode::OK, answered.status, "{}", answered.body);
        sent.has(ILSE.local(), 1).await;
        assert!(dead(&sent).await, "{face:?}");
    }
}

#[tokio::test]
async fn one_patient_on_a_message_older_than_the_record_says_that_it_wrote_nothing() {
    if !e2e_enabled() {
        return;
    }
    let sent = asking(Face::V2).await;
    let newer = MIRA.local().adt("N-1").replace("20261025", "20261026");
    sent.takes(&newer).await;
    let answer = asked(&sent, 1).await;
    let answered: Answered = document(&one(&sent, &answer).await, "the answer");
    assert!(!answered.written);
    sent.has(MIRA.local(), 1).await;
}
