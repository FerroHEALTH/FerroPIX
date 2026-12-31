// SPDX-FileCopyrightText: Cadasto B.V.
// SPDX-License-Identifier: BUSL-1.1

//! What a steward does with a patient of a `local` number who was written over before the
//! upgrade to v0.0.79, behind `FERROPIX_E2E` (#1428): the steps of the release text, followed.
//! No specification governs this: our own design. Every name, date and identifier is synthetic.

use std::collections::BTreeSet;

use ferropix_operator_api::person::{Person, Separate};
use ferropix_operator_api::question::{Joins, Question};
use ferropix_testkit::containers::e2e_enabled;
use ferropix_testkit::synthetic::{self, HOSPITAL_DOMAIN, LABORATORY_DOMAIN};
use http::{Method, StatusCode, header};

use super::decisions::patient;
use super::fed_message::{FACES, Face, ILSE, MIRA, Message, Sent};
use super::merges::{revert, revert_preview};
use super::operator::{document, get, post};
use super::pixm::pix_uri;
use super::pseudonyms::{
    EHR, NAMESPACE, ask, clinical, current_and_old, person_of, pseudonyms, token,
};
use super::waiting_person::{another, asked, one, questions, undo};
use super::{BSN_SYSTEM, bsn};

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
        pseudonyms: None,
        reason: String::from("another patient"),
    };
    let body = serde_json::to_string(&body).expect("it serializes");
    let answer = post(sent.pix(), &format!("{uri}/separate"), &body).await;
    assert_eq!(StatusCode::OK, answer.status, "{}", answer.body);
}

/// "Undo latest merge" on the page of `whose`, through its routes.
async fn merge_undone(sent: &Sent, whose: uuid::Uuid) {
    let page = get(sent.pix(), &format!("/operator/persons/{whose}")).await;
    let page: Person = document(&page, "the person");
    let merge = page.undo.expect("a merge that stands");
    let seen = revert_preview(sent.pix(), &merge).await;
    let undone = revert(sent.pix(), &merge, &seen).await;
    assert_eq!(StatusCode::OK, undone.status, "{}", undone.body);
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
            merge_undone(&sent, person_of(sent.pix(), "H-1").await).await;
        }
        let answered = one(&sent, &asked(&sent, 1).await).await;
        assert_eq!(StatusCode::OK, answered.status, "{}", answered.body);
        sent.has(FIRST, 1 + usize::from(known)).await;
        assert_eq!(held, identifiers(&sent).await, "{face:?}, known: {known}");
        let names = named(&sent, "H-1").await;
        assert_eq!(pseudonym, names, "{face:?}, known: {known}");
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
async fn a_record_that_joined_after_the_answer_is_taken_out_before_the_undo() {
    if !e2e_enabled() {
        return;
    }
    for face in FACES {
        let mut sent = Sent::start(face).await;
        clinical(sent.store()).await;
        sent.taken(FIRST, &[]).await;
        let (pseudonym, held) = (named(&sent, "H-1").await, identifiers(&sent).await);
        sent.refused(SECOND).await;
        let answer = asked(&sent, 1).await;
        let answered = one(&sent, &answer).await;
        assert_eq!(StatusCode::OK, answered.status, "{}", answered.body);
        sent.taken(ILSE, &[]).await;
        let kept = undo(&sent, answer.question).await;
        assert_eq!(StatusCode::CONFLICT, kept.status, "{}", kept.body);
        assert!(kept.body.contains("still-one-person"), "{}", kept.body);
        sent.has(SECOND, 1).await;
        taken_out(&sent).await;
        let undone = undo(&sent, answer.question).await;
        assert_eq!(StatusCode::OK, undone.status, "{}", undone.body);
        sent.has(FIRST, 2).await;
        assert_eq!(held, identifiers(&sent).await, "{face:?}");
        assert_eq!(pseudonym, named(&sent, "H-1").await, "{face:?}");
    }
}

/// The pseudonym the clinical record gets for Ilse's own national number.
async fn of_ilse(sent: &Sent) -> Vec<String> {
    let number = synthetic::bsn(0).expect("a synthetic BSN").digits();
    let harness = sent.pix();
    let answer = harness
        .send(
            Method::GET,
            &pix_uri(BSN_SYSTEM, &number, &[NAMESPACE]),
            Some(&token(harness, EHR)),
            &[(header::ACCEPT, "application/fhir+json")],
            None,
        )
        .await;
    pseudonyms(&answer)
}

/// Whom the page of `answer`'s question says that "one patient" can join.
async fn joins(sent: &Sent, question: uuid::Uuid) -> Option<Joins> {
    let uri = format!("/operator/questions/{question}");
    let page: Question = document(&get(sent.pix(), &uri).await, "the question");
    page.joins
}

#[tokio::test]
async fn the_page_says_whom_one_patient_can_join_before_the_answer() {
    if !e2e_enabled() {
        return;
    }
    let mut sent = Sent::start(Face::Fhir).await;
    clinical(sent.store()).await;
    sent.taken(FIRST, &[]).await;
    sent.refused(SECOND).await;
    let question = asked(&sent, 1).await.question;
    assert_eq!(None, joins(&sent, question).await, "nobody has her number");
    sent.taken(ILSE, &[]).await;
    let joined = joins(&sent, question).await.expect("her own record");
    assert_eq!(
        (1, 1, false),
        (joined.sources.len(), joined.records, joined.pseudonyms)
    );
    let _first = named(&sent, "H-1").await;
    let joined = joins(&sent, question).await.expect("her own record");
    assert!(!joined.pseudonyms, "one of the two has a pseudonym");
    let ilse = of_ilse(&sent).await;
    let joined = joins(&sent, question).await.expect("her own record");
    assert!(joined.pseudonyms, "both have one: {ilse:?}");
    // The page tells of her, so its read is recorded as one of her too.
    let person: uuid::Uuid = sqlx::query_scalar(
        "SELECT l.person_id FROM pix.link l JOIN pix.source_record r ON r.id = l.record_id
         JOIN pix.identifier_domain d ON d.id = r.domain_id
         WHERE upper_inf(l.valid) AND d.system = $1",
    )
    .bind(BSN_SYSTEM)
    .fetch_one(sent.store().pool())
    .await
    .expect("her person");
    let read = format!("Patient/{person}");
    let records = sent.pix().audit_texts().await;
    assert!(records.iter().any(|record| record.contains(&read)));
    let answered = one(&sent, &asked(&sent, 1).await).await;
    assert_eq!(StatusCode::OK, answered.status, "{}", answered.body);
    assert_eq!(None, joins(&sent, question).await, "it is answered");
}

#[tokio::test]
async fn the_merge_of_an_answer_is_undone_before_the_answer_and_each_patient_is_as_before() {
    if !e2e_enabled() {
        return;
    }
    for (known_first, takes_out) in [(true, false), (false, false), (true, true), (false, true)] {
        let case = format!("she came first: {known_first}, taken out: {takes_out}");
        let mut sent = Sent::start(Face::Fhir).await;
        clinical(sent.store()).await;
        let order = if known_first {
            [ILSE, FIRST]
        } else {
            [FIRST, ILSE]
        };
        for message in order {
            sent.taken(message, &[]).await;
        }
        let (mira, ilse) = (named(&sent, "H-1").await, of_ilse(&sent).await);
        assert_ne!(mira, ilse, "two patients");
        let held = identifiers(&sent).await;
        sent.refused(SECOND).await;
        let answer = asked(&sent, 1).await;
        let answered = one(&sent, &answer).await;
        assert_eq!(StatusCode::OK, answered.status, "{}", answered.body);
        let joined = person_of(sent.pix(), "H-1").await;
        let kept = undo(&sent, answer.question).await;
        assert_eq!(StatusCode::CONFLICT, kept.status, "{case}: {}", kept.body);
        assert!(kept.body.contains("still-one-person"), "{}", kept.body);
        // To take her record out is to undo the merge that brought it (#1466).
        if takes_out {
            taken_out(&sent).await;
        } else {
            merge_undone(&sent, joined).await;
        }
        let undone = undo(&sent, answer.question).await;
        assert_eq!(StatusCode::OK, undone.status, "{case}: {}", undone.body);
        for again in [None, Some(ILSE), Some(FIRST)] {
            if let Some(message) = again {
                sent.taken(message, &[]).await;
            }
            sent.has(FIRST, 2).await;
            assert_eq!(held, identifiers(&sent).await, "{case}");
            let of_mira = ask(sent.pix(), EHR, "H-1", &[NAMESPACE]).await;
            assert_eq!((mira.clone(), vec![]), current_and_old(&of_mira), "{case}");
            let own = of_ilse(&sent).await;
            assert_eq!(1, own.len(), "{case}: {own:?}");
            assert_ne!(mira, own, "{case}");
            assert_eq!(ilse, own, "{case}: she has hers back");
        }
    }
}

#[tokio::test]
async fn one_of_two_records_taken_out_leaves_the_undo_of_the_answer_refused() {
    if !e2e_enabled() {
        return;
    }
    let mut sent = Sent::start(Face::Fhir).await;
    sent.taken(FIRST, &[]).await;
    let held = identifiers(&sent).await;
    sent.taken(ILSE, &[]).await;
    let second = serde_json::from_str(&format!(
        r#"{{"resourceType":"Patient","identifier":[{{"system":"{LABORATORY_DOMAIN}","value":"L-1"}},{{"system":"{BSN_SYSTEM}","value":"{}"}}],"name":[{{"family":"Verschuur","given":["Ilse"]}}],"gender":"female","birthDate":"1950-11-30"}}"#,
        bsn(0).expose()
    ))
    .expect("a patient");
    let fed = sent.pix().feed(LABORATORY_DOMAIN, "L-1", &second).await;
    assert!(fed.status.is_success(), "{}", fed.body);
    sent.refused(SECOND).await;
    let answer = asked(&sent, 1).await;
    let answered = one(&sent, &answer).await;
    assert_eq!(StatusCode::OK, answered.status, "{}", answered.body);
    let joined = person_of(sent.pix(), "H-1").await;
    assert_eq!(joined, person_of(sent.pix(), "L-1").await, "one person");
    taken_out(&sent).await;
    let kept = undo(&sent, answer.question).await;
    assert_eq!(StatusCode::CONFLICT, kept.status, "{}", kept.body);
    assert!(kept.body.contains("still-one-person"), "{}", kept.body);
    merge_undone(&sent, joined).await;
    let undone = undo(&sent, answer.question).await;
    assert_eq!(StatusCode::OK, undone.status, "{}", undone.body);
    assert_eq!(held, identifiers(&sent).await, "as before");
}
