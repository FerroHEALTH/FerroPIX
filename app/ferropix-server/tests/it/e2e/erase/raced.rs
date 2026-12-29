// SPDX-FileCopyrightText: Cadasto B.V.
// SPDX-License-Identifier: BUSL-1.1

//! An erasure beside another transaction (#1352): each case holds a lock on one
//! connection until another waits for it, and none looks at a clock.

use ferropix_server::config::section::domain::DomainKind;
use ferropix_server::feed::erase::{EraseError, Erasing, erase};
use ferropix_server::operator::{Recorded, record_action};
use ferropix_testkit::containers::e2e_enabled;
use ferropix_testkit::synthetic::{HOSPITAL_DOMAIN, PRACTICE_DOMAIN};
use http::Method;
use uuid::Uuid;

use super::{
    HOSPITAL, LABORATORY, asked, both, count, erased, feed, holding, journal_of, person_of, record,
};
use crate::e2e::feed_sender::context;
use crate::e2e::feeds::condition;
use crate::e2e::pixm::{Harness, synthetic_seeds};

/// Returns once a session of the store waits for a lock.
pub(super) async fn a_session_waits(harness: &Harness) {
    let blocked = "SELECT EXISTS (SELECT 1 FROM pg_locks WHERE NOT granted)";
    while !sqlx::query_scalar::<_, bool>(blocked)
        .fetch_one(harness.store.pool())
        .await
        .expect("the locks read")
    {
        tokio::task::yield_now().await;
    }
}

/// Commits `erasing` once `other` waits for it, and returns what `other` gives.
async fn waiting<T>(harness: &Harness, erasing: Erasing, other: impl Future<Output = T>) -> T {
    let mut other = std::pin::pin!(other);
    tokio::select! {
        _ = &mut other => panic!("nothing waited for the erasure"),
        () = a_session_waits(harness) => {}
    }
    let journal = journal_of(&harness.store).await;
    let lined = erasing.lined(&journal).await.expect("it has its line");
    lined.commit().await.expect("commits");
    other.await
}

/// A harness that serves the patient of two Sources from the hospital's record, since
/// its domain gives a person one number.
async fn served_from_the_hospital() -> Harness {
    let mut seeds = synthetic_seeds();
    for seed in &mut seeds {
        if seed.system == HOSPITAL_DOMAIN {
            seed.kind = DomainKind::Authoritative;
        }
    }
    let harness = Harness::start(seeds).await;
    both(&harness).await;
    let served: Uuid = sqlx::query_scalar("SELECT record_id FROM pix.person_served")
        .fetch_one(harness.store.pool())
        .await
        .expect("one person is served");
    assert_eq!(record(&harness.store, HOSPITAL.1).await.0, served);
    harness
}

#[tokio::test]
async fn a_revision_of_another_source_that_waits_writes_nothing_erased_back() {
    if !e2e_enabled() {
        return;
    }
    let harness = served_from_the_hospital().await;
    let asked = asked(&harness.store, HOSPITAL).await;
    let erasing = erase(&harness.store, &asked, &context())
        .await
        .expect("erased");
    let again = (LABORATORY.0, LABORATORY.1, "Newnamex");
    waiting(&harness, erasing, feed(&harness, again, Some(81), None)).await;
    let id = asked.record.uuid().to_string();
    let left = holding(&harness, &[HOSPITAL.1, HOSPITAL.2, &id]).await;
    assert_eq!(Vec::<String>::new(), left);
    let served: Uuid = sqlx::query_scalar("SELECT record_id FROM pix.person_served")
        .fetch_one(harness.store.pool())
        .await
        .expect("one person is served");
    assert_eq!(record(&harness.store, LABORATORY.1).await.0, served);
}

#[tokio::test]
async fn a_removal_of_another_source_that_waits_writes_nothing_erased_back() {
    if !e2e_enabled() {
        return;
    }
    let harness = served_from_the_hospital().await;
    let asked = asked(&harness.store, HOSPITAL).await;
    let erasing = erase(&harness.store, &asked, &context())
        .await
        .expect("erased");
    let removal = format!("/fhir/Patient?{}", condition(LABORATORY.0, LABORATORY.1));
    let source = harness.source();
    let removed = harness.send(Method::DELETE, &removal, Some(&source), &[], None);
    let removed = waiting(&harness, erasing, removed).await;
    assert!(removed.status.is_success(), "{}", removed.body);
    let id = asked.record.uuid().to_string();
    let left = holding(&harness, &[HOSPITAL.1, HOSPITAL.2, &id]).await;
    assert_eq!(Vec::<String>::new(), left);
    assert_eq!(0, count(&harness.store, "person_served").await);
    assert_eq!(0, count(&harness.store, "person_search_key").await);
}

#[tokio::test]
async fn an_erasure_waits_for_a_feed_of_another_source_and_both_end() {
    if !e2e_enabled() {
        return;
    }
    let harness = Harness::start(synthetic_seeds()).await;
    both(&harness).await;
    let person = person_of(&harness, HOSPITAL).await;
    let person = Uuid::parse_str(&person).expect("a UUID");
    let asked = asked(&harness.store, HOSPITAL).await;
    let laboratory = record(&harness.store, LABORATORY.1).await.0;
    // What a feed locks, in its order: its record, and then the person.
    let mut under_way = harness.store.pool().begin().await.expect("a transaction");
    sqlx::query("SELECT 1 FROM pix.source_record WHERE id = $1 FOR UPDATE")
        .bind(laboratory)
        .execute(&mut *under_way)
        .await
        .expect("the record is locked");
    let mut erasure = std::pin::pin!(erased(&harness.store, &asked));
    tokio::select! {
        _ = &mut erasure => panic!("the erasure did not wait for the feed"),
        () = a_session_waits(&harness) => {}
    }
    let (_, tail) = person.as_u64_pair();
    sqlx::query("SELECT pg_advisory_xact_lock($1)")
        .bind(tail.cast_signed())
        .execute(&mut *under_way)
        .await
        .expect("the erasure holds no person while it waits for a record");
    under_way.commit().await.expect("the feed commits");
    let done = erasure.await.expect("erased");
    assert_eq!((1, 0), (done.records, done.persons));
}

#[tokio::test]
async fn a_new_record_that_waits_to_join_a_person_who_goes_makes_one_of_its_own() {
    if !e2e_enabled() {
        return;
    }
    let harness = Harness::start(synthetic_seeds()).await;
    feed(&harness, HOSPITAL, Some(81), None).await;
    let person = person_of(&harness, HOSPITAL).await;
    let asked = asked(&harness.store, HOSPITAL).await;
    let erasing = erase(&harness.store, &asked, &context())
        .await
        .expect("erased");
    assert_eq!(1, erasing.done().persons);
    let joining = (LABORATORY.0, LABORATORY.1, HOSPITAL.2);
    waiting(&harness, erasing, feed(&harness, joining, Some(81), None)).await;
    assert_ne!(person, person_of(&harness, LABORATORY).await);
    let id = asked.record.uuid().to_string();
    let left = holding(&harness, &[HOSPITAL.1, &id, &person]).await;
    assert_eq!(Vec::<String>::new(), left);
}

#[tokio::test]
async fn a_new_record_scored_against_the_erased_one_joins_nobody_by_it() {
    if !e2e_enabled() {
        return;
    }
    let harness = Harness::start_with(synthetic_seeds(), |settings| {
        settings.matching.auto_link = true;
    })
    .await;
    both(&harness).await;
    // The record that stays is like nobody's, so the erased one alone joins the new one.
    let stays = (LABORATORY.0, LABORATORY.1, "Quastorix");
    feed(&harness, stays, Some(81), None).await;
    let person = person_of(&harness, LABORATORY).await;
    let asked = asked(&harness.store, HOSPITAL).await;
    let erasing = erase(&harness.store, &asked, &context())
        .await
        .expect("erased");
    let alike = (PRACTICE_DOMAIN, "PX-9903", HOSPITAL.2);
    waiting(&harness, erasing, feed(&harness, alike, None, None)).await;
    assert_ne!(person, person_of(&harness, alike).await, "another patient");
    let evidence: i64 = sqlx::query_scalar("SELECT count(evidence) FROM pix.link")
        .fetch_one(harness.store.pool())
        .await
        .expect("the links read");
    assert_eq!(0, evidence, "no link holds a value of the erased record");
}

#[tokio::test]
async fn a_view_that_waits_names_nobody_who_went() {
    if !e2e_enabled() {
        return;
    }
    let harness = Harness::start(synthetic_seeds()).await;
    feed(&harness, HOSPITAL, None, None).await;
    let person = person_of(&harness, HOSPITAL).await;
    let asked = asked(&harness.store, HOSPITAL).await;
    let erasing = erase(&harness.store, &asked, &context())
        .await
        .expect("erased");
    let reveal = Recorded {
        kind: "reveal",
        actor: String::from("synthetic-steward"),
        person: Uuid::parse_str(&person).ok(),
        reason: Some(format!("{} called", HOSPITAL.2)),
        ..Recorded::default()
    };
    let written = record_action(harness.store.pool(), &reveal);
    waiting(&harness, erasing, written)
        .await
        .expect("who did what stays");
    let left = holding(&harness, &[HOSPITAL.2, &person]).await;
    assert_eq!(Vec::<String>::new(), left);
    let kept: i64 =
        sqlx::query_scalar("SELECT count(*) FROM pix.steward_action WHERE kind = 'reveal'")
            .fetch_one(harness.store.pool())
            .await
            .expect("the actions count");
    assert_eq!(1, kept);
}

#[tokio::test]
async fn a_record_merged_in_or_beside_since_the_read_refuses_the_erasure() {
    if !e2e_enabled() {
        return;
    }
    let harness = Harness::start(synthetic_seeds()).await;
    let store = &harness.store;
    let second = (HOSPITAL_DOMAIN, "HX-7702", "Verzingax");
    feed(&harness, HOSPITAL, Some(81), None).await;
    feed(&harness, second, None, None).await;
    let read = asked(store, HOSPITAL).await;
    assert_eq!((1, 1), (read.goes.records.len(), read.goes.persons.len()));
    feed(&harness, second, None, Some(HOSPITAL.1)).await;
    let refused = erased(store, &read).await;
    assert!(matches!(refused, Err(EraseError::Stale)), "{refused:?}");
    let read = asked(store, HOSPITAL).await;
    assert_eq!(2, read.goes.records.len());
    let joining = (LABORATORY.0, LABORATORY.1, HOSPITAL.2);
    feed(&harness, joining, Some(81), None).await;
    let refused = erased(store, &read).await;
    assert!(
        matches!(refused, Err(EraseError::Stale)),
        "the person stays now: {refused:?}"
    );
    assert_eq!(3, count(store, "source_record").await, "nothing went");
}

#[tokio::test]
async fn a_feed_that_waits_for_the_erasure_brings_no_version_back() {
    if !e2e_enabled() {
        return;
    }
    let harness = Harness::start(synthetic_seeds()).await;
    feed(&harness, HOSPITAL, None, None).await;
    let asked = asked(&harness.store, HOSPITAL).await;
    let erasing = erase(&harness.store, &asked, &context())
        .await
        .expect("erased");
    let again = (HOSPITAL.0, HOSPITAL.1, "Newnamex");
    waiting(&harness, erasing, feed(&harness, again, None, None)).await;
    let (id, version) = record(&harness.store, HOSPITAL.1).await;
    assert_ne!(asked.record.uuid(), id, "a record of its own");
    assert_eq!(1, version);
    let old = asked.record.uuid().to_string();
    let left = holding(&harness, &[HOSPITAL.2, &old]).await;
    assert_eq!(Vec::<String>::new(), left);
}
