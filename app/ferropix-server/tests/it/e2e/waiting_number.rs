// SPDX-FileCopyrightText: Cadasto B.V.
// SPDX-License-Identifier: BUSL-1.1

//! Which second name, initial or national number says that a message under a number of a
//! `local` domain is about another person, behind `FERROPIX_E2E` (#1447, #1448). No
//! specification governs this: our own design. Every name, date and identifier is synthetic.

use ferropix_testkit::containers::e2e_enabled;
use http::StatusCode;

use super::number_past::{FACES, Face, ILSE, MIRA, Message, Sent};
use super::waiting_person::{another, asked, nothing_asked, one, questions, undo};

/// A father with a national number of his own.
const FATHER: Message = MIRA.given("Pieter").sex("male").local().national(1);

/// His son, who has his name.
const SON: Message = FATHER.born("1981-07-09").national(2);

/// The second of twins, whose first is [`FATHER`].
const TWIN: Message = FATHER.given("Gijs").national(2);

/// `held` under a number, and `message` under the same, which waits.
async fn asking(face: Face, held: Message, message: Message) -> Sent {
    let mut sent = Sent::start(face).await;
    sent.taken(held, &[]).await;
    sent.refused(message).await;
    asked(&sent, 1).await;
    sent
}

#[tokio::test]
async fn a_second_name_or_an_initial_in_common_brings_nobody_in() {
    if !e2e_enabled() {
        return;
    }
    for face in FACES {
        for (held, given) in [
            ("Mira", "Ilse^M."),
            ("Mira", "Ilse^Mira"),
            ("Mira^Ilse", "Ilse"),
            ("Mira^Ilse", "Ilse^Mira"),
        ] {
            let held = MIRA.given(held).local();
            let sent = asking(face, held, ILSE.given(given).local()).await;
            sent.has(held, 1).await;
        }
    }
}

#[tokio::test]
async fn an_initial_written_out_and_a_second_name_stay_one_patient() {
    if !e2e_enabled() {
        return;
    }
    for face in FACES {
        for (held, given) in [
            ("M.", "Mira"),
            ("Mira", "M."),
            ("Mira", "Mira^Johanna"),
            ("Mira^Johanna", "Mira^J."),
        ] {
            let mut sent = Sent::start(face).await;
            sent.taken(MIRA.given(held).local(), &[]).await;
            let now = MIRA.given(given).born("1950-11-30").local();
            assert!(sent.send(now).await.is_some(), "{face:?}: {held}, {given}");
            sent.has(now, 1).await;
        }
    }
}

#[tokio::test]
async fn twins_and_a_father_and_son_are_told_apart_by_their_national_numbers() {
    if !e2e_enabled() {
        return;
    }
    for face in FACES {
        for other in [TWIN, SON] {
            let mut sent = asking(face, FATHER, other).await;
            another(&sent, &asked(&sent, 1).await).await;
            sent.refused(other).await;
            let left = questions(&sent).await;
            assert_eq!(1, left.len(), "{face:?}: nobody is asked again");
            assert_eq!(0, left[0].4, "{face:?}: nothing waits");
            sent.taken(FATHER.family("Verschuur"), &[]).await;
            sent.has(FATHER.family("Verschuur"), 1).await;
        }
    }
}

#[tokio::test]
async fn after_another_patient_a_son_does_not_come_in_without_his_national_number() {
    if !e2e_enabled() {
        return;
    }
    for face in FACES {
        let mut sent = asking(face, FATHER, SON).await;
        another(&sent, &asked(&sent, 1).await).await;
        sent.refused(FATHER.born("1981-07-09")).await;
        sent.refused(FATHER.national(2)).await;
        sent.has(FATHER, 1).await;
        sent.taken(FATHER.born("1950-01-20"), &[]).await;
    }
}

#[tokio::test]
async fn one_patient_with_another_national_number_is_written_and_undone() {
    if !e2e_enabled() {
        return;
    }
    for face in FACES {
        let mut sent = asking(face, FATHER, SON).await;
        let answer = asked(&sent, 1).await;
        let answered = one(&sent, &answer).await;
        assert_eq!(StatusCode::OK, answered.status, "{}", answered.body);
        sent.has(SON, 1).await;
        let undone = undo(&sent, answer.question).await;
        assert_eq!(StatusCode::OK, undone.status, "{}", undone.body);
        sent.has(FATHER, 1).await;
        sent.refused(SON).await;
        assert_eq!(1, questions(&sent).await.len(), "{face:?}");
    }
}

#[tokio::test]
async fn a_third_child_under_the_number_has_a_question_of_their_own() {
    if !e2e_enabled() {
        return;
    }
    for face in FACES {
        let mut sent = asking(face, FATHER, TWIN).await;
        sent.refused(FATHER.given("Noor").national(3)).await;
        let waiting: Vec<i64> = questions(&sent).await.iter().map(|one| one.4).collect();
        assert_eq!(vec![1, 1], waiting, "{face:?}");
    }
}

#[tokio::test]
async fn a_national_number_put_right_with_a_name_waits_and_each_by_itself_does_not() {
    if !e2e_enabled() {
        return;
    }
    for face in FACES {
        let held = MIRA.given("Myra").local().national(1);
        let right = MIRA.local().national(2);
        let mut sent = asking(face, held, right).await;
        sent.taken(held.national(2), &[]).await;
        sent.taken(right, &["name"]).await;
        sent.has(right, 1).await;
        assert!(
            questions(&sent).await.is_empty(),
            "{face:?}: it is answered"
        );
    }
}

#[tokio::test]
async fn a_national_number_and_a_birth_date_put_right_one_by_one_answer_the_question() {
    if !e2e_enabled() {
        return;
    }
    for face in FACES {
        let mut sent = asking(face, FATHER, SON).await;
        sent.taken(FATHER.national(2), &[]).await;
        assert_eq!(1, questions(&sent).await.len(), "{face:?}: not yet");
        sent.taken(SON, &["birth date"]).await;
        sent.has(SON, 1).await;
        assert!(questions(&sent).await.is_empty(), "{face:?}");
    }
}

#[tokio::test]
async fn a_change_of_a_patient_with_a_national_number_is_no_question() {
    if !e2e_enabled() {
        return;
    }
    let mira = MIRA.local();
    let known = mira.national(1);
    let now = mira.national(2);
    nothing_asked(&[
        ("a marriage", known, known.family("Verschuur")),
        ("a number put right", known, now),
        ("both at once", known, now.family("Verschuur")),
        (
            "a second name and the number",
            known,
            now.given("Mira^Johanna"),
        ),
        ("a name spelled right", known, known.given("Myra")),
        ("a date put right", known, known.born("1950-01-03")),
    ])
    .await;
}

#[tokio::test]
async fn a_first_national_number_or_none_is_no_question() {
    if !e2e_enabled() {
        return;
    }
    let mira = MIRA.local();
    let known = mira.national(1);
    let newborn = mira.given("Baby girl").born("2026-10-20").named("temp");
    let noor = newborn.given("Noor").named("official").national(1);
    nothing_asked(&[
        ("a first number and another name", mira, known.given("Myra")),
        ("no number and another name", known, mira.given("Myra")),
        ("no number and another date", known, mira.born("1950-01-03")),
        ("a newborn named with a first number", newborn, noor),
    ])
    .await;
}

#[tokio::test]
async fn an_initial_of_the_first_patient_is_not_refused_as_the_other_one() {
    if !e2e_enabled() {
        return;
    }
    for face in FACES {
        let son = SON.given("P.");
        let mut sent = asking(face, FATHER, son).await;
        another(&sent, &asked(&sent, 1).await).await;
        sent.taken(FATHER.given("P."), &["name"]).await;
        sent.taken(FATHER, &["name"]).await;
        sent.refused(son).await;
        sent.taken(FATHER.given("P.").died(), &["name"]).await;
    }
}

#[tokio::test]
async fn a_twin_without_his_national_number_does_not_end_the_question() {
    if !e2e_enabled() {
        return;
    }
    let nameless = MIRA.given("Gijs").sex("male").local();
    for face in FACES {
        let mut sent = asking(face, FATHER, TWIN).await;
        sent.refused(nameless).await;
        sent.refused(nameless).await;
        // The one message with the number stays beside the last one without it.
        asked(&sent, 2).await;
        sent.taken(TWIN.national(1), &["name"]).await;
        sent.has(TWIN.national(1), 1).await;
        assert!(
            questions(&sent).await.is_empty(),
            "{face:?}: the source answered with the number held"
        );
    }
}

#[tokio::test]
async fn a_number_left_out_since_still_tells_a_twin_apart() {
    if !e2e_enabled() {
        return;
    }
    let unnumbered = MIRA.given("Pieter").sex("male").local();
    for face in FACES {
        let mut sent = Sent::start(face).await;
        sent.taken(FATHER, &[]).await;
        sent.taken(unnumbered, &[]).await;
        sent.refused(TWIN).await;
        sent.taken(FATHER.born("1950-01-20"), &[]).await;
        sent.taken(unnumbered, &[]).await;
        sent.refused(unnumbered.national(2).died()).await;
        sent.has(unnumbered, 1).await;
    }
}

#[tokio::test]
async fn the_number_of_a_patient_before_a_removal_or_an_undo_is_not_the_next_one_s() {
    if !e2e_enabled() {
        return;
    }
    let (first, second) = (MIRA.local(), ILSE.local());
    for face in FACES {
        let mut sent = Sent::start(face).await;
        sent.taken(first.national(1), &[]).await;
        sent.remove(first).await;
        sent.taken(second, &[]).await;
        sent.taken(second.given("Else").national(2), &["name"])
            .await;
        assert!(questions(&sent).await.is_empty(), "{face:?}: a removal");

        let mut sent = asking(face, first, second.national(2)).await;
        let answer = asked(&sent, 1).await;
        let answered = one(&sent, &answer).await;
        assert_eq!(StatusCode::OK, answered.status, "{}", answered.body);
        let undone = undo(&sent, answer.question).await;
        assert_eq!(StatusCode::OK, undone.status, "{}", undone.body);
        sent.taken(first.born("1950-01-03").national(1), &[]).await;
        sent.has(first.born("1950-01-03"), 1).await;
    }
}
