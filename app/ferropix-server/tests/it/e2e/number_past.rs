// SPDX-FileCopyrightText: Cadasto B.V.
// SPDX-License-Identifier: BUSL-1.1

//! Whose a message is that changes who the patient under a number is, and what a number
//! with a past asks of it, behind `FERROPIX_E2E`: each order of messages over ITI-104 and
//! over ITI-8 (#1414, #1416, #1418, #1419, #1427). No specification governs this: our own
//! design. Every name, date and identifier is synthetic.

use ferropix_testkit::containers::e2e_enabled;

use super::decisions::{body, candidate, decide, queue};
use super::fed_message::{AHEAD, FACES, Face, ILSE, MIRA, Message, OVER, Sent};
use super::leak::without_ids;

#[tokio::test]
async fn another_given_name_with_another_birth_date_of_one_year_is_another_patient() {
    if !e2e_enabled() {
        return;
    }
    for face in FACES {
        let mut sent = Sent::start(face).await;
        sent.taken(MIRA, &[]).await;
        sent.refused(ILSE).await;
        sent.refused(ILSE.born("1950-11")).await;
        sent.refused(ILSE.born("1950-01-03")).await;
        sent.has(MIRA, 1).await;
        // Each to the precision both state.
        sent.taken(MIRA.born("1950-01"), &[]).await;
        sent.refused(ILSE.born("1950-11-30")).await;
        sent.refused(ILSE.born("1950-11")).await;
        sent.taken(MIRA.given("Milou").born("1950-01-20"), &["name"])
            .await;
    }
}

#[tokio::test]
async fn one_correction_at_a_time_is_taken_as_before() {
    if !e2e_enabled() {
        return;
    }
    for face in FACES {
        let mut sent = Sent::start(face).await;
        sent.taken(MIRA, &[]).await;
        sent.taken(MIRA.born("1950-01-20"), &[]).await;
        sent.taken(MIRA, &[]).await;
        sent.taken(MIRA.given("Mirabel"), &["name"]).await;
        sent.taken(MIRA, &["name"]).await;
        sent.taken(MIRA.born("1959-01-02"), &["birth date"]).await;
        sent.taken(MIRA, &["birth date"]).await;
        sent.taken(MIRA.family("Verschuur"), &[]).await;
        sent.has(MIRA.family("Verschuur"), 1).await;
    }
}

#[tokio::test]
async fn another_family_name_with_another_birth_date_is_stored_and_told() {
    if !e2e_enabled() {
        return;
    }
    for face in FACES {
        let mut sent = Sent::start(face).await;
        sent.taken(MIRA, &[]).await;
        let other = MIRA.family("Verschuur").born("1950-11-30");
        sent.taken(other, &["name", "birth date"]).await;
        sent.has(other, 1).await;
        let described = sent.described().await;
        let [one] = described.as_slice() else {
            panic!("{face:?}: one record says so: {described:?}");
        };
        assert!(
            one.starts_with("family name and birth date of Patient/"),
            "{face:?}: {one}"
        );
        let said = without_ids(one);
        for value in ["Verschuur", "Zandvliet", "1950"] {
            assert!(!said.contains(value), "{face:?}: no value is recorded");
        }
    }
}

#[tokio::test]
async fn a_message_from_before_a_correction_is_not_written_over_who_began_on_one_day() {
    if !e2e_enabled() {
        return;
    }
    let first = ("2020-02-01", "");
    for face in FACES {
        let mut sent = Sent::start(face).await;
        // Her birth date was corrected, and then she was found to be the wrong person.
        sent.taken(MIRA.on(first), &[]).await;
        sent.taken(MIRA.born("1950-01-20").on(first), &[]).await;
        sent.remove(MIRA).await;
        sent.taken(ILSE.given("Mira").on(first), &[]).await;
        sent.refused(MIRA.on(first)).await;
        sent.has(ILSE.given("Mira"), 2).await;
        // She who has it now is corrected with her first day.
        let corrected = ILSE.given("Mira").born("1950-11-13").on(first);
        sent.taken(corrected, &[]).await;
        sent.has(corrected, 2).await;
    }
}

#[tokio::test]
async fn the_next_patient_is_not_written_over_a_second_record_of_the_former_one() {
    if !e2e_enabled() {
        return;
    }
    for face in FACES {
        for joined in [false, true] {
            let mut sent = Sent::start(face).await;
            sent.taken(MIRA.on(("2019-01-01", "2020-01-31")), &["number"])
                .await;
            let married = MIRA.family("Hoekstra");
            sent.taken(married, &["number"]).await;
            sent.has(married, 2).await;
            if joined {
                let waiting = queue(&sent.v2.pix, "").await;
                let pair = candidate(&sent.v2.pix, &waiting.rows[0].id).await;
                let link = body("link", &pair, "");
                let answer = decide(&sent.v2.pix, &pair.id, &link).await;
                assert!(answer.status.is_success(), "{}", answer.body);
            }
            let next = ILSE.given("Mira").on(("2020-02-01", ""));
            sent.refused(next).await;
            // What the refusal says: the one who has it now, unchanged with the first day,
            // and then the change.
            let known = married.on(("2020-02-01", ""));
            sent.taken(known, &[]).await;
            sent.taken(known.family("Verschuur"), &[]).await;
            // The next patient, once the last day of the one before was sent.
            let over = known.family("Verschuur").on(("2020-02-01", "2021-01-31"));
            sent.taken(over, &["number"]).await;
            let next = next.on(("2021-02-01", ""));
            sent.taken(next, &["number"]).await;
            sent.has(next, 3).await;
        }
    }
}

#[tokio::test]
async fn a_late_message_after_a_removal_does_not_open_the_number_to_the_next_patient() {
    if !e2e_enabled() {
        return;
    }
    for face in FACES {
        let mut sent = Sent::start(face).await;
        sent.taken(MIRA, &[]).await;
        sent.remove(MIRA).await;
        sent.taken(MIRA, &[]).await;
        let next = ILSE.given("Mira");
        sent.refused(next).await;
        sent.refused(next.on(("2020-02-01", ""))).await;
        sent.has(MIRA, 1).await;
        // She was sent again rightly: unchanged with the first day, then the change.
        let first = ("2019-01-01", "");
        sent.taken(MIRA.on(first), &[]).await;
        sent.taken(MIRA.family("Verschuur").on(first), &[]).await;
        // Or she is removed again, and the next patient has a record of their own.
        sent.remove(MIRA).await;
        sent.taken(next, &[]).await;
        sent.has(next, 2).await;
    }
}

#[tokio::test]
async fn an_ordinary_hospital_has_no_message_refused() {
    if !e2e_enabled() {
        return;
    }
    let unnamed = MIRA.given("Baby girl").born("2026-10-20");
    for face in FACES {
        for days in [("", ""), ("2020-02-01", "")] {
            // One birth date is corrected, and the message comes twice.
            let mut sent = Sent::start(face).await;
            let mistyped = MIRA.born("1950-02-01").on(days);
            sent.taken(mistyped, &[]).await;
            sent.taken(mistyped, &[]).await;
            let right = MIRA.on(days);
            sent.taken(right, &[]).await;
            sent.taken(right, &[]).await;
            // She marries, and a message from before it comes late and is sent again.
            let married = right.family("Verschuur");
            sent.taken(married, &[]).await;
            sent.taken(right, &[]).await;
            sent.taken(married, &[]).await;
            sent.has(married, 1).await;
            // A backlog comes out of order: the oldest message last but two.
            sent.taken(mistyped, &["name", "birth date"]).await;
            sent.taken(right, &[]).await;
            sent.taken(married, &[]).await;
            sent.has(married, 1).await;

            // A newborn gets a name, then the family name of the father.
            let mut sent = Sent::start(face).await;
            let unnamed = unnamed.on(days);
            sent.taken(unnamed, &[]).await;
            sent.taken(unnamed.given("Mirabel"), &["name"]).await;
            let named = unnamed.given("Mirabel").family("Verschuur");
            sent.taken(named, &[]).await;
            sent.taken(named, &[]).await;
            sent.has(named, 1).await;
        }
    }
}

#[tokio::test]
async fn a_name_given_for_want_of_one_is_no_given_name() {
    if !e2e_enabled() {
        return;
    }
    for face in FACES {
        for named in ["temp", "anonymous"] {
            let mut sent = Sent::start(face).await;
            let unnamed = MIRA.given("Baby girl").born("2026-10-20").named(named);
            sent.taken(unnamed, &[]).await;
            // She gets her name, and her birth date is put right by the same message.
            let mirabel = MIRA.given("Mirabel").born("2026-10-19");
            sent.taken(mirabel, &["name", "birth date"]).await;
            sent.has(mirabel, 1).await;
            // That the name is gone again is no proof that it is she.
            sent.refused(unnamed).await;
            sent.has(mirabel, 1).await;
            sent.taken(unnamed.born("2026-10-19"), &["name"]).await;
            // Her name alone is told as well.
            sent.taken(mirabel, &["name"]).await;
            // One who had a name of their own is another patient, as before.
            sent.refused(ILSE.born("2026-10-20")).await;
        }
    }
}

#[tokio::test]
async fn a_nameless_patient_is_not_written_over_by_anybody() {
    if !e2e_enabled() {
        return;
    }
    for face in FACES {
        for named in ["temp", "anonymous"] {
            let mut sent = Sent::start(face).await;
            let unnamed = MIRA.given("Baby girl").born("2026-10-20").named(named);
            sent.taken(unnamed, &[]).await;
            // An adult, a child born eight days before, and a boy of the day before.
            sent.refused(ILSE).await;
            sent.refused(ILSE.born("2026-10-12")).await;
            sent.refused(ILSE.given("Milan").born("2026-10-19").sex("male"))
                .await;
            sent.refused(MIRA.given("Mirabel").born("2025")).await;
            sent.has(unnamed, 1).await;
            // A child born seven days before can be she, and her Source is told.
            let mirabel = MIRA.given("Mirabel").born("2026-10-13");
            sent.taken(mirabel, &["name", "birth date"]).await;
            sent.has(mirabel, 1).await;
        }
    }
}

#[tokio::test]
async fn a_name_in_place_of_a_stand_in_is_told_and_audited() {
    if !e2e_enabled() {
        return;
    }
    for face in FACES {
        for named in ["temp", "anonymous"] {
            let mut sent = Sent::start(face).await;
            let unnamed = MIRA.given("Baby girl").born("2026-10-20").named(named);
            sent.taken(unnamed, &[]).await;
            // Another child of the ward, born on one day, looks the same.
            let child = ILSE.born("2026-10-20");
            sent.taken(child, &["name"]).await;
            sent.has(child, 1).await;
            let described = sent.described().await;
            let [one] = described.as_slice() else {
                panic!("{face:?}: one record says so: {described:?}");
            };
            assert!(one.starts_with("given name of Patient/"), "{face:?}: {one}");
            let said = without_ids(one);
            for value in ["Baby", "Ilse", "2026"] {
                assert!(!said.contains(value), "{face:?}: no value is recorded");
            }
        }
    }
}

#[tokio::test]
async fn a_last_day_alone_is_no_proof_of_the_patient() {
    if !e2e_enabled() {
        return;
    }
    let last = ("", "2999-12-31");
    for face in FACES {
        // The number passed on, and the insurer states one last day for all its patients.
        let mut sent = Sent::start(face).await;
        sent.taken(MIRA.on(("", "2020-01-31")), &["number"]).await;
        let present = ILSE.on(last);
        sent.taken(present, &["number"]).await;
        sent.has(present, 2).await;
        sent.refused(ILSE.given("Milou").on(last)).await;
        sent.refused(MIRA.given("Ilse").on(last)).await;
        sent.has(present, 2).await;
        // Her first day makes it hers.
        let days = ("2020-02-01", "2999-12-31");
        sent.taken(ILSE.on(days), &[]).await;
        sent.taken(ILSE.given("Milou").on(days), &["name"]).await;
        sent.has(ILSE.given("Milou"), 2).await;

        // The number was removed once.
        let mut sent = Sent::start(face).await;
        sent.taken(MIRA.on(last), &[]).await;
        sent.remove(MIRA).await;
        sent.taken(MIRA.on(last), &[]).await;
        sent.refused(ILSE.given("Mira").on(last)).await;
        sent.refused(MIRA.family("Verschuur").on(last)).await;
        sent.has(MIRA, 1).await;
    }
}

#[tokio::test]
async fn the_refusal_of_another_patient_leads_each_sender_to_a_right_record() {
    if !e2e_enabled() {
        return;
    }
    for face in FACES {
        // The same patient: the new name with the birth date as it was, then both.
        let mut sent = Sent::start(face).await;
        let unnamed = MIRA.given("Baby girl").born("2026-10-20");
        sent.taken(unnamed, &[]).await;
        let mirabel = MIRA.given("Mirabel").born("2026-10-19");
        sent.refused(mirabel).await;
        sent.taken(mirabel.born("2026-10-20"), &["name"]).await;
        sent.taken(mirabel, &[]).await;
        sent.has(mirabel, 1).await;
        // The number passed on: the one who has it, unchanged with the last day, then the next.
        let mut sent = Sent::start(face).await;
        sent.taken(MIRA, &[]).await;
        sent.refused(ILSE).await;
        sent.taken(MIRA.on(("", "2020-01-31")), &["number"]).await;
        sent.taken(ILSE, &["number"]).await;
        sent.has(ILSE, 2).await;
    }
}

#[tokio::test]
async fn the_refusal_that_asks_whose_it_is_leads_the_next_patient_to_a_record_of_their_own() {
    if !e2e_enabled() {
        return;
    }
    let next = ILSE.given("Mira");
    for face in FACES {
        for days in [("", ""), ("2021-02-01", "")] {
            // The number was removed once.
            let mut sent = Sent::start(face).await;
            sent.taken(MIRA, &[]).await;
            sent.remove(MIRA).await;
            sent.taken(MIRA, &[]).await;
            sent.refused(next.on(days)).await;
            sent.taken(MIRA.on(("", "2021-01-31")), &["number"]).await;
            sent.taken(next.on(days), &["number"]).await;
            sent.has(next, 2).await;
            // It passed on before.
            let mut sent = Sent::start(face).await;
            let first = MIRA.given("Nora").born("2001-05-06");
            sent.taken(first.on(("2019-01-01", "2020-01-31")), &["number"])
                .await;
            sent.taken(MIRA, &["number"]).await;
            sent.refused(next.on(days)).await;
            sent.taken(MIRA.on(("", "2021-01-31")), &["number"]).await;
            sent.taken(next.on(days), &["number"]).await;
            sent.has(next, 3).await;
        }
    }
}

#[tokio::test]
async fn another_birth_date_of_a_patient_who_stays_nameless_is_told() {
    if !e2e_enabled() {
        return;
    }
    for face in FACES {
        let mut sent = Sent::start(face).await;
        let unnamed = MIRA.given("Baby girl").born("2026-10-20").named("temp");
        sent.taken(unnamed, &[]).await;
        // Two children of one ward are both "Baby girl", so the date alone tells them apart.
        let other = unnamed.born("2026-10-22");
        sent.taken(other, &["birth date"]).await;
        sent.taken(other, &[]).await;
        sent.has(other, 1).await;
    }
}

/// A patient whose number has one last day, a message that states it again, and the fields its
/// Source is warned at.
type SentOn = (Message, Message, &'static [&'static str]);

/// The changes of the only patient of a number, and a message that changes nothing.
fn sent_on() -> [SentOn; 6] {
    let baby = MIRA.given("Baby girl").born("2026-10-20");
    let year = MIRA.born("1950");
    let nameless = baby.named("temp");
    [
        (MIRA, MIRA.family("Verschuur"), &[]),
        (MIRA, MIRA.born("1950-02-01"), &[]),
        (baby, baby.given("Mirabel"), &["name"]),
        (
            nameless,
            nameless.given("Mirabel").named("").born("2026-10-19"),
            &["name", "birth date"],
        ),
        (year, year, &[]),
        (year, MIRA, &[]),
    ]
}

/// Holds that each message over `face` stays with the patient in the hours in which the day ends
/// somewhere: the Source still states it.
async fn stays_while_the_day_ends(face: Face) {
    for (held, change, told) in sent_on() {
        let mut sent = Sent::start(face).await;
        sent.taken(held.on(AHEAD), &[]).await;
        sent.clock("2999-12-31T20:00:00Z").await;
        sent.taken(change.on(AHEAD), told).await;
        sent.has(change, 1).await;
    }
}

/// Holds that each message over `face` stays with the patient from the day after, and that the
/// Source is warned that the day is over.
async fn stays_after_the_day(face: Face) {
    for (held, change, told) in sent_on() {
        let mut sent = Sent::start(face).await;
        sent.taken(held.on(AHEAD), &[]).await;
        sent.new_year().await;
        let told: Vec<_> = told.iter().copied().chain(["number"]).collect();
        sent.taken(change.on(OVER), &told).await;
        sent.has(change, 1).await;
    }
}

#[tokio::test]
async fn the_last_day_of_a_number_is_of_its_only_patient_while_it_ends() {
    if e2e_enabled() {
        stays_while_the_day_ends(Face::Fhir).await;
    }
}

#[tokio::test]
async fn in_iti_8_the_last_day_of_a_number_is_of_its_only_patient_while_it_ends() {
    if e2e_enabled() {
        stays_while_the_day_ends(Face::V2).await;
    }
}

#[tokio::test]
async fn a_last_day_that_is_over_is_still_of_the_only_patient_of_the_number() {
    if e2e_enabled() {
        stays_after_the_day(Face::Fhir).await;
    }
}

#[tokio::test]
async fn in_iti_8_a_last_day_that_is_over_is_still_of_the_only_patient_of_the_number() {
    if e2e_enabled() {
        stays_after_the_day(Face::V2).await;
    }
}

#[tokio::test]
async fn a_last_day_that_is_over_is_not_of_a_mistyped_number() {
    if !e2e_enabled() {
        return;
    }
    for face in FACES {
        let mut sent = Sent::start(face).await;
        sent.taken(MIRA.on(AHEAD), &[]).await;
        sent.new_year().await;
        sent.refused(ILSE.on(OVER)).await;
        sent.has(MIRA, 1).await;
    }
}

#[tokio::test]
async fn a_last_day_that_is_over_is_no_proof_under_a_number_with_a_past() {
    if !e2e_enabled() {
        return;
    }
    for face in FACES {
        for removed in [false, true] {
            let mut sent = Sent::start(face).await;
            if removed {
                sent.taken(MIRA, &[]).await;
                sent.remove(MIRA).await;
                sent.taken(MIRA.on(AHEAD), &[]).await;
            } else {
                let first = ILSE.on(("2019-01-01", "2020-01-31"));
                sent.taken(first, &["number"]).await;
                sent.taken(MIRA.on(AHEAD), &["number"]).await;
            }
            let before = if removed { 1 } else { 2 };
            sent.has(MIRA, before).await;
            sent.new_year().await;
            // It begins a patient of its own, and writes over nobody.
            let married = MIRA.family("Smit");
            sent.taken(married.on(OVER), &["number"]).await;
            sent.has(married, before + 1).await;
        }
    }
}

#[tokio::test]
async fn a_last_day_two_patients_were_stored_with_is_of_neither() {
    if !e2e_enabled() {
        return;
    }
    // They share a given name, so nothing else keeps the one from the other's record.
    let next = ILSE.given("Mira");
    for face in FACES {
        let mut sent = Sent::start(face).await;
        sent.taken(MIRA.on(AHEAD), &[]).await;
        sent.clock("3000-01-02T00:30:00Z").await;
        sent.taken(next, &["number"]).await;
        sent.taken(next.on(AHEAD), &[]).await;
        sent.has(next, 2).await;
        sent.new_year().await;
        // Her marriage and her corrected birth date are not the former patient's.
        sent.refused(next.family("Smit").on(OVER)).await;
        sent.refused(next.born("1950-11-29").on(OVER)).await;
        sent.has(next, 2).await;
        // The former patient, unchanged, is still told from her.
        sent.taken(MIRA.on(OVER), &["number"]).await;
        sent.has(next, 2).await;
    }
}

#[tokio::test]
async fn the_name_of_a_nameless_child_comes_with_a_birth_date_of_the_same_week() {
    if !e2e_enabled() {
        return;
    }
    for face in FACES {
        for named in ["temp", "anonymous"] {
            // Across New Year too.
            let mut sent = Sent::start(face).await;
            let unnamed = MIRA.given("Baby girl").born("2026-01-03").named(named);
            sent.taken(unnamed, &[]).await;
            let mirabel = MIRA.given("Mirabel").born("2025-12-27");
            // Eight days before is another child, and so is a boy of any day.
            sent.refused(mirabel.born("2025-12-26")).await;
            sent.refused(mirabel.sex("male")).await;
            sent.refused(mirabel.born("2026-01-03").sex("male")).await;
            sent.taken(mirabel, &["name", "birth date"]).await;
            sent.has(mirabel, 1).await;

            // The sex was mistyped: the name with the rest as it was, then the rest.
            let mut sent = Sent::start(face).await;
            let unnamed = unnamed.sex("male");
            sent.taken(unnamed, &[]).await;
            sent.refused(mirabel).await;
            sent.taken(mirabel.born("2026-01-03").sex("male"), &["name"])
                .await;
            sent.taken(mirabel, &["birth date"]).await;
            sent.has(mirabel, 1).await;
        }
    }
}
