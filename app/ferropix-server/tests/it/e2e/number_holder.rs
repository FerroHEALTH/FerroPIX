// SPDX-FileCopyrightText: Cadasto B.V.
// SPDX-License-Identifier: BUSL-1.1

//! Whose a number with a past is when a message says little of it (#1430, #1431, #1435), over
//! ITI-104 and ITI-8, behind `FERROPIX_E2E`. Every name, date and number is synthetic.

use ferropix_testkit::containers::e2e_enabled;

use super::fed_message::{AHEAD, FACES, Face, ILSE, MIRA, OVER, Sent};
use super::hl7v2::{bsn_cx, code};
use super::one_number::{accepted, message};

#[tokio::test]
async fn a_former_name_without_a_full_birth_date_is_not_put_on_the_patient_who_has_the_number() {
    if !e2e_enabled() {
        return;
    }
    let first = ("2020-02-01", "");
    let next = MIRA.given("Ilse");
    for face in FACES {
        let mut sent = Sent::start(face).await;
        sent.taken(MIRA, &[]).await;
        sent.remove(MIRA).await;
        sent.taken(next.on(first), &[]).await;
        sent.has(next, 2).await;
        // The one before her, late, by the first day that is the next one's.
        sent.refused(MIRA.born("1950").on(first)).await;
        sent.has(next, 2).await;
        // She herself, by her name and the year of birth alone.
        assert!(
            sent.send(next.born("1950").on(first)).await.is_some(),
            "{face:?}: the patient who has the number is taken"
        );
    }
}

#[tokio::test]
async fn a_last_day_alone_of_a_former_patient_says_nothing_of_who_agrees_with_nobody() {
    if !e2e_enabled() {
        return;
    }
    let next = ILSE.given("Mira");
    for face in FACES {
        let mut sent = Sent::start(face).await;
        sent.taken(MIRA.on(AHEAD), &[]).await;
        sent.new_year().await;
        sent.taken(next.on(("2021-01-01", "")), &["number"]).await;
        let held = sent.held().await;
        sent.refused(next.family("Smit").on(OVER)).await;
        assert_eq!(held, sent.held().await, "{face:?}: neither record changes");
        // The former patient is still told by it.
        sent.taken(MIRA.on(OVER), &["number"]).await;
        sent.has(next, 2).await;
    }
}

#[tokio::test]
async fn a_last_day_two_patients_have_is_of_the_present_one_who_alone_agrees() {
    if !e2e_enabled() {
        return;
    }
    let next = ILSE.given("Mira");
    for face in FACES {
        let mut sent = Sent::start(face).await;
        sent.taken(MIRA.on(AHEAD), &[]).await;
        sent.clock("3000-01-02T00:30:00Z").await;
        sent.taken(next, &["number"]).await;
        sent.taken(next.on(AHEAD), &[]).await;
        sent.new_year().await;
        assert!(
            sent.send(next.on(OVER)).await.is_some(),
            "{face:?}: she is sent unchanged"
        );
        sent.has(next, 2).await;
    }
}

#[tokio::test]
async fn a_last_day_two_patients_have_is_of_nobody_when_the_former_one_was_sent_alike() {
    if !e2e_enabled() {
        return;
    }
    let next = ILSE.given("Mira");
    for face in FACES {
        let mut sent = Sent::start(face).await;
        // The former patient was first sent as the next one is.
        sent.taken(next.on(AHEAD), &[]).await;
        assert!(sent.send(MIRA.on(AHEAD)).await.is_some(), "{face:?}");
        sent.clock("3000-01-02T00:30:00Z").await;
        sent.taken(next, &["number"]).await;
        sent.refused(next.on(AHEAD)).await;
        sent.has(next, 2).await;
    }
}

#[tokio::test]
async fn in_iti_8_a_merge_into_a_number_with_a_past_needs_two_who_agree() {
    if !e2e_enabled() {
        return;
    }
    let open = ("2015-03-01", "");
    let others = [
        (("Mira", "1950-01-02"), true),
        (("Ilse", "1950-11-30"), false),
    ];
    for (removed, (who, agree)) in [true, false]
        .into_iter()
        .flat_map(|past| others.map(|one| (past, one)))
    {
        let mut sent = Sent::start(Face::V2).await;
        sent.taken(MIRA.on(open), &[]).await;
        if removed {
            sent.remove(MIRA).await;
        } else {
            let ended = MIRA.on((open.0, "2020-12-31"));
            assert!(sent.send(ended).await.is_some(), "the last day is taken");
        }
        assert!(
            sent.send(MIRA.on(open)).await.is_some(),
            "she is sent again"
        );
        let other = message(("A01", "M-1", "20261001110000"), &bsn_cx(1), who, "");
        accepted(&sent.v2, &other).await;
        let before = sent.held().await;
        let merge = MIRA
            .adt("M-2")
            .replacen("ADT^A08^ADT_A01", "ADT^A40^ADT_A39", 1)
            .replacen("PV1|1|O\r", &format!("MRG|{}\rPV1|1|O\r", bsn_cx(1)), 1);
        let answer = sent.v2.send(&merge).await;
        if agree {
            assert_eq!("AA", code(&answer), "{answer}");
        } else {
            assert_eq!("AE", code(&answer), "{answer}");
            assert!(answer.contains("merge-unclear"), "{answer}");
            assert_eq!(before, sent.held().await, "nothing is merged");
        }
    }
}
