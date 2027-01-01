// SPDX-FileCopyrightText: Cadasto B.V.
// SPDX-License-Identifier: BUSL-1.1

//! Whose a number with a past is when a message says little of it (#1431, #1435), over
//! ITI-104 and ITI-8, behind `FERROPIX_E2E`. Every name, date and number is synthetic.

use ferropix_testkit::containers::e2e_enabled;

use super::fed_message::{AHEAD, FACES, ILSE, MIRA, OVER, Sent};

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
