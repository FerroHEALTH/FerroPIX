// SPDX-FileCopyrightText: Cadasto B.V.
// SPDX-License-Identifier: BUSL-1.1

//! An erased number that a source sends again (#1352): every face refuses it, and it is
//! forgotten once nobody has sent it for the time the site keeps it. The answer is our
//! own design; FHIR R4 http.html §3.1.0.4.2 gives `422` for a business rule.

use ferropix_server::config::section::domain::DomainSeed;
use ferropix_server::feed::erase::journal::{Journal, JournalError};
use ferropix_server::feed::erase::standing;
use ferropix_server::feed::returned::{Asked, ReturnError, give};
use ferropix_server::hl7v2::cursor::Cursors;
use ferropix_server::store::{Job, Store};
use ferropix_testkit::containers::{e2e_enabled, postgres};
use http::StatusCode;
use uuid::Uuid;

use super::{
    HOSPITAL, HOSPITAL_DOMAIN, Harness, SealingKey, anew, asked, count, erased, feed, held_in,
    journal_of, journal_settings, synthetic_seeds,
};
use crate::e2e::feed_sender::context;
use crate::e2e::hl7v2::{V2, adt, code};
use crate::e2e::registry::{
    FHIR_JSON, FIRST, MASTER, bundle, created_both, entry, refused, with_master,
};
use crate::e2e::{BSN_SYSTEM, app_role, bsn, fresh_key, registry, settings};

/// Another patient of the hospital.
const SECOND: (&str, &str, &str) = (HOSPITAL_DOMAIN, "HX-7702", "Verzingax");

/// What every face says of an erased number.
const ERASED: &str =
    "the record of this identifier was erased, and the identifier is not taken again";

/// What a link with a relative reference to a related person is told.
const RELATIVE: &str = "the link is not stored: its reference is relative, and nothing says which server holds the RelatedPerson; send the full http or https URL of the RelatedPerson";

/// A server whose store refuses erased numbers, as `serve` starts it.
async fn refusing(seeds: Vec<DomainSeed>) -> Harness {
    let postgres = postgres().await.expect("PostgreSQL starts");
    let url = app_role(&postgres).await;
    let store = Store::start(&settings(&url, &fresh_key(), true), &seeds, Job::Migrate)
        .await
        .expect("the store starts");
    let journal = journal_of(&store).await;
    let store = store.with_journal(journal);
    Box::pin(Harness::serving(
        (postgres, None),
        (store, false),
        seeds,
        |_settings| {},
    ))
    .await
}

/// A patient of the hospital with the number `value`, replaced by `by` when it is given.
fn patient(value: &str, by: Option<&str>) -> super::Document {
    let replaced = by.map_or_default(|by| {
        format!(
            r#","active":false,"link":[{{"type":"replaced-by","other":{{"identifier":{{"system":"{HOSPITAL_DOMAIN}","value":"{by}"}}}}}}]"#
        )
    });
    serde_json::from_str(&format!(
        r#"{{"resourceType":"Patient","identifier":[{{"system":"{HOSPITAL_DOMAIN}","value":"{value}"}}],"name":[{{"family":"Wolderinkh"}}],"gender":"female","birthDate":"1966-08-17"{replaced}}}"#
    ))
    .expect("a patient")
}

/// Gives the one person of `store` a pseudonym.
async fn with_pseudonym(store: &Store) -> Uuid {
    sqlx::query_scalar(
        "WITH d AS (
             INSERT INTO pix.pseudonym_domain (namespace, name)
             VALUES ('urn:oid:2.999.77', 'Research') RETURNING id
         )
         INSERT INTO pix.pseudonym (person_id, domain_id, value)
         SELECT p.id, d.id, uuidv4() FROM pix.person p, d RETURNING value",
    )
    .fetch_one(store.pool())
    .await
    .expect("a pseudonym")
}

/// The return of `value` to the patient `number` of `system`.
fn returned(value: Uuid, system: &str, number: &str) -> Asked {
    Asked {
        namespace: String::from("urn:oid:2.999.77"),
        value,
        system: system.to_owned(),
        number: number.to_owned(),
        reason: String::from("the index was restored"),
    }
}

/// Whether the store knows that an erased number was sent again.
async fn sent_again(store: &Store) -> bool {
    sqlx::query_scalar("SELECT bool_or(refused_on IS NOT NULL) FROM pix.erased_number")
        .fetch_one(store.pool())
        .await
        .expect("the traces read")
}

#[tokio::test]
async fn an_erased_number_is_refused_and_another_of_the_same_patient_is_taken() {
    if !e2e_enabled() {
        return;
    }
    let harness = refusing(synthetic_seeds()).await;
    let store = &harness.store;
    feed(&harness, HOSPITAL, Some(81), None).await;
    let asked = asked(store, HOSPITAL).await;
    erased(store, &asked).await.expect("erased");
    assert_eq!(1, count(store, "erased_number").await, "its own number");
    let shown = held_in(store.pool(), &[HOSPITAL.1]).await;
    assert_eq!(Vec::<String>::new(), shown, "the trace names nobody");
    assert!(!sent_again(store).await);

    let answer = harness
        .feed(HOSPITAL.0, HOSPITAL.1, &patient(HOSPITAL.1, None))
        .await;
    assert_eq!(StatusCode::UNPROCESSABLE_ENTITY, answer.status);
    let (issue, told) = answer.issue();
    assert_eq!(("business-rule", ERASED), (issue.as_str(), told.as_str()));
    assert_eq!(0, count(store, "source_record").await, "nothing came back");
    assert!(sent_again(store).await, "the store knows it is sent still");

    // The national number is the same one, and refuses nothing.
    feed(&harness, SECOND, Some(81), None).await;
    assert_eq!(1, count(store, "source_record").await);
}

#[tokio::test]
async fn a_merge_that_names_an_erased_number_is_refused_on_either_side() {
    if !e2e_enabled() {
        return;
    }
    let harness = refusing(synthetic_seeds()).await;
    let store = &harness.store;
    feed(&harness, HOSPITAL, None, None).await;
    let asked = asked(store, HOSPITAL).await;
    erased(store, &asked).await.expect("erased");
    feed(&harness, SECOND, None, None).await;
    for (replaced, by) in [(HOSPITAL.1, SECOND.1), (SECOND.1, HOSPITAL.1)] {
        let answer = harness
            .feed(HOSPITAL_DOMAIN, replaced, &patient(replaced, Some(by)))
            .await;
        assert_eq!(
            StatusCode::UNPROCESSABLE_ENTITY,
            answer.status,
            "{replaced}"
        );
        assert_eq!(ERASED, answer.issue().1, "{replaced} by {by}");
    }
    assert_eq!(1, count(store, "source_record").await, "the second's alone");
}

#[tokio::test]
async fn an_hl7_v2_sender_is_told_that_the_number_was_erased() {
    if !e2e_enabled() {
        return;
    }
    let face = Box::pin(V2::beside(
        refusing(synthetic_seeds()).await,
        Cursors::default(),
    ))
    .await;
    let pid3 = format!("{}^^^HOSP", HOSPITAL.1);
    let said = face.send(&adt("A01", "C-1", &pid3, 4, "19660817")).await;
    assert_eq!("AA", code(&said), "{said}");
    let store = &face.pix.store;
    let asked = asked(store, HOSPITAL).await;
    erased(store, &asked).await.expect("erased");
    let said = face.send(&adt("A08", "C-2", &pid3, 4, "19660817")).await;
    assert_eq!("AE", code(&said), "{said}");
    assert!(said.contains(ERASED), "{said}");
    assert_eq!(0, count(store, "source_record").await);
}

#[tokio::test]
async fn a_number_lapses_once_nobody_sent_it_for_the_whole_time() {
    if !e2e_enabled() {
        return;
    }
    let harness = refusing(synthetic_seeds()).await;
    let store = &harness.store;
    for patient in [HOSPITAL, SECOND] {
        feed(&harness, patient, None, None).await;
        let asked = asked(store, patient).await;
        erased(store, &asked).await.expect("erased");
    }
    sqlx::raw_sql("UPDATE pix.erased_number SET erased_on = erased_on - 2")
        .execute(store.pool())
        .await
        .expect("two days go by");
    harness
        .feed(HOSPITAL.0, HOSPITAL.1, &patient(HOSPITAL.1, None))
        .await;
    let journal = journal_of(store).await;
    let watching = tokio::spawn(standing::watch(store.clone(), journal));
    // The first look forgets what is past its time, so no clock is needed.
    while count(store, "erased_number").await > 1 && !watching.is_finished() {}
    assert!(!watching.is_finished(), "the store is whole");
    watching.abort();
    let answer = harness
        .feed(HOSPITAL.0, HOSPITAL.1, &patient(HOSPITAL.1, None))
        .await;
    assert_eq!(ERASED, answer.issue().1, "the one that is sent still stays");
    feed(&harness, SECOND, None, None).await;
}

#[tokio::test]
async fn a_server_with_another_key_for_the_numbers_is_refused() {
    if !e2e_enabled() {
        return;
    }
    let harness = refusing(synthetic_seeds()).await;
    let store = &harness.store;
    feed(&harness, HOSPITAL, None, None).await;
    let asked = asked(store, HOSPITAL).await;
    erased(store, &asked).await.expect("erased");
    let dir = tempfile::tempdir().expect("a directory");
    let mut other = journal_settings(dir.path());
    other.number_key =
        SealingKey::from_base64("AQEBAQEBAQEBAQEBAQEBAQEBAQEBAQEBAQEBAQEBAQE=").expect("a key");
    let other = Journal::open(&other).expect("the journal opens");
    let refused = standing::admitted(store, Some(&other)).await;
    assert!(
        matches!(&refused, Err(JournalError::NumberKey)),
        "{refused:?}"
    );
    anew(store, Some(&other)).await.expect("a new one begins");
    standing::admitted(store, Some(&other))
        .await
        .expect("it is served");
    assert_eq!(0, count(store, "erased_number").await, "none can be held");
}

#[tokio::test]
async fn an_iti_93_message_loses_the_erased_identity_alone() {
    if !e2e_enabled() {
        return;
    }
    let harness = refusing(with_master()).await;
    let store = &harness.store;
    let created = |second: &str| {
        bundle(
            "Create",
            &[
                ("ex-patient-create1", FIRST),
                ("ex-patient-create2", second),
            ],
        )
    };
    let answer = registry::feed(&harness, &created(registry::SECOND), FHIR_JSON).await;
    created_both(&answer);
    let asked = asked(store, (MASTER, FIRST, "")).await;
    erased(store, &asked).await.expect("erased");

    let another = "3f0c2a5e-0000-4000-8000-000000000003";
    let answer = registry::feed(&harness, &created(another), FHIR_JSON).await;
    assert_eq!(
        vec![
            (
                entry(0),
                String::from("business-rule"),
                format!("422: {ERASED}"),
            ),
            (
                format!("{}.resource.link[0]", entry(1)),
                String::from("not-supported"),
                RELATIVE.to_owned(),
            ),
        ],
        refused(&answer),
        "PMIR 1.6.0 §2:3.93.4.2.2"
    );
    let back = registry::read_patient(&harness, FIRST).await;
    assert_eq!(StatusCode::NOT_FOUND, back.status, "{}", back.body);
    let taken = registry::read_patient(&harness, another).await;
    assert_eq!(StatusCode::OK, taken.status, "{}", taken.body);
    assert!(sent_again(store).await);
}

#[tokio::test]
async fn a_returned_pseudonym_brings_no_erased_patient_back() {
    if !e2e_enabled() {
        return;
    }
    let harness = refusing(synthetic_seeds()).await;
    let store = &harness.store;
    feed(&harness, HOSPITAL, Some(81), None).await;
    let value = with_pseudonym(store).await;
    let mut asked = asked(store, HOSPITAL).await;
    asked.pseudonyms_settled = true;
    erased(store, &asked).await.expect("erased");

    let national = bsn(81);
    for (system, number) in [(HOSPITAL.0, HOSPITAL.1), (BSN_SYSTEM, national.expose())] {
        let refused = give(store, &returned(value, system, number), &context()).await;
        assert!(
            matches!(&refused, Err(ReturnError::NoPatient)),
            "{system}: {refused:?}"
        );
    }
    for table in ["person", "pseudonym", "source_record"] {
        assert_eq!(0, count(store, table).await, "{table}");
    }
}

#[tokio::test]
async fn the_pseudonym_of_an_erased_patient_is_given_to_nobody() {
    if !e2e_enabled() {
        return;
    }
    let harness = refusing(synthetic_seeds()).await;
    let store = &harness.store;
    feed(&harness, HOSPITAL, None, None).await;
    let value = with_pseudonym(store).await;
    let mut asked = asked(store, HOSPITAL).await;
    asked.pseudonyms_settled = true;
    erased(store, &asked).await.expect("erased");
    sqlx::raw_sql("UPDATE pix.erased_number SET erased_on = erased_on - 2")
        .execute(store.pool())
        .await
        .expect("two days go by");
    let journal = journal_of(store).await;
    let watching = tokio::spawn(standing::watch(store.clone(), journal));
    // The number lapses, and the pseudonym does not: the record under it can last.
    while count(store, "erased_number").await > 1 && !watching.is_finished() {}
    watching.abort();

    feed(&harness, SECOND, None, None).await;
    let refused = give(store, &returned(value, SECOND.0, SECOND.1), &context()).await;
    assert!(matches!(&refused, Err(ReturnError::Erased)), "{refused:?}");
    assert_eq!(0, count(store, "pseudonym").await);
    let other = returned(
        Uuid::from_u128(0x5f0c_2a9e_0000_4000_8000_0000_0000_1352),
        SECOND.0,
        SECOND.1,
    );
    give(store, &other, &context()).await.expect("another one");
}

#[tokio::test]
async fn a_number_lapses_also_beside_a_journal_that_is_not_whole() {
    if !e2e_enabled() {
        return;
    }
    let harness = refusing(synthetic_seeds()).await;
    let store = &harness.store;
    feed(&harness, HOSPITAL, None, None).await;
    let asked = asked(store, HOSPITAL).await;
    erased(store, &asked).await.expect("erased");
    sqlx::raw_sql("UPDATE pix.erased_number SET erased_on = erased_on - 2")
        .execute(store.pool())
        .await
        .expect("two days go by");
    let lost = tempfile::tempdir().expect("an empty directory");
    let journal = Journal::open(&journal_settings(lost.path())).expect("the journal opens");
    let refused = standing::admitted(store, Some(&journal)).await;
    assert!(
        matches!(&refused, Err(JournalError::Behind(1))),
        "{refused:?}"
    );
    let watching = tokio::spawn(standing::watch(store.clone(), journal));
    while count(store, "erased_number").await > 0 && !watching.is_finished() {}
    assert!(!watching.is_finished(), "a server that serves goes on");
    watching.abort();
}

#[tokio::test]
async fn a_trace_does_not_name_the_act_it_comes_from() {
    if !e2e_enabled() {
        return;
    }
    let harness = refusing(synthetic_seeds()).await;
    let store = &harness.store;
    feed(&harness, HOSPITAL, None, None).await;
    let asked = asked(store, HOSPITAL).await;
    erased(store, &asked).await.expect("erased");
    let instants: Vec<String> = sqlx::query_scalar(
        "SELECT column_name::text FROM information_schema.columns
         WHERE table_schema = 'pix' AND table_name = 'erased_number'
           AND data_type LIKE 'time%'",
    )
    .fetch_all(store.pool())
    .await
    .expect("the columns read");
    assert_eq!(Vec::<String>::new(), instants, "days alone");
}
