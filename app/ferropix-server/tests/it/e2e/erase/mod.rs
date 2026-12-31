// SPDX-FileCopyrightText: Cadasto B.V.
// SPDX-License-Identifier: BUSL-1.1

//! The erasure of a record (#1352), behind `FERROPIX_E2E`: nothing of it is left in any
//! table, the person is what the other records make of them, and what must not be erased
//! is not (GDPR Art. 17(1) and (3), 18(1); how an index erases is our own design).
//!
//! Every name, date and identifier is synthetic.

use std::path::Path;

use ferropix_server::config::section::db::SealingKey;
use ferropix_server::config::section::erasure::ErasureSettings;
use ferropix_server::feed::erase::journal::Journal;
use ferropix_server::feed::erase::standing::{self, AnewError};
use ferropix_server::feed::erase::{EraseError, Erased, Erasure, Ground, erase, reach};
use ferropix_server::store::Store;
use ferropix_server::store::record::RecordId;
use ferropix_testkit::containers::e2e_enabled;
use ferropix_testkit::synthetic::{HOSPITAL_DOMAIN, LABORATORY_DOMAIN, PRACTICE_DOMAIN};
use fhir_types::codec::Value as Document;
use uuid::Uuid;

use super::decisions::{fed, patient};
use super::feed_sender::context;
use super::merges::{merge, preview};
use super::pixm::{Harness, synthetic_seeds};
use super::undone::{merge_of, owner, undo};
use super::{BSN_SYSTEM, admin, bsn};

mod accepted;
mod asked;
mod doubtful;
mod ending;
mod raced;
mod refused;
mod restored;
mod told;
mod values;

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

/// Feeds the laboratory's record and the hospital's as one person, each then under a
/// name of its own: two Sources join by a number only where they state one name.
async fn both(harness: &Harness) {
    for (system, value, _) in [LABORATORY, HOSPITAL] {
        feed(harness, (system, value, "Eerstenamx"), Some(81), None).await;
    }
    for own in [LABORATORY, HOSPITAL] {
        feed(harness, own, Some(81), None).await;
    }
    let person = person_of(harness, HOSPITAL).await;
    assert_eq!(person, person_of(harness, LABORATORY).await, "one person");
}

/// The id and the version of the record `value`.
async fn record(store: &Store, value: &str) -> (Uuid, i32) {
    sqlx::query_as("SELECT id, head_version FROM pix.source_record WHERE identifier_value = $1")
        .bind(value)
        .fetch_one(store.pool())
        .await
        .expect("the record")
}

/// The body that answers for the records of every domain of the cases.
const BODY: &str = "Synthetic Hospital";

/// The erasure of the record `value` of `system`, with what goes with it now.
pub(super) async fn asked(store: &Store, (system, value, _): (&str, &str, &str)) -> Erasure {
    let record = RecordId::from_uuid(record(store, value).await.0);
    let goes = reach::goes(store, system, record).await.expect("it goes");
    sqlx::query("UPDATE pix.identifier_domain SET answered_by = $2 WHERE system = $1")
        .bind(system)
        .bind(BODY)
        .execute(store.pool())
        .await
        .expect("the domain names its body");
    Erasure {
        body: BODY.to_owned(),
        system: system.to_owned(),
        record,
        goes,
        ground: Ground::Unlawful,
        case_number: String::from("case-1"),
        pseudonyms_settled: false,
    }
}

/// The settings of a journal in `dir`, under the one key of the cases.
fn journal_settings(dir: &Path) -> ErasureSettings {
    ErasureSettings {
        journal: dir.to_owned(),
        key: SealingKey::from_base64("AAECAwQFBgcICQoLDA0ODxAREhMUFRYXGBkaGxwdHh8=")
            .expect("a key"),
        number_key: SealingKey::from_base64("Hx4dHBsaGRgXFhUUExIREA8ODQwLCgkIBwYFBAMCAQA=")
            .expect("a key"),
        keep: std::time::Duration::from_hours(24),
    }
}

/// The journal of `store`, which begins one now when it keeps none.
async fn journal_of(store: &Store) -> Journal {
    let begun = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("erasures-{}", Uuid::now_v7()));
    if kept_by(store).await.is_none() {
        std::fs::create_dir_all(&begun).expect("a directory for it");
        let journal = Journal::open(&journal_settings(&begun)).expect("the journal opens");
        anew(store, Some(&journal)).await.expect("it begins");
    }
    let kept = kept_by(store).await.expect("the store keeps a journal");
    // Named for the journal, so that a restored store finds the one it kept.
    let dir = begun.with_file_name(format!("erasures-{kept}"));
    if begun.exists() {
        std::fs::rename(&begun, &dir).expect("it gets its name");
    }
    Journal::open(&journal_settings(&dir)).expect("the journal opens")
}

/// The id of the journal `store` keeps.
async fn kept_by(store: &Store) -> Option<Uuid> {
    sqlx::query_scalar("SELECT journal FROM pix.erasure_journal")
        .fetch_one(store.pool())
        .await
        .expect("the row reads")
}

/// Has `store` begin a journal in the directory of `journal`, or keep none.
async fn anew(store: &Store, journal: Option<&Journal>) -> Result<(), AnewError> {
    let base = url::Url::parse("https://pix.example.org").expect("a URL");
    let by = ("synthetic-administrator", "a synthetic reason");
    standing::anew((store, journal), &base, by, true, &mut |_line| {}).await
}

/// Erases as `asked` and commits.
pub(super) async fn erased(store: &Store, asked: &Erasure) -> Result<Erased, EraseError> {
    let journal = journal_of(store).await;
    let erasing = erase(store, asked, &context()).await?;
    let done = erasing.done();
    erasing.lined(&journal).await?.commit().await?;
    Ok(done)
}

/// The tables with a row that holds one of `values`, those of the audit trail left out.
async fn holding(harness: &Harness, values: &[&str]) -> Vec<String> {
    held_in(&admin(harness.postgres()).await, values).await
}

/// The tables `owner` reads with a row that holds one of `values`.
async fn held_in(owner: &sqlx::PgPool, values: &[&str]) -> Vec<String> {
    let tables: Vec<String> = sqlx::query_scalar(
        "SELECT relname::text FROM pg_class
         WHERE relnamespace = 'pix'::regnamespace AND relkind IN ('r', 'p')
           AND relname NOT IN ('audit_outbox', 'audit_quarantine') ORDER BY relname",
    )
    .fetch_all(owner)
    .await
    .expect("the tables");
    let mut found = Vec::new();
    for table in tables {
        let held: bool = sqlx::query_scalar(sqlx::AssertSqlSafe(format!(
            "SELECT EXISTS (SELECT 1 FROM pix.{table} t, unnest($1::text[]) v
                            WHERE position(lower(v) IN lower(to_jsonb(t)::text)) > 0)"
        )))
        .bind(values)
        .fetch_one(owner)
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
    both(&harness).await;
    let person = person_of(&harness, HOSPITAL).await;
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
    let alone = record(&harness.store, replaced.1).await.0;
    let whole = asked(&harness.store, HOSPITAL).await;
    let survivor = record(&harness.store, HOSPITAL.1).await.0;
    let one = Erasure {
        record: RecordId::from_uuid(alone),
        ..whole.clone()
    };
    let refused = erased(&harness.store, &one).await;
    assert!(
        matches!(&refused, Err(EraseError::Replaced(by)) if by.uuid() == survivor),
        "{refused:?}"
    );
    let done = erased(&harness.store, &whole).await.expect("erased");
    assert_eq!(2, done.records);
    let ids = [alone, survivor].map(|record| record.to_string());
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
    let mut old = now.clone();
    for version in old.goes.records.values_mut() {
        *version = version.saturating_sub(1);
    }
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

#[tokio::test]
async fn a_message_that_waits_under_the_number_goes_with_the_record() {
    if !e2e_enabled() {
        return;
    }
    let harness = Harness::start(synthetic_seeds()).await;
    let store = &harness.store;
    feed(&harness, HOSPITAL, Some(81), None).await;
    let other = patient(HOSPITAL.0, HOSPITAL.1, "Verschuur", "Ilse", "1990-11-30");
    let answer = harness.feed(HOSPITAL.0, HOSPITAL.1, &other).await;
    assert_eq!(422, answer.status.as_u16(), "{}", answer.body);
    let tables = ["holder_question", "waiting_message"];
    for table in tables {
        assert_eq!(1, count(store, table).await, "{table}");
    }
    let asked = asked(store, HOSPITAL).await;
    erased(store, &asked).await.expect("erased");
    for table in tables {
        assert_eq!(0, count(store, table).await, "{table}");
    }
}
