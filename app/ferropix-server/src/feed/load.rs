// SPDX-FileCopyrightText: Cadasto B.V.
// SPDX-License-Identifier: BUSL-1.1

//! The pseudonyms that exist already, sent once to a subscription that
//! begins to carry them (#1262).
//!
//! PMIR 1.6.0 has no first load, so this is our own design: each person with
//! a pseudonym in the domain is sent as an update (§2:3.93.4.1.1), [`STEP`]
//! persons to a message. The sender writes the next message only while
//! nothing else waits for the subscription, so a change waits behind one of
//! them at most. A load begins when a subscription is made or enabled, when a
//! client is named on the domain, and when an administrator asks for it.

use sqlx::PgConnection;
use uuid::Uuid;

use crate::feed::announce::tell_pseudonyms;
use crate::feed::{FeedError, merging};
use crate::pdqm::patient;
use crate::store::record::PersonId;
use crate::store::subscription::{self, carried};
use crate::store::{Store, StoreError};

/// The pseudonyms one message of a load is made from.
pub const STEP: i64 = 50;

/// Begins the load of each subscription that carries another domain than its
/// load has, and ends the one of a subscription that carries none.
///
/// # Errors
/// Returns [`StoreError::Query`] when a statement fails.
pub async fn align(connection: &mut PgConnection) -> Result<(), StoreError> {
    sqlx::query(concat!(
        "UPDATE pix.pseudonym_load l SET domain_id = NULL
         WHERE l.domain_id IS NOT NULL AND NOT EXISTS (
             SELECT 1 FROM pix.subscription s CROSS JOIN LATERAL ",
        carried!(),
        " WHERE s.id = l.subscription_id AND s.deleted_at IS NULL AND d.id = l.domain_id)"
    ))
    .execute(&mut *connection)
    .await?;
    sqlx::query(concat!(
        "INSERT INTO pix.pseudonym_load AS l (subscription_id, domain_id)
         SELECT s.id, d.id FROM pix.subscription s CROSS JOIN LATERAL ",
        carried!(),
        " WHERE s.deleted_at IS NULL
         ON CONFLICT (subscription_id) DO UPDATE
         SET domain_id = EXCLUDED.domain_id, after_person = NULL, asked_at = now(), done_at = NULL
         WHERE l.domain_id IS DISTINCT FROM EXCLUDED.domain_id"
    ))
    .execute(&mut *connection)
    .await?;
    Ok(())
}

/// Begins the load of the subscription `id` anew, when it carries a domain.
///
/// # Errors
/// Returns [`StoreError::Query`] when a statement fails.
pub async fn begin(connection: &mut PgConnection, id: Uuid) -> Result<(), StoreError> {
    align(connection).await?;
    sqlx::query(
        "UPDATE pix.pseudonym_load SET after_person = NULL, asked_at = now(), done_at = NULL
         WHERE subscription_id = $1 AND domain_id IS NOT NULL",
    )
    .bind(id)
    .execute(&mut *connection)
    .await?;
    Ok(())
}

/// Writes the next message of the load that waits longest, among the
/// subscriptions nothing else waits for, and returns whether one was open.
///
/// # Errors
/// Returns [`FeedError::Store`] when a statement fails, and the errors of
/// [`crate::feed::announce::announce`] for a message that cannot be written.
pub async fn step(store: &Store) -> Result<bool, FeedError> {
    if store.feed().is_none() {
        return Ok(false);
    }
    let mut transaction = store.pool().begin().await.map_err(StoreError::from)?;
    let open: Option<(Uuid, Uuid, Option<Uuid>)> = sqlx::query_as(
        "SELECT l.subscription_id, l.domain_id, l.after_person
         FROM pix.pseudonym_load l JOIN pix.subscription s ON s.id = l.subscription_id
         WHERE l.done_at IS NULL AND l.domain_id IS NOT NULL
           AND s.status IN ('active', 'error') AND s.deleted_at IS NULL
           AND NOT EXISTS (SELECT 1 FROM pix.outbox o
                           WHERE o.subscription_id = l.subscription_id
                             AND o.delivered_at IS NULL AND o.abandoned_at IS NULL)
         ORDER BY l.asked_at LIMIT 1 FOR UPDATE OF l SKIP LOCKED",
    )
    .fetch_optional(&mut *transaction)
    .await
    .map_err(StoreError::from)?;
    let Some((id, domain, after)) = open else {
        return Ok(false);
    };
    let holders: Vec<Uuid> = sqlx::query_scalar(
        "SELECT person_id FROM pix.pseudonym
         WHERE domain_id = $1 AND ($2::uuid IS NULL OR person_id > $2)
         ORDER BY person_id LIMIT $3",
    )
    .bind(domain)
    .bind(after)
    .bind(STEP)
    .fetch_all(&mut *transaction)
    .await
    .map_err(StoreError::from)?;
    if !holders.is_empty() {
        let persons = active(&mut transaction, &holders).await?;
        merging::hold(&mut transaction, &persons, Vec::new()).await?;
        let mut subscriptions = subscription::fed_in(&mut *transaction).await?;
        subscriptions.retain(|fed| fed.id == id);
        tell_pseudonyms(&mut transaction, store, (&persons, domain), &subscriptions).await?;
    }
    sqlx::query(
        "UPDATE pix.pseudonym_load
         SET after_person = coalesce($2, after_person),
             done_at = CASE WHEN $2::uuid IS NULL THEN now() END
         WHERE subscription_id = $1",
    )
    .bind(id)
    .bind(holders.last())
    .execute(&mut *transaction)
    .await
    .map_err(StoreError::from)?;
    transaction.commit().await.map_err(StoreError::from)?;
    if holders.is_empty() {
        tracing::info!(subscription = %id, "the pseudonyms that existed are sent");
    }
    Ok(true)
}

/// The active persons `holders` are, each merged one as its survivor, once.
async fn active(
    connection: &mut PgConnection,
    holders: &[Uuid],
) -> Result<Vec<PersonId>, FeedError> {
    let mut persons: Vec<PersonId> = patient::persons(connection, holders)
        .await
        .map_err(crate::feed::announce::feed_error)?
        .into_values()
        .map(|person| PersonId::from_uuid(person.survivor.unwrap_or(person.id)))
        .collect();
    persons.sort_unstable();
    persons.dedup();
    Ok(persons)
}
