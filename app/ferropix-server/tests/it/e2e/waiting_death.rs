// SPDX-FileCopyrightText: Cadasto B.V.
// SPDX-License-Identifier: BUSL-1.1

//! Which message that a patient died is not written on the patient who has the number, behind
//! `FERROPIX_E2E` (#1447, #1448): one that itself states another first given name, birth date or
//! national number. No specification governs this: our own design. Every name, date and
//! identifier is synthetic.

use ferropix_testkit::containers::e2e_enabled;
use http::StatusCode;

use super::fed_message::{FACES, Face, MIRA, Message, Sent};
use super::hl7v2::code;
use super::waiting_kept::dead;
use super::waiting_person::{another, asked, one, questions, undo};

/// A father whose number of the hospital comes without a national one.
const FATHER: Message = MIRA.given("Johannes").sex("male").local();

/// His son, who has his name.
const SON: Message = FATHER.born("1981-07-09");

/// His twin.
const TWIN: Message = FATHER.given("Gijs");

/// Sends the death `died`, which is not written.
async fn not_written(sent: &mut Sent, died: Message) {
    sent.refused(died.died()).await;
    assert!(!dead(sent).await, "{died:?}: the patient held lives");
}

/// Sends the death `died`, which is written.
async fn written(sent: &mut Sent, died: Message) {
    let told = sent.send(died.died()).await;
    assert!(told.is_some(), "{died:?}");
    assert!(dead(sent).await, "{died:?}");
}

/// The questions left once the source put everything right that differed. HL7 v2 applies the
/// death that waited, and an ITI-104 message states a whole patient of before, so there the
/// question stays until the death is sent again.
fn left(face: Face) -> Vec<bool> {
    if face == Face::Fhir {
        vec![true]
    } else {
        Vec::new()
    }
}

/// Whether each open question reports a death.
async fn deaths(sent: &Sent) -> Vec<bool> {
    sqlx::query_scalar("SELECT death FROM pix.holder_question WHERE state = 'open' ORDER BY id")
        .fetch_all(sent.store().pool())
        .await
        .expect("the questions read")
}

/// Holds that each death `died` over the patient `held` waits, and stays waiting.
async fn each_waits(deaths_of: &[(Message, Message)]) {
    for face in FACES {
        for (held, died) in deaths_of.iter().copied() {
            let mut sent = Sent::start(face).await;
            sent.taken(held, &[]).await;
            not_written(&mut sent, died).await;
            sent.refused_for(died.died(), "kept-for-data-steward").await;
            assert_eq!(vec![true], deaths(&sent).await, "{face:?}: {died:?}");
            // The patient held is as before, and their next message ends no question.
            sent.taken(held.family("Verschuur"), &[]).await;
            assert!(!dead(&sent).await, "{face:?}: {died:?}");
            assert_eq!(vec![true], deaths(&sent).await, "{face:?}: {died:?}");
        }
    }
}

#[tokio::test]
async fn a_death_with_another_name_or_birth_date_waits() {
    if !e2e_enabled() {
        return;
    }
    each_waits(&[(FATHER, SON), (FATHER, SON.born("1981")), (FATHER, TWIN)]).await;
}

#[tokio::test]
async fn a_death_of_one_whose_patient_held_has_a_national_number_waits() {
    if !e2e_enabled() {
        return;
    }
    let known = FATHER.national(1);
    each_waits(&[
        (known, SON),
        (known, TWIN),
        (known, FATHER.national(2)),
        (known, TWIN.national(2)),
    ])
    .await;
}

#[tokio::test]
async fn a_late_death_waits_when_it_states_another_name_or_national_number() {
    if !e2e_enabled() {
        return;
    }
    for died in [TWIN.national(2), FATHER.national(2), TWIN, SON] {
        let mut sent = Sent::start(Face::V2).await;
        sent.taken(FATHER.national(1), &[]).await;
        let late = died.died().adt("L-1");
        let late = late.replacen("EVN||20261025100000", "EVN||20261025090000", 1);
        sent.waits(&late).await;
        assert!(!dead(&sent).await, "{died:?}");
        assert_eq!(vec![true], deaths(&sent).await, "{died:?}");
    }
    let mut sent = Sent::start(Face::V2).await;
    sent.taken(FATHER.national(1), &[]).await;
    let late = FATHER.national(1).died().adt("L-1");
    let late = late.replacen("EVN||20261025100000", "EVN||20261025090000", 1);
    sent.takes(&late).await;
    assert!(dead(&sent).await, "his own late death");
}

#[tokio::test]
async fn a_death_waits_beside_a_question_that_stands_and_the_patient_held_can_die() {
    if !e2e_enabled() {
        return;
    }
    for face in FACES {
        let mut sent = Sent::start(face).await;
        sent.taken(FATHER.national(1), &[]).await;
        sent.refused(SON.national(2)).await;
        not_written(&mut sent, SON).await;
        not_written(&mut sent, SON.national(2)).await;
        let count = questions(&sent).await.len();
        assert_eq!(1, count, "{face:?}: one son is one question");
        written(&mut sent, FATHER.national(1)).await;
        assert_eq!(1, questions(&sent).await.len(), "{face:?}");
    }
}

#[tokio::test]
async fn after_another_patient_no_death_of_theirs_is_written() {
    if !e2e_enabled() {
        return;
    }
    for face in FACES {
        let mut sent = Sent::start(face).await;
        sent.taken(FATHER, &[]).await;
        not_written(&mut sent, SON).await;
        let answer = questions(&sent).await;
        another(&sent, &asked(&sent, answer[0].4).await).await;
        not_written(&mut sent, SON).await;
        assert!(deaths(&sent).await.is_empty(), "{face:?}: nobody is asked");
        written(&mut sent, FATHER).await;
    }
}

/// Holds that each death `died` over the patient `held` is written, and that nobody is asked.
async fn each_is_written(deaths_of: &[(&str, Message, Message)]) {
    for face in FACES {
        for (what, held, died) in deaths_of.iter().copied() {
            let mut sent = Sent::start(face).await;
            sent.taken(held, &[]).await;
            written(&mut sent, died).await;
            assert!(questions(&sent).await.is_empty(), "{what}, {face:?}");
        }
    }
}

#[tokio::test]
async fn a_death_of_the_patient_held_is_written() {
    if !e2e_enabled() {
        return;
    }
    let known = FATHER.national(1);
    each_is_written(&[
        ("the same data", known, known),
        ("a marriage name", known, known.family("Verschuur")),
        ("no national number", known, FATHER),
        ("a first national number", FATHER, known),
    ])
    .await;
}

#[tokio::test]
async fn a_death_with_a_name_written_out_or_shortened_is_written() {
    if !e2e_enabled() {
        return;
    }
    each_is_written(&[
        ("an added name", FATHER, FATHER.given("Johannes^Maria")),
        (
            "initials",
            FATHER.given("Johannes^Maria"),
            FATHER.given("J.M."),
        ),
        (
            "initials written out",
            FATHER.given("J.M."),
            FATHER.given("Johannes^Maria"),
        ),
        ("a short name", FATHER.given("Jo"), FATHER),
    ])
    .await;
}

#[tokio::test]
async fn a_correction_and_then_the_death_is_written_and_a_dead_patient_is_corrected() {
    if !e2e_enabled() {
        return;
    }
    let known = FATHER.national(1);
    for face in FACES {
        for right in [
            known.born("1950-01-20"),
            known.given("Pieter"),
            known.national(2),
        ] {
            let mut sent = Sent::start(face).await;
            sent.taken(known, &[]).await;
            not_written(&mut sent, right).await;
            assert!(sent.send(right).await.is_some(), "{face:?}: {right:?}");
            assert_eq!(left(face), deaths(&sent).await, "{face:?}: {right:?}");
            assert_eq!(face == Face::V2, dead(&sent).await, "{face:?}: {right:?}");
            written(&mut sent, right).await;
            assert!(questions(&sent).await.is_empty(), "{face:?}: {right:?}");
            // A correction of one who is dead turns nobody into a dead patient.
            written(&mut sent, known).await;
        }
    }
}

#[tokio::test]
async fn a_name_put_right_alone_does_not_bring_the_death_in() {
    if !e2e_enabled() {
        return;
    }
    let both = FATHER.given("Gijs").born("1981-07-09");
    for face in FACES {
        let mut sent = Sent::start(face).await;
        sent.taken(FATHER, &[]).await;
        not_written(&mut sent, both).await;
        sent.taken(TWIN, &["name"]).await;
        assert!(!dead(&sent).await, "{face:?}: the birth date still differs");
        assert_eq!(vec![true], deaths(&sent).await, "{face:?}");
        sent.taken(both, &["birth date"]).await;
        assert_eq!(left(face), deaths(&sent).await, "{face:?}");
        written(&mut sent, both).await;
        assert!(questions(&sent).await.is_empty(), "{face:?}");
    }
}

#[tokio::test]
async fn a_death_beside_a_word_that_they_live_is_not_for_the_source_to_settle() {
    if !e2e_enabled() {
        return;
    }
    let both = FATHER.given("Gijs").born("1981-07-09");
    for face in FACES {
        let mut sent = Sent::start(face).await;
        sent.taken(FATHER, &[]).await;
        not_written(&mut sent, both).await;
        sent.refused(both.lives()).await;
        sent.taken(TWIN, &["name"]).await;
        sent.taken(both, &["birth date"]).await;
        assert_eq!(vec![true], deaths(&sent).await, "{face:?}");
        assert!(!dead(&sent).await, "{face:?}: nobody answered yet");
    }
}

#[tokio::test]
async fn a_refused_death_comes_in_after_the_correction_with_a_new_control_id() {
    if !e2e_enabled() {
        return;
    }
    let held = MIRA.given("Johannes").sex("male");
    let right = held.born("1950-01-20");
    let mut sent = Sent::start(Face::V2).await;
    sent.taken(held, &[]).await;
    let answer = sent.v2.send(&right.died().adt("R-1")).await;
    assert_eq!("AE", code(&answer), "{answer}");
    assert!(answer.contains("new MSH-10"), "{answer}");
    sent.takes(&right.adt("R-2")).await;
    sent.v2.send(&right.died().adt("R-1")).await;
    assert!(!dead(&sent).await, "R-1 was answered before");
    sent.takes(&right.died().adt("R-3")).await;
    assert!(dead(&sent).await);
}

#[tokio::test]
async fn one_patient_who_died_is_written_and_undone() {
    if !e2e_enabled() {
        return;
    }
    for face in FACES {
        let mut sent = Sent::start(face).await;
        sent.taken(FATHER, &[]).await;
        not_written(&mut sent, SON).await;
        let answer = asked(&sent, 1).await;
        let answered = one(&sent, &answer).await;
        assert_eq!(StatusCode::OK, answered.status, "{}", answered.body);
        assert!(dead(&sent).await, "{face:?}");
        let undone = undo(&sent, answer.question).await;
        assert_eq!(StatusCode::OK, undone.status, "{}", undone.body);
        assert!(!dead(&sent).await, "{face:?}");
        not_written(&mut sent, SON).await;
    }
}

#[tokio::test]
async fn under_a_national_number_a_death_with_one_difference_is_refused() {
    if !e2e_enabled() {
        return;
    }
    let held = MIRA.given("Johannes").sex("male");
    for face in FACES {
        for right in [held.born("1950-01-20"), held.given("Gijs")] {
            let mut sent = Sent::start(face).await;
            sent.taken(held, &[]).await;
            not_written(&mut sent, right).await;
            sent.refused_for(right.died(), "death-refused").await;
            assert!(questions(&sent).await.is_empty(), "{face:?}");
            assert!(sent.send(right).await.is_some(), "{face:?}: {right:?}");
            written(&mut sent, right).await;
        }
        let mut sent = Sent::start(face).await;
        sent.taken(held, &[]).await;
        written(&mut sent, held.family("Verschuur").given("J.M.")).await;
    }
}
