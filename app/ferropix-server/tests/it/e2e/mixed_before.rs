// SPDX-FileCopyrightText: Cadasto B.V.
// SPDX-License-Identifier: BUSL-1.1

//! What a steward does with a patient of a `local` number who was written over before the
//! upgrade to v0.0.79, behind `FERROPIX_E2E` (#1428): the steps of the release text, followed.
//! No specification governs this: our own design. Every name, date and identifier is synthetic.

use std::collections::BTreeSet;

use ferropix_operator_api::person::{Person, Separate};
use ferropix_testkit::containers::e2e_enabled;
use ferropix_testkit::synthetic::HOSPITAL_DOMAIN;
use http::StatusCode;

use super::BSN_SYSTEM;
use super::decisions::patient;
use super::fed_message::{FACES, Face, ILSE, MIRA, Message, Sent};
use super::operator::{document, get, post};
use super::pseudonyms::{EHR, NAMESPACE, ask, clinical, person_of, pseudonyms};
use super::waiting_person::{another, asked, one, questions, undo};

/// The patient who had the number first, with a national number of her own.
const FIRST: Message = MIRA.local().national(1);
/// The one who was written over her.
const SECOND: Message = ILSE.local().national(0);

/// The pseudonyms the clinical record gets for the hospital's `number`.
async fn named(sent: &Sent, number: &str) -> Vec<String> {
    pseudonyms(&ask(sent.pix(), EHR, number, &[NAMESPACE]).await)
}

/// The identifiers a consumer gets for the number both had.
async fn identifiers(sent: &Sent) -> BTreeSet<String> {
    let answer = sent.pix().pix_get(HOSPITAL_DOMAIN, "H-1", &[]).await;
    assert_eq!(StatusCode::OK, answer.status, "{}", answer.body);
    answer.identifiers().into_iter().collect()
}

/// A store as v0.0.78 left it: the second patient is written over the first, and no question
/// says so. The second one has a record of the registry as well when she is `known`. Returns
/// the pseudonym and the identifiers the first one had.
async fn mixed(face: Face, known: bool) -> (Sent, Vec<String>, BTreeSet<String>) {
    let mut sent = Sent::start(face).await;
    clinical(sent.store()).await;
    if known {
        sent.taken(ILSE, &[]).await;
    }
    sent.taken(FIRST, &[]).await;
    let (pseudonym, held) = (named(&sent, "H-1").await, identifiers(&sent).await);
    sent.refused(SECOND).await;
    let written = one(&sent, &asked(&sent, 1).await).await;
    assert_eq!(StatusCode::OK, written.status, "{}", written.body);
    sqlx::query("DELETE FROM pix.holder_question")
        .execute(sent.store().pool())
        .await
        .expect("the question goes");
    // Her record of the registry states the same.
    sent.has(SECOND, 1).await;
    (sent, pseudonym, held)
}

/// Takes the registry's record out of the person who has the number.
async fn taken_out(sent: &Sent) {
    let person = person_of(sent.pix(), "H-1").await;
    let uri = format!("/operator/persons/{person}");
    let page: Person = document(&get(sent.pix(), &uri).await, "the person");
    let records = page.records.iter();
    let own = records
        .filter(|one| one.domain.system == BSN_SYSTEM)
        .collect::<Vec<_>>();
    let [record] = own.as_slice() else {
        panic!("one record of the registry: {}", own.len());
    };
    let body = Separate {
        record: record.id.clone(),
        version: record.version,
        reason: String::from("another patient"),
    };
    let body = serde_json::to_string(&body).expect("it serializes");
    let answer = post(sent.pix(), &format!("{uri}/separate"), &body).await;
    assert_eq!(StatusCode::OK, answer.status, "{}", answer.body);
}

#[tokio::test]
async fn one_patient_gives_the_number_back_with_the_pseudonym_it_had() {
    if !e2e_enabled() {
        return;
    }
    for (face, known) in FACES
        .into_iter()
        .flat_map(|face| [(face, false), (face, true)])
    {
        let (mut sent, pseudonym, held) = mixed(face, known).await;
        sent.refused(FIRST).await;
        if known {
            // Her own record would stay with the first patient.
            let kept = one(&sent, &asked(&sent, 1).await).await;
            assert_eq!(StatusCode::CONFLICT, kept.status, "{}", kept.body);
            assert!(kept.body.contains("still-one-person"), "{}", kept.body);
            sent.has(SECOND, 1).await;
            taken_out(&sent).await;
        }
        let answered = one(&sent, &asked(&sent, 1).await).await;
        assert_eq!(StatusCode::OK, answered.status, "{}", answered.body);
        sent.has(FIRST, 1 + usize::from(known)).await;
        assert_eq!(held, identifiers(&sent).await, "{face:?}, known: {known}");
        let names = named(&sent, "H-1").await;
        assert!(names.contains(&pseudonym[0]), "{face:?}, known: {known}");
        // The other one has a number of her own, and another pseudonym.
        let own = patient(HOSPITAL_DOMAIN, "H-2", "Verschuur", "Ilse", "1950-11-30");
        let answer = sent.pix().feed(HOSPITAL_DOMAIN, "H-2", &own).await;
        assert!(answer.status.is_success(), "{}", answer.body);
        assert_ne!(names, named(&sent, "H-2").await, "{face:?}");
        sent.taken(FIRST, &[]).await;
    }
}

#[tokio::test]
async fn another_patient_refuses_the_rightful_one_until_it_is_undone() {
    if !e2e_enabled() {
        return;
    }
    for face in FACES {
        let (mut sent, pseudonym, _held) = mixed(face, false).await;
        sent.refused(FIRST).await;
        let wrong = asked(&sent, 1).await;
        another(&sent, &wrong).await;
        sent.refused(FIRST).await;
        sent.has(SECOND, 1).await;
        let undone = undo(&sent, wrong.question).await;
        assert_eq!(StatusCode::OK, undone.status, "{}", undone.body);
        assert!(questions(&sent).await.is_empty(), "{face:?}");
        sent.refused(FIRST).await;
        let answered = one(&sent, &asked(&sent, 1).await).await;
        assert_eq!(StatusCode::OK, answered.status, "{}", answered.body);
        sent.has(FIRST, 1).await;
        assert_eq!(pseudonym, named(&sent, "H-1").await, "{face:?}");
    }
}

#[tokio::test]
async fn an_undo_that_would_leave_two_patients_as_one_person_waits_for_the_steward() {
    if !e2e_enabled() {
        return;
    }
    for face in FACES {
        let mut sent = Sent::start(face).await;
        sent.taken(ILSE, &[]).await;
        sent.taken(FIRST, &[]).await;
        let held = identifiers(&sent).await;
        sent.refused(SECOND).await;
        let answer = asked(&sent, 1).await;
        let answered = one(&sent, &answer).await;
        assert_eq!(StatusCode::OK, answered.status, "{}", answered.body);
        let kept = undo(&sent, answer.question).await;
        assert_eq!(StatusCode::CONFLICT, kept.status, "{}", kept.body);
        assert!(kept.body.contains("still-one-person"), "{}", kept.body);
        sent.has(SECOND, 1).await;
        taken_out(&sent).await;
        let undone = undo(&sent, answer.question).await;
        assert_eq!(StatusCode::OK, undone.status, "{}", undone.body);
        sent.has(FIRST, 2).await;
        assert_eq!(held, identifiers(&sent).await, "{face:?}");
    }
}
