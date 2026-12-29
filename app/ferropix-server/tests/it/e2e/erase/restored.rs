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
use ferropix_server::feed::erase::accept::{Whom, accept};
use ferropix_server::feed::erase::journal::{Journal, JournalError};
use ferropix_server::feed::erase::replay::{self, Order, ReplayError};
use ferropix_server::feed::erase::standing::{self, AnewError};
use ferropix_server::serve::{ServeError, serve_settings};
use ferropix_server::store::outbox::Wake;
use ferropix_server::store::{Job, Store};
use ferropix_testkit::containers::{e2e_enabled, postgres};

use super::{
    EraseError, HOSPITAL, HOSPITAL_DOMAIN, Harness, Uuid, anew, asked, both, count, erased, feed,
    held_in, journal_of, journal_settings, kept_by, person_of, synthetic_seeds,
};
use crate::auth::Issuer;
use crate::e2e::backup::{Kept, NUMBER, page, shell};
use crate::e2e::feed_sender::{feeding, subscribe};
use crate::e2e::leak::Capture;
use crate::e2e::{app_role, fresh_key, settings};
use crate::support::Secrets;

/// A second patient of the hospital.
const SECOND: (&str, &str, &str) = (HOSPITAL_DOMAIN, "HX-7702", "Verzingax");

/// A third one.
const THIRD: (&str, &str, &str) = (HOSPITAL_DOMAIN, "HX-7703", "Quastorix");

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
    let (again, leave) = (set(again), set(leave));
    let reason = (!leave.is_empty()).then_some("a synthetic reason");
    let order =
        Order::new("synthetic-administrator", apply, again, leave, reason).expect("an order");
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

/// The file of line `number` of the journal `store` keeps.
async fn line_of(store: &Store, number: u64) -> std::path::PathBuf {
    let kept = kept_by(store).await.expect("the store keeps a journal");
    std::path::Path::new(env!("CARGO_TARGET_TMPDIR"))
        .join(format!("erasures-{kept}/{number:020}.line"))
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
    assert_eq!(2, count(&night, "erased_number").await, "of that one too");
    standing::admitted(&night, Some(&journal))
        .await
        .expect("each line has its answer");
}

#[tokio::test]
async fn the_number_of_a_patient_from_after_the_backup_is_refused_again() {
    if !e2e_enabled() {
        return;
    }
    let site = Site::start().await;
    let journal = journal_of(site.store()).await;
    let night = site.night().await;
    feed(&site.harness, HOSPITAL, None, None).await;
    let asked = asked(site.store(), HOSPITAL).await;
    erased(site.store(), &asked).await.expect("erased");
    let (owed, said) = replayed((&night, &journal), true, &[], &[]).await;
    assert_eq!(0, owed, "{said:?}");
    assert!(said[1].contains("nothing to do"), "{said:?}");
    let mut traces = Vec::new();
    for store in [site.store(), &night] {
        let trace: Vec<u8> = sqlx::query_scalar("SELECT trace FROM pix.erased_number")
            .fetch_one(store.pool())
            .await
            .expect("one trace");
        traces.push(trace);
    }
    assert_eq!(traces[0], traces[1], "the restored store has the same one");
}

#[tokio::test]
async fn a_replay_refuses_no_number_that_was_accepted_after_the_erasure() {
    if !e2e_enabled() {
        return;
    }
    let site = Site::start().await;
    feed(&site.harness, HOSPITAL, None, None).await;
    let journal = journal_of(site.store()).await;
    let night = site.night().await;
    let asked = asked(site.store(), HOSPITAL).await;
    erased(site.store(), &asked).await.expect("erased");
    let number = (HOSPITAL.0, HOSPITAL.1);
    let by = super::context();
    let accepting = accept(site.store(), &journal, number, Whom::Another, &by)
        .await
        .expect("it is accepted");
    assert!(
        accepting.commit().await.expect("it commits"),
        "with its line"
    );
    let (owed, said) = replayed((&night, &journal), true, &[], &[]).await;
    assert_eq!(0, owed, "{said:?}");
    assert!(
        said[2].contains("taken again (for another-person)"),
        "{said:?}"
    );
    assert_eq!(0, count(&night, "source_record").await, "the record went");
    assert_eq!(
        0,
        count(&night, "erased_number").await,
        "the number is free"
    );
    assert_eq!(
        1,
        count(&night, "erasure").await,
        "the acceptance is no erasure"
    );
    standing::admitted(&night, Some(&journal))
        .await
        .expect("the store is served");
}

/// A store that was restored from before the erasure of the hospital's patient, whose
/// source sent them again meanwhile, with the journal, which holds the acceptance of the
/// number for another person too when `accepted`.
async fn restored_with_the_patient(site: &Site, accepted: bool) -> (Store, Journal) {
    feed(&site.harness, HOSPITAL, None, None).await;
    let journal = journal_of(site.store()).await;
    let night = site.night().await;
    let asked = asked(site.store(), HOSPITAL).await;
    erased(site.store(), &asked).await.expect("erased");
    if accepted {
        let number = (HOSPITAL.0, HOSPITAL.1);
        let by = super::context();
        let accepting = accept(site.store(), &journal, number, Whom::Another, &by).await;
        let accepting = accepting.expect("it is accepted");
        assert!(accepting.commit().await.expect("it commits"));
    }
    sent_again(&night, HOSPITAL.1).await;
    (night, journal)
}

#[tokio::test]
async fn a_number_is_not_given_to_another_person_while_a_record_left_standing_has_it() {
    if !e2e_enabled() {
        return;
    }
    let site = Site::start().await;
    let (night, journal) = restored_with_the_patient(&site, false).await;
    let (owed, said) = replayed((&night, &journal), true, &[], &[1]).await;
    assert_eq!(0, owed, "{said:?}");
    let number = (HOSPITAL.0, HOSPITAL.1);
    let by = super::context();
    let refused = accept(&night, &journal, number, Whom::Another, &by).await;
    assert!(
        refused.is_err(),
        "the next message would be written over it"
    );
    assert_eq!(1, count(&night, "erased_number").await, "nothing changed");
    let same = accept(&night, &journal, number, Whom::Same, &by).await;
    let same = same.expect("the same patient goes on with the record");
    assert!(same.commit().await.expect("it commits"));
    assert_eq!(1, count(&night, "source_record").await);
}

#[tokio::test]
async fn a_replay_gives_no_number_to_another_person_while_a_record_left_standing_has_it() {
    if !e2e_enabled() {
        return;
    }
    let site = Site::start().await;
    let (night, journal) = restored_with_the_patient(&site, true).await;
    let (owed, said) = replayed((&night, &journal), true, &[], &[1]).await;
    assert_eq!(1, owed, "{said:?}");
    let last = said.last().expect("an answer");
    assert!(
        last.contains("by hand") && last.contains("another-person"),
        "{last}"
    );
    assert!(!last.contains(HOSPITAL.1), "it names no number");
    assert_eq!(1, count(&night, "erased_number").await);
    let base = url::Url::parse("https://pix.example.org").expect("a URL");
    let leave = BTreeSet::from([2]);
    let order = Order::new("a", true, BTreeSet::new(), leave, Some("why")).expect("an order");
    let refused = replay::run(&night, &journal, &base, &order, &mut |_line| {}).await;
    assert!(refused.is_err(), "the acceptance is not left either");
    assert_lacks_after(&night, &journal, 1).await;
}

#[tokio::test]
async fn a_replay_keeps_no_number_of_another_key_and_says_so() {
    if !e2e_enabled() {
        return;
    }
    let site = Site::start().await;
    feed(&site.harness, HOSPITAL, None, None).await;
    journal_of(site.store()).await;
    let night = site.night().await;
    let asked = asked(site.store(), HOSPITAL).await;
    erased(site.store(), &asked).await.expect("erased");
    let line = line_of(site.store(), 1).await;
    let mut other = journal_settings(line.parent().expect("the directory of the journal"));
    other.number_key =
        SealingKey::from_base64("AQEBAQEBAQEBAQEBAQEBAQEBAQEBAQEBAQEBAQEBAQE=").expect("a key");
    let other = Journal::open(&other).expect("the journal opens");
    let (owed, said) = replayed((&night, &other), true, &[], &[]).await;
    assert_eq!(0, owed, "{said:?}");
    assert!(
        said.iter()
            .any(|line| line == "line 1: its numbers are of another key and are refused no more"),
        "{said:?}"
    );
    assert_eq!(0, count(&night, "source_record").await, "the record went");
    assert_eq!(0, count(&night, "erased_number").await);
    standing::admitted(&night, Some(&other))
        .await
        .expect("the server starts beside the new key");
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
async fn a_replay_tells_every_subscriber_again() {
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
    let told = "a message waits for: https://subscriber.example.org/pmir";
    assert!(said[1].contains(told), "{said:?}");
    let acts: Vec<Uuid> = sqlx::query_scalar("SELECT erasure FROM pix.outbox")
        .fetch_all(night.pool())
        .await
        .expect("the outbox reads");
    let act: Uuid = sqlx::query_scalar("SELECT id FROM pix.erasure")
        .fetch_one(night.pool())
        .await
        .expect("the act reads");
    assert_eq!(
        vec![act],
        acts,
        "it may have lost the message with the restore"
    );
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
    let line = line_of(&night, 1).await;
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
        .lined(&journal)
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
    let order =
        Order::new("a", true, BTreeSet::from([2]), BTreeSet::new(), None).expect("an order");
    let base = url::Url::parse("https://pix.example.org").expect("a URL");
    let refused = replay::run(&night, &journal, &base, &order, &mut |_line| {}).await;
    assert!(
        matches!(&refused, Err(ReplayError::NotOwed(2))),
        "{refused:?}"
    );
}

#[tokio::test]
async fn a_backup_from_before_the_first_erasure_is_not_served_beside_an_empty_directory() {
    if !e2e_enabled() {
        return;
    }
    let site = Site::start().await;
    feed(&site.harness, HOSPITAL, None, None).await;
    let journal = journal_of(site.store()).await;
    let night = site.night().await;
    let asked = asked(site.store(), HOSPITAL).await;
    erased(site.store(), &asked).await.expect("erased");
    let dir = tempfile::tempdir().expect("a directory");
    let empty = Journal::open(&journal_settings(dir.path())).expect("the journal opens");
    let refused = standing::admitted(&night, Some(&empty)).await;
    assert!(
        matches!(&refused, Err(JournalError::Behind(0))),
        "{refused:?}"
    );
    assert_lacks_after(&night, &journal, 0).await;
}

#[tokio::test]
async fn a_stray_file_stops_the_erasures_and_restores_no_store() {
    if !e2e_enabled() {
        return;
    }
    let site = Site::start().await;
    let store = site.store();
    for patient in [HOSPITAL, SECOND] {
        feed(&site.harness, patient, None, None).await;
    }
    let journal = journal_of(store).await;
    let first = asked(store, HOSPITAL).await;
    erased(store, &first).await.expect("erased");
    let stray = line_of(store, 99).await;
    std::fs::write(&stray, "").expect("it is written");
    let known = standing::admitted(store, Some(&journal)).await;
    assert!(
        matches!(&known, Err(JournalError::Damaged { line: 99, .. })),
        "only `Restored` ends a server that runs: {known:?}"
    );
    let second = asked(store, SECOND).await;
    let refused = erased(store, &second).await;
    assert!(
        matches!(&refused, Err(EraseError::Journal(_))),
        "{refused:?}"
    );
    assert_eq!(1, count(store, "source_record").await, "nothing went");
    std::fs::remove_file(&stray).expect("it goes");
    let newest = standing::admitted(store, Some(&journal))
        .await
        .expect("the store was whole all along");
    assert_eq!(Some(1), newest.map(|line| line.number));
}

#[tokio::test]
async fn a_damaged_line_is_a_persons_and_the_others_are_done() {
    if !e2e_enabled() {
        return;
    }
    let site = Site::start().await;
    let patients = [HOSPITAL, SECOND, THIRD];
    for patient in patients {
        feed(&site.harness, patient, None, None).await;
    }
    let journal = journal_of(site.store()).await;
    let night = site.night().await;
    for patient in patients {
        let asked = asked(site.store(), patient).await;
        erased(site.store(), &asked).await.expect("erased");
    }
    let damaged = line_of(site.store(), 2).await;
    std::fs::write(&damaged, "damaged").expect("it is damaged");
    let (owed, said) = replayed((&night, &journal), false, &[], &[]).await;
    assert_eq!(3, owed);
    assert!(said[1].contains("would be erased"), "{said:?}");
    assert!(said[2].contains("by hand"), "{said:?}");
    assert!(said[3].contains("would be erased"), "{said:?}");
    let (owed, said) = replayed((&night, &journal), true, &[], &[]).await;
    assert_eq!(2, owed, "{said:?}");
    let (owed, said) = replayed((&night, &journal), true, &[], &[2]).await;
    assert_eq!(0, owed, "{said:?}");
    let gone = held_in(night.pool(), &[HOSPITAL.1, THIRD.1]).await;
    assert_eq!(Vec::<String>::new(), gone);
    assert_eq!(1, count(&night, "source_record").await, "the second's");
    standing::admitted(&night, Some(&journal))
        .await
        .expect("each line has its answer");
}

#[tokio::test]
async fn a_line_the_command_can_do_is_not_left() {
    if !e2e_enabled() {
        return;
    }
    let site = Site::start().await;
    feed(&site.harness, HOSPITAL, None, None).await;
    let journal = journal_of(site.store()).await;
    let night = site.night().await;
    let asked = asked(site.store(), HOSPITAL).await;
    erased(site.store(), &asked).await.expect("erased");
    let base = url::Url::parse("https://pix.example.org").expect("a URL");
    let leave = BTreeSet::from([1]);
    let order = Order::new("a", true, BTreeSet::new(), leave, Some("why")).expect("an order");
    let refused = replay::run(&night, &journal, &base, &order, &mut |_line| {}).await;
    assert!(
        matches!(&refused, Err(ReplayError::NotByHand(1))),
        "{refused:?}"
    );
    assert_eq!(1, count(&night, "source_record").await, "nothing went");
    assert_lacks_after(&night, &journal, 0).await;
}

#[tokio::test]
async fn a_store_from_before_the_journal_goes_on_with_the_one_that_was_begun() {
    if !e2e_enabled() {
        return;
    }
    let site = Site::start().await;
    feed(&site.harness, HOSPITAL, None, None).await;
    let night = site.night().await;
    let journal = journal_of(site.store()).await;
    let refused = standing::admitted(&night, Some(&journal)).await;
    assert!(
        matches!(&refused, Err(JournalError::NotBegun)),
        "{refused:?}"
    );
    anew(&night, Some(&journal)).await.expect("it goes on");
    assert_eq!(kept_by(site.store()).await, kept_by(&night).await);
    let whole = anew(&night, Some(&journal)).await;
    assert!(
        matches!(&whole, Err(AnewError::Journal(JournalError::NotEmpty))),
        "the journal it keeps is there: {whole:?}"
    );
}

#[tokio::test]
async fn a_server_that_runs_goes_on_beside_a_stray_file() {
    if !e2e_enabled() {
        return;
    }
    let site = Site::start().await;
    let store = site.store();
    let journal = journal_of(store).await;
    let stray = line_of(store, 99).await;
    std::fs::write(&stray, "").expect("it is written");
    let capture = Capture::default();
    let _subscriber = tracing::subscriber::set_default(capture.subscriber());
    let watching = tokio::spawn(standing::watch(store.clone(), journal));
    // The line is logged after the look decided, so no clock is needed.
    let told = || capture.text().contains("no record can be erased");
    while !told() && !watching.is_finished() {
        count(store, "erasure").await;
    }
    assert!(!watching.is_finished(), "it ended: {}", capture.text());
    assert!(capture.text().contains("line 99"), "{}", capture.text());
    watching.abort();
}

#[tokio::test]
async fn two_replicas_that_begin_at_once_keep_one_journal() {
    if !e2e_enabled() {
        return;
    }
    let site = Site::start().await;
    let store = site.store();
    let dir = tempfile::tempdir().expect("a directory");
    let open = || Journal::open(&journal_settings(dir.path())).expect("the journal opens");
    let (one, other) = (open(), open());
    let (first, second) = tokio::join!(
        standing::admitted(store, Some(&one)),
        standing::admitted(store, Some(&other)),
    );
    let first = first.expect("the first is served");
    assert_eq!(first, second.expect("and so is the second"));
    assert_begun(store, dir.path()).await;
}

#[tokio::test]
async fn a_beginning_that_was_cut_off_is_taken_up_again() {
    if !e2e_enabled() {
        return;
    }
    let site = Site::start().await;
    let store = site.store();
    let dir = tempfile::tempdir().expect("a directory");
    let journal = Journal::open(&journal_settings(dir.path())).expect("the journal opens");
    standing::admitted(store, Some(&journal))
        .await
        .expect("an empty store begins one");
    let begun = kept_by(store).await;
    cut_off(store).await;
    standing::admitted(store, Some(&journal))
        .await
        .expect("an empty store takes it up by itself");
    assert_eq!(begun, kept_by(store).await);

    feed(&site.harness, HOSPITAL, None, None).await;
    cut_off(store).await;
    let refused = standing::admitted(store, Some(&journal)).await;
    assert!(
        matches!(&refused, Err(JournalError::NotBegun)),
        "one with patients asks: {refused:?}"
    );
    anew(store, Some(&journal)).await.expect("a person says so");
    standing::admitted(store, Some(&journal))
        .await
        .expect("it is served");
    assert_eq!(begun, kept_by(store).await);
    assert_begun(store, dir.path()).await;
}

#[tokio::test]
async fn an_empty_store_does_not_join_the_journal_of_another() {
    if !e2e_enabled() {
        return;
    }
    let (production, test) = (Site::start().await, Site::start().await);
    let dir = tempfile::tempdir().expect("a directory");
    let open = || Journal::open(&journal_settings(dir.path())).expect("the journal opens");
    let (its, journal) = (open(), open());
    standing::admitted(production.store(), Some(&its))
        .await
        .expect("the first begins");
    let foreign = |refused: &Result<_, JournalError>| {
        assert!(matches!(refused, Err(JournalError::Foreign)), "{refused:?}");
    };
    foreign(&standing::admitted(test.store(), Some(&journal)).await);
    let refused = anew(test.store(), Some(&journal)).await;
    assert!(
        matches!(&refused, Err(AnewError::Journal(JournalError::Foreign))),
        "{refused:?}"
    );
    assert_eq!(None, kept_by(test.store()).await, "it joined nothing");
    assert_begun(production.store(), dir.path()).await;
    standing::admitted(production.store(), Some(&its))
        .await
        .expect("the first goes on");

    feed(&production.harness, HOSPITAL, None, None).await;
    let asked = asked(production.store(), HOSPITAL).await;
    super::erase(production.store(), &asked, &super::context())
        .await
        .expect("it is erased")
        .lined(&its)
        .await
        .expect("it has its line")
        .commit()
        .await
        .expect("it is committed");
    foreign(&standing::admitted(test.store(), Some(&journal)).await);
    let base = url::Url::parse("https://pix.example.org").expect("a URL");
    let order = Order::new("a", true, BTreeSet::new(), BTreeSet::new(), None).expect("an order");
    let refused = replay::run(test.store(), &journal, &base, &order, &mut |_line| {}).await;
    assert!(
        matches!(&refused, Err(ReplayError::Journal(JournalError::Foreign))),
        "{refused:?}"
    );
}

#[tokio::test]
async fn a_new_journal_in_the_place_of_an_old_one_is_taken_up_when_it_was_cut_off() {
    if !e2e_enabled() {
        return;
    }
    let site = Site::start().await;
    let store = site.store();
    let old = journal_of(store).await;
    let before = kept_by(store).await;
    let dir = tempfile::tempdir().expect("a directory");
    let journal = Journal::open(&journal_settings(dir.path())).expect("the journal opens");
    anew(store, Some(&journal)).await.expect("a new one begins");
    let begun = kept_by(store).await;
    sqlx::query("UPDATE pix.erasure_journal SET next_journal = journal, journal = $1")
        .bind(before)
        .execute(store.pool())
        .await
        .expect("the row is as before");
    standing::admitted(store, Some(&old))
        .await
        .expect("the old one is kept still");
    anew(store, Some(&journal)).await.expect("it is taken up");
    assert_eq!(begun, kept_by(store).await);
    assert_begun(store, dir.path()).await;
}

/// Leaves `store` as a server does that ended after it wrote line 0 and before it
/// committed the row.
async fn cut_off(store: &Store) {
    sqlx::query("UPDATE pix.erasure_journal SET next_journal = journal, journal = NULL")
        .execute(store.pool())
        .await
        .expect("the row is as before");
}

/// Holds that `dir` has line 0 alone, of the journal `store` keeps.
async fn assert_begun(store: &Store, dir: &std::path::Path) {
    let files: Vec<_> = std::fs::read_dir(dir)
        .expect("it reads")
        .map(|entry| entry.expect("a file").path())
        .collect();
    let [line] = files.as_slice() else {
        panic!("line 0 alone: {files:?}");
    };
    let text = std::fs::read_to_string(line).expect("it reads");
    let kept = kept_by(store).await.expect("the store keeps a journal");
    assert!(text.contains(&kept.to_string()), "{text} is not of {kept}");
}
