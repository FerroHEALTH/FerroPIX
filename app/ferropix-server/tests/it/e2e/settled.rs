// SPDX-FileCopyrightText: Cadasto B.V.
// SPDX-License-Identifier: BUSL-1.1

//! What the outbox keeps of a settled message (#1351), behind
//! `FERROPIX_E2E`: its row and its outcome, and never its payload, which
//! names a patient (Regulation (EU) 2016/679, Art. 5(1)(e)).
//!
//! Every name and identifier is synthetic.

use ferropix_server::config::section::db::SealingKey;
use ferropix_server::store::outbox::{self, Carrying, Channel, Decision, Message};
use ferropix_server::store::seal::Sealer;
use ferropix_server::store::{Job, Store, reseal, schema};
use ferropix_testkit::containers::{Postgres, e2e_enabled, postgres};
use secrecy::SecretString;
use sqlx::PgPool;
use uuid::Uuid;

use super::{admin, app_role, fresh_key, settings};

/// Starts PostgreSQL with an empty store sealed under `key`, and returns it
/// with the store and the URL of its owner.
async fn started(key: &SealingKey) -> (Postgres, Store, String) {
    let postgres = postgres().await.expect("PostgreSQL starts");
    let owner = app_role(&postgres).await;
    let store = Store::start(&settings(&owner, key, true), &[], Job::Migrate)
        .await
        .expect("the store starts");
    (postgres, store, owner)
}

/// Writes a message to the consumer `pharmacy`, and returns its id.
async fn written(store: &Store) -> Uuid {
    let message = Message {
        channel: Channel::Hl7v2,
        destination: String::from("pharmacy"),
        media_type: "application/hl7-v2",
        payload: SecretString::from(String::from("PID|||synthetic")),
        max_attempts: 3,
        subscription: None,
        consumer: Some(String::from("pharmacy")),
        carrying: None,
    };
    outbox::enqueue(store.pool(), store.sealer(), &message)
        .await
        .expect("written")
        .expect("a row")
}

/// Whether the row `id` holds a payload, and one without its pseudonyms.
async fn held(pool: &PgPool, id: Uuid) -> (bool, bool) {
    sqlx::query_as(
        "SELECT payload_sealed IS NOT NULL, without_sealed IS NOT NULL
         FROM pix.outbox WHERE id = $1",
    )
    .bind(id)
    .fetch_one(pool)
    .await
    .expect("the row stays")
}

#[tokio::test]
async fn a_delivered_message_keeps_its_row_and_no_payload() {
    if !e2e_enabled() {
        return;
    }
    let (_postgres, store, _owner) = started(&fresh_key()).await;
    let id = written(&store).await;
    outbox::delivered(&store, id).await.expect("delivered");
    assert_eq!((false, false), held(store.pool(), id).await);
}

#[tokio::test]
async fn an_abandoned_message_keeps_its_row_and_no_payload() {
    if !e2e_enabled() {
        return;
    }
    let (_postgres, store, _owner) = started(&fresh_key()).await;
    let id = written(&store).await;
    outbox::failed(&store, id, "the consumer is gone", None)
        .await
        .expect("abandoned");
    assert_eq!((false, false), held(store.pool(), id).await);
}

#[tokio::test]
async fn a_message_that_failed_and_waits_keeps_its_payload_until_it_is_passed_over() {
    if !e2e_enabled() {
        return;
    }
    let (_postgres, store, _owner) = started(&fresh_key()).await;
    let id = written(&store).await;
    outbox::refused(&store, id, "the consumer refused it")
        .await
        .expect("refused");
    assert_eq!((true, false), held(store.pool(), id).await, "it waits");
    let mut connection = store.pool().acquire().await.expect("a connection");
    assert!(
        outbox::decide(&mut connection, id, Decision::PassOver)
            .await
            .expect("decided")
            .is_some(),
        "the message held its consumer back"
    );
    assert_eq!((false, false), held(store.pool(), id).await, "passed over");
}

#[tokio::test]
async fn the_form_without_pseudonyms_goes_with_the_payload() {
    if !e2e_enabled() {
        return;
    }
    let (_postgres, store, _owner) = started(&fresh_key()).await;
    let domain: Uuid = sqlx::query_scalar(
        "INSERT INTO pix.pseudonym_domain (namespace, name)
         VALUES ('urn:oid:2.999.7.9', 'Records') RETURNING id",
    )
    .fetch_one(store.pool())
    .await
    .expect("a pseudonymisation domain");
    let message = Message {
        channel: Channel::Xcpd,
        destination: String::from("https://ig.example.org/replies"),
        media_type: "application/fhir+json",
        payload: SecretString::from(String::from("synthetic, with a pseudonym")),
        max_attempts: 3,
        subscription: None,
        consumer: None,
        carrying: Some(Carrying {
            domain,
            without: Some(SecretString::from(String::from("synthetic"))),
            decides: false,
        }),
    };
    let id = outbox::enqueue(store.pool(), store.sealer(), &message)
        .await
        .expect("written")
        .expect("a row");
    assert_eq!((true, true), held(store.pool(), id).await, "it waits");
    outbox::withdrawn(&store, id).await.expect("withdrawn");
    assert_eq!((false, false), held(store.pool(), id).await);
}

#[tokio::test]
async fn an_upgrade_empties_the_messages_settled_before_it_and_keeps_a_waiting_one() {
    if !e2e_enabled() {
        return;
    }
    let (postgres, store, _owner) = started(&fresh_key()).await;
    let owner = admin(&postgres).await;
    for statement in [
        "DROP TRIGGER outbox_settled_empty ON pix.outbox",
        "DROP FUNCTION pix.empty_settled()",
        "ALTER TABLE pix.outbox DROP CONSTRAINT outbox_payload_check,
             ALTER COLUMN payload_sealed SET NOT NULL",
        "DELETE FROM pix._sqlx_migrations WHERE version IN (91, 92, 93)",
    ] {
        sqlx::query(statement)
            .execute(&owner)
            .await
            .expect("the store is set back to where 0090 left it");
    }
    let taken = written(&store).await;
    // More than two batches of the migration.
    sqlx::query(
        "INSERT INTO pix.outbox (id, channel, destination, media_type, payload_sealed, key_id,
                                 max_attempts, consumer, delivered_at)
         SELECT gen_random_uuid(), o.channel, o.destination, o.media_type, o.payload_sealed,
                o.key_id, o.max_attempts, o.consumer, now()
         FROM pix.outbox o, generate_series(1, 2100)",
    )
    .execute(&owner)
    .await
    .expect("messages settled before the upgrade");
    let waiting = written(&store).await;
    outbox::delivered(&store, taken).await.expect("delivered");
    assert_eq!((true, false), held(store.pool(), taken).await, "as before");
    schema::apply(&store).await.expect("the store upgrades");
    assert_eq!((false, false), held(store.pool(), taken).await);
    assert_eq!((true, false), held(store.pool(), waiting).await);
    let (left, valid): (i64, bool) = sqlx::query_as(
        "SELECT (SELECT count(*) FROM pix.outbox WHERE payload_sealed IS NOT NULL),
                (SELECT convalidated FROM pg_constraint WHERE conname = 'outbox_payload_check')",
    )
    .fetch_one(store.pool())
    .await
    .expect("the store reads");
    assert_eq!(
        (1, true),
        (left, valid),
        "the waiting one alone, and checked"
    );
}

#[tokio::test]
async fn db_reseal_finishes_over_a_settled_message() {
    if !e2e_enabled() {
        return;
    }
    let (old_key, new_key) = (fresh_key(), fresh_key());
    let (_postgres, old, owner) = started(&old_key).await;
    let id = written(&old).await;
    outbox::delivered(&old, id).await.expect("delivered");
    old.close().await;
    let new = Store::connect(&settings(&owner, &new_key, true))
        .await
        .expect("the store connects");
    reseal::run(
        &new,
        &Sealer::new(&old_key).expect("the old key"),
        reseal::BATCH,
    )
    .await
    .expect("the rotation finishes");
    let key: Vec<u8> = sqlx::query_scalar("SELECT key_id FROM pix.outbox WHERE id = $1")
        .bind(id)
        .fetch_one(new.pool())
        .await
        .expect("the row stays");
    assert_eq!(new.sealer().key_id().as_bytes().as_slice(), key.as_slice());
}

#[tokio::test]
async fn a_message_delivered_after_it_was_passed_over_keeps_no_payload() {
    if !e2e_enabled() {
        return;
    }
    let (_postgres, store, _owner) = started(&fresh_key()).await;
    let id = written(&store).await;
    outbox::failed(&store, id, "the consumer is gone", None)
        .await
        .expect("abandoned");
    outbox::delivered(&store, id).await.expect("delivered");
    assert_eq!((false, false), held(store.pool(), id).await);
}
