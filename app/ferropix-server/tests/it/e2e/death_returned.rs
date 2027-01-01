// SPDX-FileCopyrightText: Cadasto B.V.
// SPDX-License-Identifier: BUSL-1.1

//! The death of a patient whose number was removed and is sent again (#1518), over ITI-104 and
//! ITI-8, behind `FERROPIX_E2E`. No specification governs this: our own design. Every name, date
//! and number is synthetic.

use ferropix_testkit::containers::e2e_enabled;

use super::fed_message::{FACES, Face, ILSE, MIRA, Message, Sent};
use super::waiting_kept::dead;

/// A patient under a national number, under the hospital's own, and one without a full birth date
/// under the hospital's own.
const PATIENTS: [Message; 3] = [MIRA, MIRA.local(), MIRA.local().born("1950")];

/// A server that was sent that `who` died, and then the removal of their number.
async fn removed(face: Face, who: Message) -> Sent {
    let mut sent = Sent::start(face).await;
    sent.taken(who.died(), &[]).await;
    assert!(dead(&sent).await, "{face:?}: {who:?}");
    sent.remove(who).await;
    sent
}

#[tokio::test]
async fn a_message_without_the_death_after_a_removal_keeps_it_and_says_so() {
    if !e2e_enabled() {
        return;
    }
    for face in FACES {
        for who in PATIENTS {
            let mut sent = removed(face, who).await;
            sent.taken(who, &["death"]).await;
            assert!(dead(&sent).await, "{face:?}: {who:?}");
            // An ITI-104 request states the whole patient, and an ITI-8 message what changed.
            let again: &[&str] = if face == Face::Fhir { &["death"] } else { &[] };
            sent.taken(who, again).await;
            assert!(dead(&sent).await, "{face:?}: {who:?}, again");
            // Their own word ends it: after that a request can leave the death out as before.
            sent.taken(who.died(), &[]).await;
            sent.taken(who, &[]).await;
            assert_eq!(face == Face::V2, dead(&sent).await, "{face:?}: {who:?}");
        }
    }
}

#[tokio::test]
async fn a_message_that_the_patient_lives_after_a_removal_is_believed() {
    if !e2e_enabled() {
        return;
    }
    for face in FACES {
        for who in PATIENTS {
            let mut sent = removed(face, who).await;
            sent.taken(who.lives(), &[]).await;
            assert!(!dead(&sent).await, "{face:?}: {who:?}, at once");
            let mut sent = removed(face, who).await;
            sent.taken(who, &["death"]).await;
            sent.taken(who.lives(), &[]).await;
            assert!(!dead(&sent).await, "{face:?}: {who:?}, later");
            sent.taken(who, &[]).await;
            assert!(!dead(&sent).await, "{face:?}: {who:?}, from then on");
        }
    }
}

#[tokio::test]
async fn another_patient_after_a_removal_has_no_death() {
    if !e2e_enabled() {
        return;
    }
    for face in FACES {
        let mut sent = removed(face, MIRA.local()).await;
        sent.taken(ILSE.local(), &[]).await;
        assert!(!dead(&sent).await, "{face:?}");
    }
}
