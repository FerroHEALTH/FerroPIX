// SPDX-FileCopyrightText: Cadasto B.V.
// SPDX-License-Identifier: BUSL-1.1

//! A death that a later message leaves out, also after a removal (#1518), over ITI-104 and ITI-8,
//! behind `FERROPIX_E2E`. A `Patient` without `deceased[x]` makes no statement on it (FHIR R4
//! Patient.deceased[x], Comments); the rest is our own design, no specification governs it. Every name, date
//! and number is synthetic.

use ferropix_testkit::containers::e2e_enabled;

use http::{Method, StatusCode};

use super::fed_message::{FACES, Face, ILSE, MIRA, Message, Sent};
use super::waiting_kept::dead;

/// A patient under a national number, under the hospital's own, and one without a full birth date
/// under the hospital's own.
const PATIENTS: [Message; 3] = [MIRA, MIRA.local(), MIRA.local().born("1950")];

/// Whether every answer a consumer gets says that `who` died: by the name over PDQm, and by the
/// number over PIXm, read by the id it answers.
async fn served_dead(sent: &Sent, who: Message) -> bool {
    let pix = sent.pix();
    let read = async |uri: &str| {
        let answer = pix
            .send(Method::GET, uri, Some(&pix.consumer()), &[], None)
            .await;
        assert_eq!(StatusCode::OK, answer.status, "{}", answer.body);
        answer.json()
    };
    let patient = who.patient();
    let family = patient["name"][0]["family"].as_str().expect("a name");
    let page = read(&format!("/fhir/Patient?family={family}")).await;
    let found = page["entry"].as_array().expect("entries");
    let mut all: Vec<_> = found.iter().map(|one| one["resource"].clone()).collect();
    let (system, value) = who.number();
    let answer = pix.pix_get(system, &value, &[]).await;
    assert_eq!(StatusCode::OK, answer.status, "{}", answer.body);
    let ids = answer.target_ids();
    assert!(
        !ids.is_empty() && !all.is_empty(),
        "{}: {page}",
        answer.body
    );
    for id in ids {
        let id = id.rsplit('/').next().expect("an id");
        all.push(read(&format!("/fhir/Patient/{id}")).await);
    }
    all.iter()
        .all(|one| one["deceasedBoolean"] == true || one["deceasedDateTime"].is_string())
}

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
            assert!(served_dead(&sent, who).await, "{face:?}: {who:?}");
            // An ITI-104 request states the whole patient, and an ITI-8 message what changed.
            let again: &[&str] = if face == Face::Fhir { &["death"] } else { &[] };
            sent.taken(who, again).await;
            assert!(dead(&sent).await, "{face:?}: {who:?}, again");
            // That the source says the death itself changes nothing of that.
            sent.taken(who.died(), &[]).await;
            sent.taken(who, again).await;
            assert!(dead(&sent).await, "{face:?}: {who:?}, after their own word");
        }
    }
}

#[tokio::test]
async fn a_request_without_the_death_keeps_it_until_one_says_that_they_live() {
    if !e2e_enabled() {
        return;
    }
    for who in PATIENTS {
        let mut sent = Sent::start(Face::Fhir).await;
        sent.taken(who.died(), &[]).await;
        for _again in 0..2 {
            sent.taken(who, &["death"]).await;
            assert!(dead(&sent).await, "{who:?}");
            assert!(served_dead(&sent, who).await, "{who:?}");
        }
        sent.taken(who.lives(), &[]).await;
        sent.taken(who, &[]).await;
        assert!(!dead(&sent).await, "{who:?}");
    }
}

#[tokio::test]
async fn a_wrong_death_is_taken_back_and_a_later_date_refines_one_known_only_as_true() {
    if !e2e_enabled() {
        return;
    }
    for who in PATIENTS {
        let mut sent = Sent::start(Face::Fhir).await;
        sent.taken(who, &[]).await;
        sent.taken(who.died(), &[]).await;
        sent.taken(who.lives(), &[]).await;
        assert!(!dead(&sent).await, "{who:?}: it was wrong");
        assert!(!served_dead(&sent, who).await, "{who:?}");

        sent.taken(who.died(), &[]).await;
        let (system, value) = who.number();
        let mut dated = who.patient();
        dated["deceasedDateTime"] = "2026-12-20".into();
        let dated = serde_json::from_value(dated).expect("a patient");
        let answer = sent.pix().feed(system, &value, &dated).await;
        assert!(answer.status.is_success(), "{}", answer.body);
        let stored: (Option<String>, bool) = sqlx::query_as(
            "SELECT v.demographics ->> 'deceasedDateTime', v.demographics ? 'deceasedBoolean'
             FROM pix.source_record r JOIN pix.source_record_version v
               ON v.record_id = r.id AND v.version = r.head_version",
        )
        .fetch_one(sent.store().pool())
        .await
        .expect("the record reads");
        assert_eq!((Some("2026-12-20".to_owned()), false), stored, "{who:?}");
        // What is left out after that keeps the date too.
        sent.taken(who, &["death"]).await;
        assert!(served_dead(&sent, who).await, "{who:?}");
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
        }
    }
}

#[tokio::test]
async fn a_message_that_the_patient_lives_is_believed_later_too() {
    if !e2e_enabled() {
        return;
    }
    for face in FACES {
        for who in PATIENTS {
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
