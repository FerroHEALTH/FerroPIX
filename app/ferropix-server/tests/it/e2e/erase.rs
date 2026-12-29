// SPDX-FileCopyrightText: Cadasto B.V.
// SPDX-License-Identifier: BUSL-1.1

//! The erasure of a record (#1352), behind `FERROPIX_E2E`: nothing of it is left in any
//! table, the person is what the other records make of them, and what must not be erased
//! is not (GDPR Art. 17(1) and (3), 18(1); how an index erases is our own design).
//!
//! Every name, date and identifier is synthetic.

use ferropix_server::feed::erase::{EraseError, Erased, Erasure, Ground, erase};
use ferropix_server::store::Store;
use ferropix_server::store::outbox::Wake;
use ferropix_server::store::record::RecordId;
use ferropix_testkit::containers::e2e_enabled;
use ferropix_testkit::synthetic::{HOSPITAL_DOMAIN, LABORATORY_DOMAIN, PRACTICE_DOMAIN};
use fhir_types::codec::Value as Document;
use uuid::Uuid;

use super::decisions::fed;
use super::feed_sender::{context, feeding, subscribe};
use super::merges::{merge, preview};
use super::pixm::{Harness, synthetic_seeds};
use super::undone::{merge_of, owner, undo};
use super::{BSN_SYSTEM, admin, bsn};

/// The hospital's record of the patient, with a name of its own.
const HOSPITAL: (&str, &str, &str) = (HOSPITAL_DOMAIN, "HX-7701", "Wolderinkh");

/// The laboratory's record of the same patient.
const LABORATORY: (&str, &str, &str) = (LABORATORY_DOMAIN, "LX-8802", "Wolderinkl");

/// Feeds the record `value` of `system` under `family`, with the national number
/// `number` when one is given and `replaced-by` the record `by`.
async fn feed(
    harness: &Harness,
    (system, value, family): (&str, &str, &str),
    number: Option<usize>,
    by: Option<&str>,
) {
    let carried = number.map_or_default(|index| {
        let number = bsn(index);
        format!(
            r#",{{"system":"{BSN_SYSTEM}","value":"{}"}}"#,
            number.expose()
        )
    });
    let replaced = by.map_or_default(|by| {
        format!(
            r#","active":false,"link":[{{"type":"replaced-by","other":{{"identifier":{{"system":"{system}","value":"{by}"}}}}}}]"#
        )
    });
    let patient: Document = serde_json::from_str(&format!(
        r#"{{"resourceType":"Patient","identifier":[{{"system":"{system}","value":"{value}"}}{carried}],"name":[{{"family":"{family}","given":["Mira"]}}],"gender":"female","birthDate":"1966-08-17"{replaced}}}"#
    ))
    .expect("a patient");
    fed(harness, system, value, &patient).await;
}

/// The id and the version of the record `value`.
async fn record(store: &Store, value: &str) -> (Uuid, i32) {
    sqlx::query_as("SELECT id, head_version FROM pix.source_record WHERE identifier_value = $1")
        .bind(value)
        .fetch_one(store.pool())
        .await
        .expect("the record")
}

/// The erasure of the record `value` of `system`, as it is now.
async fn asked(store: &Store, (system, value, _): (&str, &str, &str)) -> Erasure {
    let (id, version) = record(store, value).await;
    Erasure {
        system: system.to_owned(),
        record: RecordId::from_uuid(id),
        version,
        ground: Ground::Unlawful,
        case_number: String::from("case-1"),
        pseudonyms_settled: false,
    }
}

/// Erases as `asked` and commits.
async fn erased(store: &Store, asked: &Erasure) -> Result<Erased, EraseError> {
    let (transaction, done) = erase(store, asked, &context()).await?;
    transaction.commit().await.expect("the erasure commits");
    Ok(done)
}

/// The tables with a row that holds one of `values`, those of the audit trail left out.
async fn holding(harness: &Harness, values: &[&str]) -> Vec<String> {
    let owner = admin(harness.postgres()).await;
    let tables: Vec<String> = sqlx::query_scalar(
        "SELECT relname::text FROM pg_class
         WHERE relnamespace = 'pix'::regnamespace AND relkind IN ('r', 'p')
           AND relname NOT IN ('audit_outbox', 'audit_quarantine') ORDER BY relname",
    )
    .fetch_all(&owner)
    .await
    .expect("the tables");
    let mut found = Vec::new();
    for table in tables {
        let held: bool = sqlx::query_scalar(sqlx::AssertSqlSafe(format!(
            "SELECT EXISTS (SELECT 1 FROM pix.{table} t, unnest($1::text[]) v
                            WHERE position(lower(v) IN lower(to_jsonb(t)::text)) > 0)"
        )))
        .bind(values)
        .fetch_one(&owner)
        .await
        .expect("the table reads");
        if held {
            found.push(table);
        }
    }
    found
}

/// How many rows `table` holds.
async fn count(store: &Store, table: &str) -> i64 {
    sqlx::query_scalar(sqlx::AssertSqlSafe(format!(
        "SELECT count(*) FROM pix.{table}"
    )))
    .fetch_one(store.pool())
    .await
    .expect("the table counts")
}

/// The id of the person of `record`.
async fn person_of(harness: &Harness, (system, value, _): (&str, &str, &str)) -> String {
    owner(harness, system, value).await[0]
        .trim_start_matches("Patient/")
        .to_owned()
}

#[tokio::test]
async fn the_last_record_takes_the_person_and_leaves_nothing_in_any_table() {
    if !e2e_enabled() {
        return;
    }
    let harness = Harness::start(synthetic_seeds()).await;
    let store = &harness.store;
    feed(&harness, HOSPITAL, Some(81), None).await;
    feed(
        &harness,
        (HOSPITAL.0, HOSPITAL.1, "Oldenamex"),
        Some(81),
        None,
    )
    .await;
    let person = person_of(&harness, HOSPITAL).await;
    let asked = asked(store, HOSPITAL).await;
    let done = erased(store, &asked).await.expect("erased");
    assert_eq!((1, 1), (done.records, done.persons));
    let id = asked.record.uuid().to_string();
    let values = [
        HOSPITAL.1,
        HOSPITAL.2,
        "Oldenamex",
        "1966-08-17",
        &id,
        &person,
    ];
    assert_eq!(Vec::<String>::new(), holding(&harness, &values).await);
    for table in [
        "source_record",
        "source_record_version",
        "carried_identifier",
        "record_block",
    ] {
        assert_eq!(0, count(store, table).await, "{table}");
    }
    for table in ["link", "person", "person_served", "person_search_key"] {
        assert_eq!(0, count(store, table).await, "{table}");
    }
    assert_eq!(1, count(store, "erasure").await, "the act stays");
}

#[tokio::test]
async fn a_person_of_two_sources_is_what_the_other_source_sent() {
    if !e2e_enabled() {
        return;
    }
    let harness = Harness::start(synthetic_seeds()).await;
    feed(&harness, LABORATORY, Some(81), None).await;
    feed(&harness, HOSPITAL, Some(81), None).await;
    let person = person_of(&harness, HOSPITAL).await;
    assert_eq!(person, person_of(&harness, LABORATORY).await, "one person");
    let versions = record(&harness.store, LABORATORY.1).await;
    let asked = asked(&harness.store, HOSPITAL).await;
    let done = erased(&harness.store, &asked).await.expect("erased");
    assert_eq!((1, 0), (done.records, done.persons));
    let id = asked.record.uuid().to_string();
    let values = [HOSPITAL.1, HOSPITAL.2, &id];
    assert_eq!(Vec::<String>::new(), holding(&harness, &values).await);
    assert_eq!(
        person,
        person_of(&harness, LABORATORY).await,
        "the same person"
    );
    assert_eq!(versions, record(&harness.store, LABORATORY.1).await);
    let served: Uuid = sqlx::query_scalar("SELECT record_id FROM pix.person_served")
        .fetch_one(harness.store.pool())
        .await
        .expect("one person is served");
    assert_eq!(versions.0, served);
    let evidence: i64 = sqlx::query_scalar("SELECT count(evidence) FROM pix.link")
        .fetch_one(harness.store.pool())
        .await
        .expect("the links read");
    assert_eq!(0, evidence, "a link that stays holds no value of both");
}

#[tokio::test]
async fn a_record_its_source_replaced_goes_with_the_survivor_and_not_alone() {
    if !e2e_enabled() {
        return;
    }
    let harness = Harness::start(synthetic_seeds()).await;
    let replaced = (HOSPITAL_DOMAIN, "HX-7702", "Verzingax");
    feed(&harness, HOSPITAL, None, None).await;
    feed(&harness, replaced, None, None).await;
    feed(&harness, replaced, None, Some(HOSPITAL.1)).await;
    let alone = asked(&harness.store, replaced).await;
    let survivor = record(&harness.store, HOSPITAL.1).await.0;
    let refused = erased(&harness.store, &alone).await;
    assert!(
        matches!(&refused, Err(EraseError::Replaced(by)) if by.uuid() == survivor),
        "{refused:?}"
    );
    let whole = asked(&harness.store, HOSPITAL).await;
    let done = erased(&harness.store, &whole).await.expect("erased");
    assert_eq!(2, done.records);
    let ids = [alone.record, whole.record].map(|record| record.uuid().to_string());
    let values = [
        HOSPITAL.1, HOSPITAL.2, replaced.1, replaced.2, &ids[0], &ids[1],
    ];
    assert_eq!(Vec::<String>::new(), holding(&harness, &values).await);
    assert_eq!(0, count(&harness.store, "merge").await);
}

/// Two patients of the hospital, a steward's merge of the second into the first, and
/// the merged person.
async fn merged(harness: &Harness, second: (&str, &str, &str)) -> String {
    feed(harness, HOSPITAL, None, None).await;
    feed(harness, second, None, None).await;
    let survivor = person_of(harness, HOSPITAL).await;
    let taken = person_of(harness, second).await;
    assert_ne!(survivor, taken, "two persons");
    let seen = preview(harness, &survivor, &taken).await;
    let answer = merge(harness, &seen).await;
    assert!(answer.status.is_success(), "{}", answer.body);
    taken
}

#[tokio::test]
async fn a_merge_of_a_steward_leaves_the_record_it_did_not_erase() {
    if !e2e_enabled() {
        return;
    }
    let harness = Harness::start(synthetic_seeds()).await;
    let second = (PRACTICE_DOMAIN, "PX-9903", "Zandvlietx");
    merged(&harness, second).await;
    let survivor = person_of(&harness, HOSPITAL).await;
    let asked = asked(&harness.store, second).await;
    let done = erased(&harness.store, &asked).await.expect("erased");
    assert_eq!((1, 0), (done.records, done.persons));
    let id = asked.record.uuid().to_string();
    let values = [second.1, second.2, &id];
    assert_eq!(Vec::<String>::new(), holding(&harness, &values).await);
    assert_eq!(survivor, person_of(&harness, HOSPITAL).await);
}

#[tokio::test]
async fn an_undone_merge_keeps_the_other_person_and_the_history_of_none() {
    if !e2e_enabled() {
        return;
    }
    let harness = Harness::start(synthetic_seeds()).await;
    let second = (PRACTICE_DOMAIN, "PX-9903", "Zandvlietx");
    let taken = merged(&harness, second).await;
    let survivor = person_of(&harness, HOSPITAL).await;
    undo(&harness, &merge_of(&harness, &taken).await).await;
    let kept = record(&harness.store, second.1).await;
    let asked = asked(&harness.store, HOSPITAL).await;
    let done = erased(&harness.store, &asked).await.expect("erased");
    assert_eq!((1, 1), (done.records, done.persons));
    let id = asked.record.uuid().to_string();
    let values = [HOSPITAL.1, HOSPITAL.2, &id, &survivor];
    assert_eq!(Vec::<String>::new(), holding(&harness, &values).await);
    assert_eq!(taken, person_of(&harness, second).await);
    assert_eq!(kept, record(&harness.store, second.1).await);
}

#[tokio::test]
async fn a_held_record_a_read_that_is_old_and_another_domain_erase_nothing() {
    if !e2e_enabled() {
        return;
    }
    let harness = Harness::start(synthetic_seeds()).await;
    let store = &harness.store;
    feed(&harness, HOSPITAL, None, None).await;
    let now = asked(store, HOSPITAL).await;
    let old = Erasure {
        version: now.version.saturating_sub(1),
        ..now.clone()
    };
    assert!(matches!(erased(store, &old).await, Err(EraseError::Stale)));
    let other = Erasure {
        system: LABORATORY_DOMAIN.to_owned(),
        ..now.clone()
    };
    assert!(matches!(
        erased(store, &other).await,
        Err(EraseError::NotFound)
    ));
    sqlx::query("INSERT INTO pix.record_hold (record_id, case_number, held_by) VALUES ($1, 'claim-1', 'admin')")
        .bind(now.record.uuid())
        .execute(store.pool())
        .await
        .expect("the hold stands");
    assert!(matches!(erased(store, &now).await, Err(EraseError::Held)));
    let direct = sqlx::query("SELECT pix.erase(ARRAY[$1], '{}', '{}')")
        .bind(now.record.uuid())
        .execute(store.pool())
        .await;
    assert!(direct.is_err(), "the function refuses a held record itself");
    assert_eq!(1, count(store, "source_record").await);
    assert_eq!(0, count(store, "erasure").await);
}

#[tokio::test]
async fn a_person_with_a_pseudonym_goes_when_the_records_under_it_are_dealt_with() {
    if !e2e_enabled() {
        return;
    }
    let harness = Harness::start(synthetic_seeds()).await;
    let store = &harness.store;
    feed(&harness, HOSPITAL, None, None).await;
    let value: Uuid = sqlx::query_scalar(
        "WITH d AS (
             INSERT INTO pix.pseudonym_domain (namespace, name)
             VALUES ('urn:oid:2.999.77', 'Research') RETURNING id
         )
         INSERT INTO pix.pseudonym (person_id, domain_id, value)
         SELECT p.id, d.id, uuidv4() FROM pix.person p, d RETURNING value",
    )
    .fetch_one(store.pool())
    .await
    .expect("a pseudonym");
    let mut asked = asked(store, HOSPITAL).await;
    let refused = erased(store, &asked).await;
    assert!(
        matches!(&refused, Err(EraseError::Pseudonyms(names)) if names == &["Research"]),
        "{refused:?}"
    );
    asked.pseudonyms_settled = true;
    erased(store, &asked).await.expect("erased");
    let value = value.to_string();
    assert_eq!(Vec::<String>::new(), holding(&harness, &[&value]).await);
}

#[tokio::test]
async fn a_waiting_message_is_withdrawn_and_the_person_who_stays_is_told_of_again() {
    if !e2e_enabled() {
        return;
    }
    let harness = Harness::start(synthetic_seeds()).await;
    feed(&harness, LABORATORY, Some(81), None).await;
    feed(&harness, HOSPITAL, Some(81), None).await;
    let store = feeding(&harness, 3, &Wake::default());
    subscribe(&store, "Patient", "https://subscriber.example.org/pmir").await;
    let context = context();
    let person = person_of(&harness, HOSPITAL).await;
    let person = Uuid::parse_str(&person).expect("a UUID");
    let mut connection = store.pool().acquire().await.expect("a connection");
    let change = ferropix_server::feed::announce::Change::Updated(
        ferropix_server::store::record::PersonId::from_uuid(person),
    );
    ferropix_server::feed::announce::announce(&mut connection, &store, &[change])
        .await
        .expect("a message waits");
    drop(connection);
    let asked = asked(&store, HOSPITAL).await;
    let (transaction, done) = erase(&store, &asked, &context).await.expect("erased");
    transaction.commit().await.expect("commits");
    assert_eq!(1, done.messages);
    let waiting =
        ferropix_server::store::outbox::claim(&store, 10, ferropix_server::store::outbox::LEASE)
            .await
            .expect("the outbox reads");
    assert_eq!(1, waiting.len(), "the person as they are now");
    let payload = secrecy::ExposeSecret::expose_secret(&waiting[0].payload);
    assert!(payload.contains(LABORATORY.1) && !payload.contains(HOSPITAL.1));
    assert!(!payload.contains(HOSPITAL.2));
}

#[tokio::test]
async fn a_subscription_that_names_the_number_refuses_the_erasure() {
    if !e2e_enabled() {
        return;
    }
    let harness = Harness::start(synthetic_seeds()).await;
    feed(&harness, HOSPITAL, None, None).await;
    let store = feeding(&harness, 3, &Wake::default());
    let criteria = format!("Patient?identifier={}|{}", HOSPITAL.0, HOSPITAL.1);
    subscribe(&store, &criteria, "https://subscriber.example.org/pmir").await;
    let asked = asked(&store, HOSPITAL).await;
    let refused = erased(&store, &asked).await;
    assert!(
        matches!(&refused, Err(EraseError::Named(tables)) if tables == &["subscription"]),
        "{refused:?}"
    );
    assert_eq!(1, count(&store, "source_record").await, "nothing went");
}

#[tokio::test]
async fn a_feed_that_waits_for_the_erasure_brings_no_version_back() {
    if !e2e_enabled() {
        return;
    }
    let harness = Harness::start(synthetic_seeds()).await;
    feed(&harness, HOSPITAL, None, None).await;
    let asked = asked(&harness.store, HOSPITAL).await;
    let (transaction, _) = erase(&harness.store, &asked, &context())
        .await
        .expect("erased");
    let waits = async {
        let blocked = "SELECT EXISTS (SELECT 1 FROM pg_locks WHERE NOT granted)";
        while !sqlx::query_scalar::<_, bool>(blocked)
            .fetch_one(harness.store.pool())
            .await
            .expect("the locks read")
        {
            tokio::task::yield_now().await;
        }
        transaction.commit().await.expect("commits");
    };
    let again = (HOSPITAL.0, HOSPITAL.1, "Newnamex");
    tokio::join!(feed(&harness, again, None, None), waits);
    let (id, version) = record(&harness.store, HOSPITAL.1).await;
    assert_ne!(asked.record.uuid(), id, "a record of its own");
    assert_eq!(1, version);
    let old = asked.record.uuid().to_string();
    let left = holding(&harness, &[HOSPITAL.2, &old]).await;
    assert_eq!(Vec::<String>::new(), left);
}

#[tokio::test]
async fn the_history_is_write_once_for_every_other_statement() {
    if !e2e_enabled() {
        return;
    }
    let harness = Harness::start(synthetic_seeds()).await;
    feed(&harness, HOSPITAL, None, None).await;
    let mut connection = harness.store.pool().acquire().await.expect("a connection");
    sqlx::query("SET pix.erasing = 'on'")
        .execute(&mut *connection)
        .await
        .expect("any role sets it");
    let deleted = sqlx::query("DELETE FROM pix.source_record_version")
        .execute(&mut *connection)
        .await;
    assert!(deleted.is_err(), "the server's role deletes no version");
    let owner = admin(harness.postgres()).await;
    let deleted = sqlx::query("DELETE FROM pix.source_record_version")
        .execute(&owner)
        .await;
    assert!(deleted.is_err(), "nor does the owner outside an erasure");
}
