// SPDX-FileCopyrightText: Cadasto B.V.
// SPDX-License-Identifier: BUSL-1.1

//! The routes an administrator erases a record by (#1352, GDPR Art. 17, 19 and 5(2)): who
//! may, what is refused and erases nothing, and what the answer and the audit record say.
//! No specification governs them: our own design.

use std::collections::{BTreeMap, BTreeSet};

use ferropix_operator_api::domain::{DomainChange, DomainPage};
use ferropix_operator_api::erasure::{
    AcceptNumber, ErasureDone, ErasureGround, ErasurePreview, ErasureQuestion, NewErasure,
    NumberAccepted, NumberFor,
};
use ferropix_server::config::section::domain::DomainSeed;
use ferropix_server::feed::erase::journal::JournalError;
use ferropix_server::store::{Job, Store};
use ferropix_testkit::containers::{e2e_enabled, postgres};
use http::{Method, StatusCode, header};

use super::{
    BODY, HOSPITAL, Harness, asked, both, count, erase, feed, journal_of, kept_by, person_of,
    record, standing, synthetic_seeds,
};
use crate::e2e::feed_sender::{context, subscribe};
use crate::e2e::operator::document;
use crate::e2e::pixm::Answer;
use crate::e2e::{app_role, fresh_key, settings};

/// A server that keeps a journal of erasures, whose hospital answers for its records.
async fn erasing(seeds: Vec<DomainSeed>) -> Harness {
    keeping(seeds, false).await
}

/// Such a server, which announces its changes over PMIR when it `feeds`.
async fn keeping(seeds: Vec<DomainSeed>, feeds: bool) -> Harness {
    let postgres = postgres().await.expect("PostgreSQL starts");
    let url = app_role(&postgres).await;
    let store = Store::start(&settings(&url, &fresh_key(), true), &seeds, Job::Migrate)
        .await
        .expect("the store starts");
    let journal = journal_of(&store).await;
    let harness = Box::pin(Harness::serving(
        (postgres, None),
        (store.with_journal(journal), feeds),
        seeds,
        |_settings| {},
    ))
    .await;
    answered_by(&harness.store, Some(BODY)).await;
    harness
}

/// Has the hospital's domain name `body` as the one that answers for its records.
async fn answered_by(store: &Store, body: Option<&str>) {
    sqlx::query("UPDATE pix.identifier_domain SET answered_by = $2 WHERE system = $1")
        .bind(HOSPITAL.0)
        .bind(body)
        .execute(store.pool())
        .await
        .expect("the domain is changed");
}

/// Sends `body` to `uri` with the token `by`.
async fn sent<T: serde::Serialize + Sync>(
    harness: &Harness,
    (method, uri): (Method, &str),
    by: &str,
    body: &T,
) -> Answer {
    let body = serde_json::to_string(body).expect("a document");
    harness
        .send(
            method,
            uri,
            Some(by),
            &[(header::CONTENT_TYPE, "application/json")],
            Some(body),
        )
        .await
}

/// Asks what goes with the hospital's record.
async fn previewed(harness: &Harness) -> Answer {
    previewed_by(harness, HOSPITAL.1).await
}

/// Asks what goes with the hospital's record, as the one with the number `number`.
async fn previewed_by(harness: &Harness, number: &str) -> Answer {
    let question = ErasureQuestion {
        body: BODY.to_owned(),
        system: HOSPITAL.0.to_owned(),
        record: record(&harness.store, HOSPITAL.1).await.0.to_string(),
        number: number.to_owned(),
    };
    let uri = "/operator/erasures/preview";
    sent(harness, (Method::POST, uri), &harness.eraser(), &question).await
}

/// The erasure that states what the preview says.
async fn stated(harness: &Harness) -> NewErasure {
    let preview: ErasurePreview = document(&previewed(harness).await, "the preview");
    NewErasure {
        records: preview.records,
        persons: preview.persons,
        ..unread(harness).await
    }
}

/// An erasure that says nothing of what goes.
async fn unread(harness: &Harness) -> NewErasure {
    NewErasure {
        body: BODY.to_owned(),
        system: HOSPITAL.0.to_owned(),
        record: record(&harness.store, HOSPITAL.1).await.0.to_string(),
        number: HOSPITAL.1.to_owned(),
        records: BTreeMap::new(),
        persons: BTreeSet::new(),
        ground: ErasureGround::Unlawful,
        case_number: String::from("case-1"),
        pseudonym_domains: BTreeSet::new(),
        exceptions_checked: true,
    }
}

/// Asks for `erasure`.
async fn ordered(harness: &Harness, erasure: &NewErasure) -> Answer {
    let uri = "/operator/erasures";
    sent(harness, (Method::POST, uri), &harness.eraser(), erasure).await
}

/// Holds that `answer` refuses with `status` and the problem `slug`, and that the
/// hospital's record is there still.
async fn assert_refused(harness: &Harness, answer: &Answer, status: StatusCode, slug: &str) {
    assert_eq!(status, answer.status, "{}", answer.body);
    assert!(answer.body.contains(slug), "{slug}: {}", answer.body);
    assert!(!answer.body.contains(HOSPITAL.1), "no number is said");
    assert_eq!(1, count(&harness.store, "source_record").await);
    assert_eq!(0, count(&harness.store, "erasure").await, "no act");
}

#[tokio::test]
async fn who_may_erase_erases_what_the_preview_says_and_is_told_what_stays() {
    if !e2e_enabled() {
        return;
    }
    let harness = erasing(synthetic_seeds()).await;
    feed(&harness, HOSPITAL, Some(81), None).await;
    let person = person_of(&harness, HOSPITAL).await;
    let record = record(&harness.store, HOSPITAL.1).await.0;
    let preview = previewed(&harness).await;
    assert!(!preview.body.contains(HOSPITAL.1) && !preview.body.contains(HOSPITAL.2));
    let read: ErasurePreview = document(&preview, "the preview");
    assert_eq!(
        vec![&person],
        read.persons.iter().collect::<Vec<_>>(),
        "the last record takes the person"
    );
    assert!(read.warnings[0].contains("hold"), "{:?}", read.warnings);

    let erasure = stated(&harness).await;
    let done: ErasureDone = document(&ordered(&harness, &erasure).await, "the erasure");
    assert_eq!((1, 1), (done.records, done.persons));
    assert_eq!((1, true), (done.line, done.line_safe));
    assert_eq!(5, done.stays.len(), "what stays is said");
    assert!(done.warnings[0].contains("hold"), "{:?}", done.warnings);
    assert_eq!(0, count(&harness.store, "source_record").await);
    assert_eq!(0, count(&harness.store, "person").await);

    let trail = harness.audit_texts().await;
    let named = |text: &str| trail.iter().any(|record| record.contains(text));
    for told in [&record.to_string(), &done.act, "case-1"] {
        assert!(named(told), "the audit record names {told}");
    }
}

#[tokio::test]
async fn no_scope_but_the_one_that_erases_erases_or_reads_a_preview() {
    if !e2e_enabled() {
        return;
    }
    let harness = erasing(synthetic_seeds()).await;
    feed(&harness, HOSPITAL, None, None).await;
    let erasure = stated(&harness).await;
    for by in [
        harness.admin(),
        harness.steward(),
        harness.source(),
        harness.consumer(),
    ] {
        for uri in ["/operator/erasures", "/operator/erasures/preview"] {
            let answer = sent(&harness, (Method::POST, uri), &by, &erasure).await;
            assert_eq!(StatusCode::FORBIDDEN, answer.status, "{}", answer.body);
        }
    }
    assert_eq!(1, count(&harness.store, "source_record").await);
}

#[tokio::test]
async fn a_body_that_does_not_answer_for_the_domain_erases_nothing() {
    if !e2e_enabled() {
        return;
    }
    let harness = erasing(synthetic_seeds()).await;
    feed(&harness, HOSPITAL, None, None).await;
    let erasure = stated(&harness).await;
    for named in [None, Some("Another Hospital")] {
        answered_by(&harness.store, named).await;
        for answer in [previewed(&harness).await, ordered(&harness, &erasure).await] {
            assert_refused(&harness, &answer, StatusCode::CONFLICT, "erasure-refused").await;
        }
    }
}

#[tokio::test]
async fn an_administrator_names_the_body_that_answers_for_a_domain() {
    if !e2e_enabled() {
        return;
    }
    let harness = erasing(synthetic_seeds()).await;
    feed(&harness, HOSPITAL, None, None).await;
    answered_by(&harness.store, None).await;
    let id: uuid::Uuid =
        sqlx::query_scalar("SELECT id FROM pix.identifier_domain WHERE system = $1")
            .bind(HOSPITAL.0)
            .fetch_one(harness.store.pool())
            .await
            .expect("the domain");
    let uri = format!("/operator/domains/{id}");
    let change = DomainChange {
        answered_by: Some(BODY.to_owned()),
        reason: String::from("GDPR Art. 4(7)"),
        ..DomainChange::default()
    };
    let changed = sent(&harness, (Method::PATCH, &uri), &harness.admin(), &change).await;
    assert_eq!(StatusCode::OK, changed.status, "{}", changed.body);
    let read = harness
        .send(Method::GET, &uri, Some(&harness.admin()), &[], None)
        .await;
    let page: DomainPage = document(&read, "the domain");
    assert_eq!(Some(BODY), page.domain.answered_by.as_deref());
    let erasure = stated(&harness).await;
    let done = ordered(&harness, &erasure).await;
    assert_eq!(StatusCode::OK, done.status, "{}", done.body);
}

#[tokio::test]
async fn a_server_without_a_journal_erases_nothing() {
    if !e2e_enabled() {
        return;
    }
    let harness = Harness::start(synthetic_seeds()).await;
    feed(&harness, HOSPITAL, None, None).await;
    answered_by(&harness.store, Some(BODY)).await;
    let erasure = unread(&harness).await;
    let unavailable = StatusCode::SERVICE_UNAVAILABLE;
    for answer in [previewed(&harness).await, ordered(&harness, &erasure).await] {
        assert_refused(&harness, &answer, unavailable, "journal-unavailable").await;
    }
}

#[tokio::test]
async fn a_journal_that_was_lost_erases_nothing() {
    if !e2e_enabled() {
        return;
    }
    let harness = erasing(synthetic_seeds()).await;
    feed(&harness, HOSPITAL, None, None).await;
    let erasure = stated(&harness).await;
    std::fs::remove_dir_all(directory(&harness.store).await).expect("the volume goes");
    let answer = ordered(&harness, &erasure).await;
    let unavailable = StatusCode::SERVICE_UNAVAILABLE;
    assert_refused(&harness, &answer, unavailable, "journal-unavailable").await;
}

#[tokio::test]
async fn what_changed_since_the_preview_and_a_blank_case_erase_nothing() {
    if !e2e_enabled() {
        return;
    }
    let harness = erasing(synthetic_seeds()).await;
    feed(&harness, HOSPITAL, None, None).await;
    let mut erasure = stated(&harness).await;
    erasure.case_number = String::from("  ");
    let blank = ordered(&harness, &erasure).await;
    assert_refused(&harness, &blank, StatusCode::BAD_REQUEST, "invalid-request").await;
    erasure.case_number = String::from("case-1");
    erasure.persons = BTreeSet::new();
    let old = ordered(&harness, &erasure).await;
    assert_refused(&harness, &old, StatusCode::CONFLICT, "stale").await;
}

#[tokio::test]
async fn a_record_that_does_not_have_the_number_the_request_says_is_not_there() {
    if !e2e_enabled() {
        return;
    }
    let harness = erasing(synthetic_seeds()).await;
    feed(&harness, HOSPITAL, Some(81), None).await;
    let mut erasure = stated(&harness).await;
    // The national number is the patient's too, and not the one the record is fed under.
    for number in ["HX-7709", crate::e2e::bsn(81).expose()] {
        let preview = previewed_by(&harness, number).await;
        assert_refused(&harness, &preview, StatusCode::NOT_FOUND, "not-found").await;
        erasure.number = number.to_owned();
        let refused = ordered(&harness, &erasure).await;
        assert_refused(&harness, &refused, StatusCode::NOT_FOUND, "not-found").await;
    }
}

#[tokio::test]
async fn what_stays_after_the_erasure_holds_no_number_of_the_patient() {
    if !e2e_enabled() {
        return;
    }
    let harness = erasing(synthetic_seeds()).await;
    feed(&harness, HOSPITAL, Some(81), None).await;
    let mut erasure = stated(&harness).await;
    let national = crate::e2e::bsn(81).expose().to_owned();
    for case in [
        format!("case {}", HOSPITAL.1),
        String::from("2027/hx7701"),
        national.split("").collect::<Vec<_>>().join("."),
    ] {
        erasure.case_number = case;
        let refused = ordered(&harness, &erasure).await;
        assert_refused(
            &harness,
            &refused,
            StatusCode::BAD_REQUEST,
            "invalid-request",
        )
        .await;
        assert!(!refused.body.contains(&national), "nor does the answer");
    }
    erasure.case_number = String::from("2027/7702");
    let done = ordered(&harness, &erasure).await;
    assert_eq!(StatusCode::OK, done.status, "{}", done.body);
    let asked = AcceptNumber {
        system: HOSPITAL.0.to_owned(),
        value: HOSPITAL.1.to_owned(),
        taken_for: NumberFor::SamePatient,
        reason: format!("{} came back", HOSPITAL.1),
    };
    let uri = "/operator/erased-numbers/accept";
    let refused = sent(&harness, (Method::POST, uri), &harness.steward(), &asked).await;
    assert_eq!(StatusCode::BAD_REQUEST, refused.status, "{}", refused.body);
    assert_eq!(1, count(&harness.store, "erased_number").await);
}

#[tokio::test]
async fn an_erasure_whose_exceptions_nobody_checked_is_refused() {
    if !e2e_enabled() {
        return;
    }
    let harness = erasing(synthetic_seeds()).await;
    feed(&harness, HOSPITAL, None, None).await;
    let mut erasure = stated(&harness).await;
    erasure.exceptions_checked = false;
    let refused = ordered(&harness, &erasure).await;
    assert_refused(
        &harness,
        &refused,
        StatusCode::BAD_REQUEST,
        "invalid-request",
    )
    .await;
    erasure.exceptions_checked = true;
    let done = ordered(&harness, &erasure).await;
    assert_eq!(StatusCode::OK, done.status, "{}", done.body);
    let trail = harness.audit_texts().await;
    let said = |text: &&String| text.contains("exceptions-checked");
    assert_eq!(1, trail.iter().filter(said).count(), "the record keeps it");
}

/// The namespace of a pseudonymisation domain.
const RESEARCH: &str = "urn:oid:2.999.77";

/// Gives every person a pseudonym in a domain `namespace` of the name Research.
async fn pseudonym(harness: &Harness, namespace: &str) {
    sqlx::query(
        "WITH d AS (INSERT INTO pix.pseudonym_domain (namespace, name)
                    VALUES ($1, 'Research') RETURNING id)
         INSERT INTO pix.pseudonym (person_id, domain_id, value)
         SELECT p.id, d.id, uuidv4() FROM pix.person p, d",
    )
    .bind(namespace)
    .execute(harness.store.pool())
    .await
    .expect("a pseudonym");
}

#[tokio::test]
async fn a_person_with_a_pseudonym_is_asked_about_by_the_name_of_its_domain() {
    if !e2e_enabled() {
        return;
    }
    let harness = erasing(synthetic_seeds()).await;
    feed(&harness, HOSPITAL, None, None).await;
    pseudonym(&harness, RESEARCH).await;
    let preview: ErasurePreview = document(&previewed(&harness).await, "the preview");
    let named = BTreeMap::from([(RESEARCH.to_owned(), String::from("Research"))]);
    assert_eq!(named, preview.pseudonym_domains);
    let mut erasure = stated(&harness).await;
    let refused = ordered(&harness, &erasure).await;
    assert_refused(&harness, &refused, StatusCode::CONFLICT, "erasure-refused").await;
    erasure.pseudonym_domains = BTreeSet::from([RESEARCH.to_owned()]);
    // A second domain of the same name got one after the preview.
    pseudonym(&harness, "urn:oid:2.999.78").await;
    let since = ordered(&harness, &erasure).await;
    assert_refused(&harness, &since, StatusCode::CONFLICT, "erasure-refused").await;
    assert_eq!(2, count(&harness.store, "pseudonym").await);
    let preview: ErasurePreview = document(&previewed(&harness).await, "the preview");
    erasure.pseudonym_domains = preview.pseudonym_domains.into_keys().collect();
    let done = ordered(&harness, &erasure).await;
    assert_eq!(StatusCode::OK, done.status, "{}", done.body);
    assert_eq!(0, count(&harness.store, "pseudonym").await);
}

#[tokio::test]
async fn the_records_of_another_source_stay_with_the_person() {
    if !e2e_enabled() {
        return;
    }
    let harness = erasing(synthetic_seeds()).await;
    both(&harness).await;
    let person = person_of(&harness, super::LABORATORY).await;
    let erasure = stated(&harness).await;
    let done: ErasureDone = document(&ordered(&harness, &erasure).await, "the erasure");
    assert_eq!((1, 0), (done.records, done.persons));
    assert_eq!(person, person_of(&harness, super::LABORATORY).await);
}

/// The directory of the journal `store` keeps.
async fn directory(store: &Store) -> std::path::PathBuf {
    let kept = kept_by(store).await.expect("the store keeps a journal");
    std::path::Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("erasures-{kept}"))
}

#[tokio::test]
async fn a_line_that_gets_no_number_is_said_to_be_unsafe_until_the_next_look() {
    if !e2e_enabled() {
        return;
    }
    let harness = erasing(synthetic_seeds()).await;
    let store = &harness.store;
    feed(&harness, HOSPITAL, None, None).await;
    let asked = asked(store, HOSPITAL).await;
    let journal = journal_of(store).await;
    let erasing = erase(store, &asked, &context()).await.expect("it goes");
    let lined = erasing.lined(&journal).await.expect("it has its line");
    // A directory in the place of the line lets no file be renamed to it.
    let line = directory(store).await.join(format!("{:020}.line", 1));
    std::fs::create_dir_all(&line).expect("something is in its place");
    assert!(!lined.commit().await.expect("it is done"), "not safe yet");
    assert_eq!(0, count(store, "source_record").await, "and it is done");
    std::fs::remove_dir(&line).expect("the place is free");
    let newest = standing::admitted(store, Some(&journal)).await;
    let newest: Result<_, JournalError> = newest;
    let newest = newest.expect("the next look").expect("a line");
    assert_eq!(1, newest.number, "the line has its number");
    assert!(line.is_file());
}

/// Has the token `by` accept the hospital's number for another person.
async fn accepted(harness: &Harness, by: &str) -> Answer {
    let asked = AcceptNumber {
        system: HOSPITAL.0.to_owned(),
        value: HOSPITAL.1.to_owned(),
        taken_for: NumberFor::AnotherPerson,
        reason: String::from("the hospital gave the number out again"),
    };
    let uri = "/operator/erased-numbers/accept";
    sent(harness, (Method::POST, uri), by, &asked).await
}

#[tokio::test]
async fn a_steward_has_an_erased_number_taken_again_for_another_person() {
    if !e2e_enabled() {
        return;
    }
    let harness = erasing(synthetic_seeds()).await;
    let store = &harness.store;
    feed(&harness, HOSPITAL, None, None).await;
    let never = accepted(&harness, &harness.steward()).await;
    assert_eq!(StatusCode::NOT_FOUND, never.status, "{}", never.body);
    let erasure = stated(&harness).await;
    let done = ordered(&harness, &erasure).await;
    assert_eq!(StatusCode::OK, done.status, "{}", done.body);
    for by in [harness.source(), harness.consumer()] {
        let refused = accepted(&harness, &by).await;
        assert_eq!(StatusCode::FORBIDDEN, refused.status, "{}", refused.body);
    }
    assert_eq!(1, count(store, "erased_number").await);

    let taken: NumberAccepted = document(
        &accepted(&harness, &harness.steward()).await,
        "the acceptance",
    );
    assert_eq!((2, true), (taken.line, taken.line_safe));
    feed(&harness, (HOSPITAL.0, HOSPITAL.1, "Quastorix"), None, None).await;
    assert_eq!(1, count(store, "source_record").await, "it is taken");
    let trail = harness.audit_texts().await;
    let names = |text: &&String| text.contains("erased-number") && text.contains(HOSPITAL.1);
    assert_eq!(1, trail.iter().filter(names).count(), "it names the number");
    let journal = journal_of(store).await;
    let newest = standing::admitted(store, Some(&journal)).await;
    let newest: Result<_, JournalError> = newest;
    assert_eq!(2, newest.expect("it is whole").expect("a line").number);
}

#[tokio::test]
async fn the_audit_record_names_whom_a_message_waits_for() {
    if !e2e_enabled() {
        return;
    }
    let harness = keeping(synthetic_seeds(), true).await;
    subscribe(
        &harness.store,
        "Patient",
        "https://subscriber.example.org/pmir",
    )
    .await;
    feed(&harness, HOSPITAL, None, None).await;
    let erasure = stated(&harness).await;
    let done: ErasureDone = document(&ordered(&harness, &erasure).await, "the erasure");
    assert_eq!(1, done.waiting_for.len(), "{:?}", done.waiting_for);
    let trail = harness.audit_texts().await;
    let of_the_act = trail
        .iter()
        .find(|record| record.contains(&done.act) && record.contains("case-1"))
        .expect("the erasure has its record");
    assert!(
        of_the_act.contains("waiting-for") && of_the_act.contains(&done.waiting_for[0]),
        "whoever lost the answer finds the recipients there (GDPR Art. 19)"
    );
}
