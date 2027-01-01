// SPDX-FileCopyrightText: Cadasto B.V.
// SPDX-License-Identifier: BUSL-1.1

//! A patient of whom no given name or no full birth date is known, under a number that was
//! removed once or that another patient had (#1417, #1433), behind `FERROPIX_E2E`. No
//! specification governs this: our own design. Every name, date and identifier is synthetic.

use ferropix_testkit::containers::e2e_enabled;

use super::fed_message::{FACES, ILSE, MIRA, Message, Sent};

/// A first day of the number, and a period of it that is over.
const SINCE: (&str, &str) = ("2021-01-01", "");
const OVER: (&str, &str) = ("2010-01-01", "2020-01-31");

/// Mira without a full birth date, and without a given name.
const LITTLE: [Message; 2] = [MIRA.born("1950"), MIRA.given("")];

/// A child born lately who has no name yet.
const CHILD: Message = MIRA.given("").born("2026-12-20");

/// Sends `message`, which is taken.
async fn applied(sent: &mut Sent, message: Message) {
    assert!(sent.send(message).await.is_some(), "{message:?}");
}

#[tokio::test]
async fn a_patient_of_whom_little_is_known_gets_the_record_back_after_a_removal() {
    if !e2e_enabled() {
        return;
    }
    for face in FACES {
        for who in LITTLE {
            let mut sent = Sent::start(face).await;
            applied(&mut sent, who).await;
            sent.remove(who).await;
            applied(&mut sent, who).await;
            applied(&mut sent, who).await;
            sent.has(who, 1).await;
            // Whoever differs in one thing is not taken for them.
            for other in [
                who.family("Verschuur"),
                who.born("1951"),
                who.sex("male"),
                MIRA,
            ] {
                sent.refused(other).await;
            }
        }
    }
}

#[tokio::test]
async fn a_patient_of_whom_little_is_known_sets_the_first_day_and_is_then_corrected() {
    if !e2e_enabled() {
        return;
    }
    for face in FACES {
        for who in LITTLE {
            let mut sent = Sent::start(face).await;
            applied(&mut sent, ILSE.on(OVER)).await;
            applied(&mut sent, who).await;
            // The patient unchanged, and then the change with the same first day.
            applied(&mut sent, who.on(SINCE)).await;
            applied(&mut sent, who.family("Proefsma").on(SINCE)).await;
            sent.has(who.family("Proefsma"), 2).await;
        }
    }
}

#[tokio::test]
async fn a_message_that_says_little_and_fits_a_former_holder_sets_no_first_day() {
    if !e2e_enabled() {
        return;
    }
    for face in FACES {
        // The twin who had the number has a name, or has none either.
        for twin in [CHILD.given("Mira"), CHILD] {
            let mut sent = Sent::start(face).await;
            applied(&mut sent, twin.on(OVER)).await;
            applied(&mut sent, CHILD).await;
            sent.has(CHILD, 2).await;
            sent.refused(CHILD.on(SINCE)).await;
            sent.refused(CHILD).await;
        }
        // A brother is not the sister who had it.
        let mut sent = Sent::start(face).await;
        applied(&mut sent, CHILD.on(OVER)).await;
        applied(&mut sent, CHILD.sex("male")).await;
        applied(&mut sent, CHILD.sex("male").on(SINCE)).await;
    }
}

#[tokio::test]
async fn a_nameless_child_is_not_given_the_record_of_a_twin_that_was_removed() {
    if !e2e_enabled() {
        return;
    }
    for face in FACES {
        let mut sent = Sent::start(face).await;
        applied(&mut sent, CHILD).await;
        sent.remove(CHILD).await;
        applied(&mut sent, CHILD).await;
        sent.has(CHILD, 2).await;
        sent.refused(CHILD.on(SINCE)).await;
    }
}

#[tokio::test]
async fn a_message_that_says_little_is_nobodys_while_a_question_waits() {
    if !e2e_enabled() {
        return;
    }
    for face in FACES {
        let mut sent = Sent::start(face).await;
        let since = (OVER.0, "");
        applied(&mut sent, CHILD.given("Mira").on(OVER)).await;
        // The last day is taken back by a message that does not say that it is the later one.
        applied(&mut sent, CHILD.given("Mira").on(since)).await;
        // The name was of her twin, so it is taken back as well.
        applied(&mut sent, CHILD.on(since)).await;
        applied(&mut sent, CHILD).await;
        sent.refused(CHILD.given("Nora")).await;
        sent.refused(CHILD).await;
    }
}
