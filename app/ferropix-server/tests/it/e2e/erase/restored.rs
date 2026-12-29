// SPDX-FileCopyrightText: Cadasto B.V.
// SPDX-License-Identifier: BUSL-1.1

//! A store restored from a backup made before an erasure (#1353): it is not served
//! before the journal's erasures are done again, and what the journal cannot decide is
//! a person's (GDPR Art. 17 and 32(1)(c); how a replay works is our own design).
//!
//! Each backup is a `pg_dump` and a `pg_restore` of the store.

use std::collections::BTreeSet;
use std::sync::Arc;

use ferrohealth_telemetry::section::TelemetrySection;
use ferrohealth_telemetry::telemetry::{Service, Telemetry};
use ferropix_server::config::section::db::SealingKey;
use ferropix_server::feed::erase::journal::{Journal, JournalError};
use ferropix_server::feed::erase::replay::{self, Order, ReplayError};
use ferropix_server::feed::erase::standing::{self, AnewError};
use ferropix_server::serve::{ServeError, serve_settings};
use ferropix_server::store::outbox::Wake;
use ferropix_server::store::{Job, Store};
use ferropix_testkit::containers::{e2e_enabled, postgres};

use super::{
    EraseError, HOSPITAL, HOSPITAL_DOMAIN, Harness, Uuid, asked, both, count, erased, feed,
    held_in, journal_of, journal_settings, person_of, synthetic_seeds,
};
use crate::auth::Issuer;
use crate::e2e::backup::{Kept, NUMBER, page, shell};
use crate::e2e::feed_sender::{feeding, subscribe};
use crate::e2e::{app_role, fresh_key, settings};
use crate::support::Secrets;

/// A second patient of the hospital.
const SECOND: (&str, &str, &str) = (HOSPITAL_DOMAIN, "HX-7702", "Verzingax");

/// A server with a store, and what opens a copy of it.
struct Site {
    harness: Harness,
    url: String,
    key: SealingKey,
}

impl Site {
    async fn start() -> Self {
        let postgres = postgres().await.expect("PostgreSQL starts");
        let url = app_role(&postgres).await;
        let key = fresh_key();
        let seeds = synthetic_seeds();
        let store = Store::start(&settings(&url, &key, true), &seeds, Job::Migrate)
            .await
            .expect("the store starts");
        let harness = Box::pin(Harness::serving(
            (postgres, None),
            (store, false),
            seeds,
            |_settings| {},
        ))
        .await;
        Self { harness, url, key }
    }

    /// The store, as the server has it.
    fn store(&self) -> &Store {
        &self.harness.store
    }

    /// Backs the store up, restores the backup beside it and opens that one.
    async fn night(&self) -> Store {
        let script = r#"
            psql "$ADMIN_URL" -v ON_ERROR_STOP=1 -c 'CREATE DATABASE night'
            pg_dump --format=custom "${ADMIN_URL%/postgres}/ferropix" |
              pg_restore --single-transaction --dbname="${ADMIN_URL%/postgres}/night""#;
        let (code, said) = shell(self.harness.postgres(), script).await;
        assert_eq!(Some(0), code, "the backup restores: {said}");
        let url = self.url.replacen("/ferropix?", "/night?", 1);
        Store::connect(&settings(&url, &self.key, true))
            .await
            .expect("the restored store opens")
    }
}

/// Replays `journal` on `store` with `again` and `leave`, and returns how many lines are
/// owed still and what was said of each.
async fn replayed(
    (store, journal): (&Store, &Journal),
    apply: bool,
    again: &[u64],
    leave: &[u64],
) -> (u64, Vec<String>) {
    let set = |lines: &[u64]| lines.iter().copied().collect::<BTreeSet<u64>>();
    let order =
        Order::new("synthetic-administrator", apply, set(again), set(leave)).expect("an order");
    let base = url::Url::parse("https://pix.example.org").expect("a URL");
    let mut said = Vec::new();
    let owed = replay::run(store, journal, &base, &order, &mut |line| said.push(line))
        .await
        .expect("the replay runs");
    (owed, said)
}

/// Holds that `store` lacks the lines after `number` of `journal`.
async fn assert_lacks_after(store: &Store, journal: &Journal, number: u64) {
    let refused = standing::admitted(store, Some(journal)).await;
    assert!(
        matches!(&refused, Err(JournalError::Restored { store, .. }) if *store == number),
        "{refused:?}"
    );
}

/// Writes a version of the record `value` in `store`, as a source that sends it does.
async fn sent_again(store: &Store, value: &str) {
    sqlx::raw_sql(sqlx::AssertSqlSafe(format!(
        "WITH next AS (
             INSERT INTO pix.source_record_version (record_id, version, demographics, channel)
             SELECT v.record_id, v.version + 1, v.demographics, v.channel
             FROM pix.source_record r
             JOIN pix.source_record_version v ON v.record_id = r.id AND v.version = r.head_version
             WHERE r.identifier_value = '{value}' RETURNING record_id, version)
         UPDATE pix.source_record r SET head_version = n.version FROM next n WHERE r.id = n.record_id"
    )))
    .execute(store.pool())
    .await
    .expect("a version is written");
}

#[tokio::test]
async fn a_store_restored_by_the_book_is_served_once_it_is_erased_again() {
    if !e2e_enabled() {
        return;
    }
    let page = page();
    let kept = Kept::start().await;
    let patient = (HOSPITAL_DOMAIN, NUMBER, "Wolderínk");
    let journal = journal_of(&kept.harness.store).await;
    let (dumped, said) = kept.run(&page.whole).await;
    assert!(dumped, "the backup: {said}");
    let mut asked = asked(&kept.harness.store, patient).await;
    asked.pseudonyms_settled = true;
    let person = person_of(&kept.harness, patient).await;
    erased(&kept.harness.store, &asked).await.expect("erased");
    let lost = kept.thrown_away(&page.create).await;
    let (code, said) = shell(&lost.postgres, &page.restore).await;
    assert_eq!(Some(0), code, "the restore: {said}");

    let issuer = Issuer::start().await;
    let mut served = crate::auth::settings(&issuer, &Secrets::new());
    served.db = settings(&lost.url, &lost.key, true);
    served.domains = synthetic_seeds();
    let telemetry = Telemetry::new(
        &TelemetrySection::default(),
        Service::new("ferropix", "0.0.0"),
    )
    .expect("the telemetry");
    // The configuration names no journal: the store knows by itself that it keeps one.
    let refused = Box::pin(serve_settings(served, Arc::new(telemetry))).await;
    assert!(
        matches!(&refused, Err(ServeError::Erasures(JournalError::NotNamed))),
        "{refused:?}"
    );

    let store = Store::connect(&settings(&lost.url, &lost.key, true))
        .await
        .expect("the store opens");
    assert_lacks_after(&store, &journal, 0).await;
    let (owed, said) = replayed((&store, &journal), false, &[], &[]).await;
    assert_eq!(1, owed, "{said:?}");
    assert!(said[1].contains("would be erased: 1 record(s)"), "{said:?}");
    assert_eq!(1, count(&store, "source_record").await, "it only looked");
    let (owed, said) = replayed((&store, &journal), true, &[], &[]).await;
    assert_eq!(0, owed, "{said:?}");
    standing::admitted(&store, Some(&journal))
        .await
        .expect("the store is served");
    let id = asked.record.uuid().to_string();
    let left = held_in(store.pool(), &[NUMBER, "Wolder", &id, &person]).await;
    assert_eq!(Vec::<String>::new(), left);
    let (acts, actor): (i64, String) =
        sqlx::query_as("SELECT count(*), min(actor) FROM pix.erasure")
            .fetch_one(store.pool())
            .await
            .expect("the act reads");
    assert_eq!(1, acts, "the act is back");
    assert_ne!(
        "synthetic-administrator", actor,
        "it names who asked for it and not who replayed it"
    );
}

#[tokio::test]
async fn a_merge_made_after_the_backup_is_not_needed_and_the_other_record_stays() {
    if !e2e_enabled() {
        return;
    }
    let site = Site::start().await;
    both(&site.harness).await;
    feed(&site.harness, SECOND, None, None).await;
    let journal = journal_of(site.store()).await;
    let night = site.night().await;
    feed(&site.harness, SECOND, None, Some(HOSPITAL.1)).await;
    let asked = asked(site.store(), HOSPITAL).await;
    let done = erased(site.store(), &asked).await.expect("erased");
    assert_eq!(2, done.records);
    let (owed, said) = replayed((&night, &journal), true, &[], &[]).await;
    assert_eq!(0, owed, "{said:?}");
    let left = held_in(night.pool(), &[HOSPITAL.1, HOSPITAL.2, SECOND.1, SECOND.2]).await;
    assert_eq!(Vec::<String>::new(), left);
    assert_eq!(1, count(&night, "source_record").await, "the laboratory's");
    assert_eq!(1, count(&night, "person_served").await);
}

#[tokio::test]
async fn what_a_source_sent_after_the_restore_is_a_persons_in_every_run() {
    if !e2e_enabled() {
        return;
    }
    let site = Site::start().await;
    feed(&site.harness, HOSPITAL, None, None).await;
    feed(&site.harness, SECOND, None, None).await;
    let journal = journal_of(site.store()).await;
    let night = site.night().await;
    for patient in [HOSPITAL, SECOND] {
        let asked = asked(site.store(), patient).await;
        erased(site.store(), &asked).await.expect("erased");
    }
    sent_again(&night, SECOND.1).await;
    for run in 1..=2 {
        let (owed, said) = replayed((&night, &journal), true, &[], &[]).await;
        assert_eq!(1, owed, "run {run}: {said:?}");
        let last = said.last().expect("an answer");
        assert!(
            last.contains("by hand") && last.contains("case-1"),
            "{last}"
        );
        assert_eq!(1, count(&night, "source_record").await, "run {run}");
        assert_lacks_after(&night, &journal, 1).await;
    }
    let (owed, said) = replayed((&night, &journal), false, &[2], &[]).await;
    assert_eq!(1, owed);
    assert!(said[1].contains("would be erased"), "{said:?}");
    let (owed, said) = replayed((&night, &journal), true, &[], &[2]).await;
    assert_eq!(0, owed, "{said:?}");
    assert_eq!(1, count(&night, "source_record").await, "it was left");
    let left: i64 = sqlx::query_scalar("SELECT count(left_by) FROM pix.erasure")
        .fetch_one(night.pool())
        .await
        .expect("the acts count");
    assert_eq!(1, left, "the act says that a person left it");
    standing::admitted(&night, Some(&journal))
        .await
        .expect("each line has its answer");
}

#[tokio::test]
async fn a_pseudonym_nobody_said_was_dealt_with_is_a_persons() {
    if !e2e_enabled() {
        return;
    }
    let site = Site::start().await;
    feed(&site.harness, HOSPITAL, None, None).await;
    let journal = journal_of(site.store()).await;
    let night = site.night().await;
    let asked = asked(site.store(), HOSPITAL).await;
    erased(site.store(), &asked).await.expect("erased");
    sqlx::raw_sql(
        "WITH d AS (INSERT INTO pix.pseudonym_domain (namespace, name)
                    VALUES ('urn:oid:2.999.77', 'Research') RETURNING id)
         INSERT INTO pix.pseudonym (person_id, domain_id, value)
         SELECT p.id, d.id, uuidv4() FROM pix.person p, d",
    )
    .execute(night.pool())
    .await
    .expect("a pseudonym is made after the restore");
    let (owed, said) = replayed((&night, &journal), true, &[], &[]).await;
    assert_eq!(1, owed);
    assert!(said[1].contains("by hand"), "{said:?}");
    assert_eq!(1, count(&night, "pseudonym").await, "nothing went");
    let (owed, said) = replayed((&night, &journal), true, &[1], &[]).await;
    assert_eq!(0, owed, "{said:?}");
    assert_eq!(0, count(&night, "pseudonym").await);
}

#[tokio::test]
async fn a_replay_tells_no_subscriber_again() {
    if !e2e_enabled() {
        return;
    }
    let site = Site::start().await;
    both(&site.harness).await;
    subscribe(
        site.store(),
        "Patient",
        "https://subscriber.example.org/pmir",
    )
    .await;
    let journal = journal_of(site.store()).await;
    let night = site.night().await;
    let telling = feeding(&site.harness, 3, &Wake::default());
    let asked = asked(&telling, HOSPITAL).await;
    erased(&telling, &asked).await.expect("erased");
    assert_eq!(1, count(&telling, "outbox").await, "the subscriber is told");
    let settings = telling.feed().expect("it announces").clone();
    let night = night.with_feed(settings);
    let (owed, said) = replayed((&night, &journal), true, &[], &[]).await;
    assert_eq!(0, owed, "{said:?}");
    assert_eq!(0, count(&night, "outbox").await, "and not a second time");
}

#[tokio::test]
async fn a_line_past_its_time_is_a_persons() {
    if !e2e_enabled() {
        return;
    }
    let site = Site::start().await;
    feed(&site.harness, HOSPITAL, None, None).await;
    let journal = journal_of(site.store()).await;
    let night = site.night().await;
    let asked = asked(site.store(), HOSPITAL).await;
    erased(site.store(), &asked).await.expect("erased");
    let kept: Uuid = sqlx::query_scalar("SELECT journal FROM pix.erasure_journal")
        .fetch_one(night.pool())
        .await
        .expect("the journal reads");
    let line = std::path::Path::new(env!("CARGO_TARGET_TMPDIR"))
        .join(format!("erasures-{kept}/{:020}.line", 1));
    let text = std::fs::read_to_string(&line).expect("the line reads");
    let (open, _sealed) = text.split_once("\"sealed\":").expect("a sealed part");
    std::fs::write(&line, format!("{open}\"sealed\":null}}")).expect("its time is over");
    let (owed, said) = replayed((&night, &journal), true, &[1], &[]).await;
    assert_eq!(1, owed, "nobody knows what to erase: {said:?}");
    let (owed, said) = replayed((&night, &journal), true, &[], &[1]).await;
    assert_eq!(0, owed, "{said:?}");
    standing::admitted(&night, Some(&journal))
        .await
        .expect("the line has its answer");
}

#[tokio::test]
async fn a_backup_from_before_the_journal_lacks_all_of_it() {
    if !e2e_enabled() {
        return;
    }
    let site = Site::start().await;
    feed(&site.harness, HOSPITAL, None, None).await;
    let night = site.night().await;
    let journal = journal_of(site.store()).await;
    let asked = asked(site.store(), HOSPITAL).await;
    erased(site.store(), &asked).await.expect("erased");
    assert_lacks_after(&night, &journal, 0).await;
    let (owed, said) = replayed((&night, &journal), true, &[], &[]).await;
    assert_eq!(0, owed, "{said:?}");
    assert_eq!(0, count(&night, "source_record").await);
    standing::admitted(&night, Some(&journal))
        .await
        .expect("the store keeps the journal from now on");
}

#[tokio::test]
async fn an_erasure_whose_line_cannot_be_written_changes_nothing() {
    if !e2e_enabled() {
        return;
    }
    let site = Site::start().await;
    feed(&site.harness, HOSPITAL, None, None).await;
    let store = site.store();
    let dir = tempfile::tempdir().expect("a directory");
    let journal = Journal::open(&journal_settings(dir.path())).expect("the journal opens");
    sqlx::query("UPDATE pix.erasure_journal SET journal = $1")
        .bind(Uuid::now_v7())
        .execute(store.pool())
        .await
        .expect("the store keeps a journal");
    dir.close().expect("the volume goes");
    let asked = asked(store, HOSPITAL).await;
    let refused = super::erase(store, &asked, &super::context())
        .await
        .expect("it is erased and not committed")
        .commit(&journal)
        .await;
    assert!(
        matches!(&refused, Err(EraseError::Journal(JournalError::Io { .. }))),
        "{refused:?}"
    );
    assert_eq!(1, count(store, "source_record").await);
    assert_eq!(0, count(store, "erasure").await);
}

#[tokio::test]
async fn a_store_whose_journal_was_lost_is_served_after_a_new_one_begins() {
    if !e2e_enabled() {
        return;
    }
    let site = Site::start().await;
    let store = site.store();
    feed(&site.harness, HOSPITAL, None, None).await;
    let before = journal_of(store).await;
    let asked = asked(store, HOSPITAL).await;
    erased(store, &asked).await.expect("erased");
    feed(&site.harness, SECOND, None, None).await;
    let base = url::Url::parse("https://pix.example.org").expect("a URL");
    let by = ("synthetic-administrator", "the volume was lost");
    let whole = standing::anew((store, Some(&before)), &base, by, true, &mut |_line| {}).await;
    assert!(
        matches!(&whole, Err(AnewError::Journal(JournalError::NotEmpty))),
        "a journal that is there is replayed: {whole:?}"
    );
    let dir = tempfile::tempdir().expect("a directory");
    let empty = Journal::open(&journal_settings(dir.path())).expect("the journal opens");
    let refused = standing::admitted(store, Some(&empty)).await;
    assert!(
        matches!(&refused, Err(JournalError::Behind(1))),
        "{refused:?}"
    );
    let records = "SELECT count(*) FROM pix.audit_outbox";
    let audited = || sqlx::query_scalar::<_, i64>(records).fetch_one(store.pool());
    let known = audited().await.expect("the records count");
    for (apply, more) in [(false, 0), (true, 1)] {
        standing::anew((store, Some(&empty)), &base, by, apply, &mut |_line| {})
            .await
            .expect("a new journal begins");
        let now = audited().await.expect("the records count");
        assert_eq!(known + more, now, "applied: {apply}");
        assert_eq!(
            apply,
            standing::admitted(store, Some(&empty)).await.is_ok(),
            "it only looks without --apply"
        );
    }
    standing::anew((store, None), &base, by, true, &mut |_line| {})
        .await
        .expect("the keeping ends");
    standing::admitted(store, None)
        .await
        .expect("the store keeps no journal");
}

#[tokio::test]
async fn an_empty_store_begins_a_journal_and_one_with_patients_asks() {
    if !e2e_enabled() {
        return;
    }
    let site = Site::start().await;
    let with_patients = site.night().await;
    let dir = tempfile::tempdir().expect("a directory");
    let journal = Journal::open(&journal_settings(dir.path())).expect("the journal opens");
    standing::admitted(site.store(), Some(&journal))
        .await
        .expect("an empty store begins one");
    let refused = standing::admitted(site.store(), None).await;
    assert!(
        matches!(&refused, Err(JournalError::NotNamed)),
        "{refused:?}"
    );
    sqlx::raw_sql("INSERT INTO pix.erasure (actor, ground, case_number, records, persons, messages) VALUES ('a', 'd', 'c', 1, 1, 0)")
        .execute(with_patients.pool())
        .await
        .expect("the store was in use");
    let refused = standing::admitted(&with_patients, Some(&journal)).await;
    assert!(
        matches!(&refused, Err(JournalError::NotBegun)),
        "{refused:?}"
    );
}

#[tokio::test]
async fn a_server_ends_when_its_store_is_restored_under_it() {
    if !e2e_enabled() {
        return;
    }
    let site = Site::start().await;
    feed(&site.harness, HOSPITAL, None, None).await;
    let journal = journal_of(site.store()).await;
    let night = site.night().await;
    let asked = asked(site.store(), HOSPITAL).await;
    erased(site.store(), &asked).await.expect("erased");
    let why = standing::watch(night.clone(), journal.clone()).await;
    assert!(
        matches!(
            &why,
            JournalError::Restored {
                store: 0,
                journal: 1
            }
        ),
        "{why:?}"
    );
    let order = Order::new("a", true, BTreeSet::from([2]), BTreeSet::new()).expect("an order");
    let base = url::Url::parse("https://pix.example.org").expect("a URL");
    let refused = replay::run(&night, &journal, &base, &order, &mut |_line| {}).await;
    assert!(
        matches!(&refused, Err(ReplayError::NotOwed(2))),
        "{refused:?}"
    );
}
