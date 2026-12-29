// SPDX-FileCopyrightText: Cadasto B.V.
// SPDX-License-Identifier: BUSL-1.1

//! What an erasure (#1352) leaves of a value or an id where no foreign key names it: a
//! table nobody told it of, the statistics of PostgreSQL and the load of a subscription.

use ferropix_server::feed::erase::EraseError;
use ferropix_server::feed::load;
use ferropix_server::store::Store;
use ferropix_server::store::outbox::Wake;
use ferropix_testkit::containers::e2e_enabled;
use ferropix_testkit::synthetic::PRACTICE_DOMAIN;
use uuid::Uuid;

use super::{HOSPITAL, asked, erased, feed, holding, merged, person_of, settled};
use crate::e2e::admin;
use crate::e2e::feed_sender::{feeding, subscribe};
use crate::e2e::pixm::{Harness, synthetic_seeds};

/// Another patient of the practice.
const OTHER: (&str, &str, &str) = (PRACTICE_DOMAIN, "PX-9903", "Zandvlietx");

#[tokio::test]
async fn a_table_made_later_that_keeps_a_value_refuses_the_erasure_and_is_named() {
    if !e2e_enabled() {
        return;
    }
    let harness = Harness::start(synthetic_seeds()).await;
    feed(&harness, HOSPITAL, None, None).await;
    // The store's role owns the schema here, as a migration does.
    let owner = harness.store.pool();
    let asked = asked(&harness.store, HOSPITAL).await;
    for value in [
        "SELECT identifier_hmac AS noted FROM pix.source_record",
        "SELECT 'x'::bytea || identifier_hmac AS noted FROM pix.source_record",
        "SELECT jsonb_build_object('of', encode(identifier_hmac, 'hex')) AS noted
         FROM pix.source_record",
        "SELECT block_phonetic AS noted FROM pix.record_block",
        "SELECT ARRAY[record_id] AS noted FROM pix.record_block",
    ] {
        sqlx::query(sqlx::AssertSqlSafe(format!(
            "CREATE TABLE pix.made_later AS {value}"
        )))
        .execute(owner)
        .await
        .expect("the table is made");
        let refused = erased(&harness.store, &asked).await;
        assert!(
            matches!(&refused, Err(EraseError::Named(tables)) if tables == &["made_later"]),
            "{value}: {refused:?}"
        );
        sqlx::query("DROP TABLE pix.made_later")
            .execute(owner)
            .await
            .expect("the table goes");
    }
    erased(&harness.store, &asked).await.expect("erased");
}

/// Whether the statistics of a table of `pix` hold a sample with `value`.
async fn sampled(harness: &Harness, value: &str) -> bool {
    let owner = admin(harness.postgres()).await;
    sqlx::query_scalar(
        "SELECT EXISTS (
             SELECT 1 FROM pg_stats WHERE schemaname = 'pix' AND position(lower($1) IN lower(
                 concat(most_common_vals::text, histogram_bounds::text))) > 0)",
    )
    .bind(value)
    .fetch_one(&owner)
    .await
    .expect("the statistics read")
}

#[tokio::test]
async fn the_statistics_of_the_database_keep_no_sample_of_an_erased_record() {
    if !e2e_enabled() {
        return;
    }
    let harness = Harness::start(synthetic_seeds()).await;
    feed(&harness, HOSPITAL, None, None).await;
    feed(&harness, OTHER, None, None).await;
    let owner = admin(harness.postgres()).await;
    sqlx::query("ANALYZE")
        .execute(&owner)
        .await
        .expect("the statistics are made");
    assert!(sampled(&harness, HOSPITAL.1).await && sampled(&harness, HOSPITAL.2).await);
    let first = asked(&harness.store, HOSPITAL).await;
    erased(&harness.store, &first).await.expect("erased");
    for value in [HOSPITAL.1, HOSPITAL.2, &first.record.uuid().to_string()] {
        assert!(!sampled(&harness, value).await, "{value}");
    }
    assert!(
        sampled(&harness, OTHER.2).await,
        "the rest is sampled still"
    );
    let last = asked(&harness.store, OTHER).await;
    erased(&harness.store, &last).await.expect("erased");
    assert!(
        !sampled(&harness, OTHER.2).await,
        "the statistics of an empty table go too"
    );
}

/// Gives every person of `store` a pseudonym in one domain, which it returns.
async fn pseudonyms(store: &Store) -> Uuid {
    sqlx::query_scalar(
        "WITH d AS (
             INSERT INTO pix.pseudonym_domain (namespace, name)
             VALUES ('urn:oid:2.999.77', 'Research') RETURNING id
         ), made AS (
             INSERT INTO pix.pseudonym (person_id, domain_id, value)
             SELECT p.id, d.id, uuidv4() FROM pix.person p, d
         )
         SELECT id FROM d",
    )
    .fetch_one(store.pool())
    .await
    .expect("the pseudonyms")
}

/// Sets the load of `domain` for the subscription `id` to have come to `after`.
async fn loaded(store: &Store, (id, domain): (Uuid, Uuid), after: &str) {
    sqlx::query(
        "INSERT INTO pix.pseudonym_load AS l (subscription_id, domain_id, after_person)
         VALUES ($1, $2, $3::uuid)
         ON CONFLICT (subscription_id) DO UPDATE
         SET domain_id = excluded.domain_id, after_person = excluded.after_person, done_at = NULL",
    )
    .bind(id)
    .bind(domain)
    .bind(after)
    .execute(store.pool())
    .await
    .expect("the load stands");
}

#[tokio::test]
async fn the_last_person_of_a_load_is_erased_and_an_open_load_goes_on_before_them() {
    if !e2e_enabled() {
        return;
    }
    let harness = Harness::start(synthetic_seeds()).await;
    let store = feeding(&harness, 3, &Wake::default());
    feed(&harness, OTHER, None, None).await;
    feed(&harness, HOSPITAL, None, None).await;
    let before = person_of(&harness, OTHER).await;
    let last = person_of(&harness, HOSPITAL).await;
    assert!(before < last, "a person's id grows with time");
    let domain = pseudonyms(&store).await;
    let id = subscribe(&store, "Patient", "https://subscriber.example.org/pmir").await;
    loaded(&store, (id, domain), &last).await;
    let mut asked_for = asked(&store, HOSPITAL).await;
    settled(&store, &mut asked_for).await;
    erased(&store, &asked_for).await.expect("the load is open");
    let after = "SELECT after_person::text FROM pix.pseudonym_load";
    let after: Option<String> = sqlx::query_scalar(after)
        .fetch_one(store.pool())
        .await
        .expect("the load reads");
    assert_eq!(Some(&before), after.as_ref());
    while load::step(&store).await.expect("the load ends") {}
    let mut asked_for = asked(&store, OTHER).await;
    settled(&store, &mut asked_for).await;
    erased(&store, &asked_for).await.expect("the load is done");
    let left = holding(&harness, &[&before, &last]).await;
    assert_eq!(Vec::<String>::new(), left);
}

#[tokio::test]
async fn the_pseudonym_of_a_merged_person_is_asked_about_and_goes_with_the_survivor() {
    if !e2e_enabled() {
        return;
    }
    let harness = Harness::start(synthetic_seeds()).await;
    let store = &harness.store;
    let taken = merged(&harness, OTHER).await;
    pseudonyms(store).await;
    let one = asked(store, OTHER).await;
    let done = erased(store, &one).await.expect("the survivor stays");
    assert_eq!(0, done.persons);
    let mut last = asked(store, HOSPITAL).await;
    assert_eq!(2, last.goes.persons.len(), "the merged person goes too");
    let refused = erased(store, &last).await;
    assert!(
        matches!(&refused, Err(EraseError::Pseudonyms(_))),
        "{refused:?}"
    );
    settled(store, &mut last).await;
    erased(store, &last).await.expect("erased");
    let left = holding(&harness, &[&taken]).await;
    assert_eq!(Vec::<String>::new(), left);
}
