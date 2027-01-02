// SPDX-FileCopyrightText: Cadasto B.V.
// SPDX-License-Identifier: BUSL-1.1

//! The pseudonyms that exist already, sent once to a subscription that
//! begins to carry them (#1262).
//!
//! PMIR 1.6.0 has no first load, so this is our own design: each person with
//! a pseudonym in the domain is sent as an update (§2:3.93.4.1.1), [`STEP`]
//! persons to a message. A pseudonym given back and taken away again is no
//! patient's and is left out, but for what was said of one in question, since a message with
//! an answer is sent once. The sender writes the next message only while
//! nothing else waits for the subscription, so a change waits behind one of
//! them at most. A load begins when a subscription is made or enabled, when a
//! client is named on the domain, and when an administrator asks for it. The upgrade to
//! v0.0.80 begins one of the patients in question alone (#1470).
//!
//! The deaths that the upgrade to v0.0.82 made visible go the same way, to every subscription
//! (#1420): no message of a Source tells of them.

use sqlx::PgConnection;
use uuid::Uuid;

use crate::feed::announce::{Change, tell, tell_pseudonyms};
use crate::feed::{FeedError, merging};
use crate::pdqm::patient;
use crate::store::outbox::OPEN_LOADS;
use crate::store::pseudonym::{Questions, withdrawn};
use crate::store::record::PersonId;
use crate::store::subscription::{self, Audience, OPEN_DEATHS, carried};
use crate::store::{Store, StoreError};

/// The pseudonyms one message of a load is made from.
pub const STEP: i64 = 50;

/// Begins the load of each subscription that carries another domain than its
/// load has, and ends the one of a subscription that carries none.
///
/// Returns the clients of the subscriptions whose domain no longer names them.
///
/// # Errors
/// Returns [`StoreError::Query`] when a statement fails.
pub async fn align(connection: &mut PgConnection) -> Result<Vec<String>, StoreError> {
    let ended: Vec<Option<String>> = sqlx::query_scalar(concat!(
        "UPDATE pix.pseudonym_load l SET domain_id = NULL
         WHERE l.domain_id IS NOT NULL AND NOT EXISTS (
             SELECT 1 FROM pix.subscription s CROSS JOIN LATERAL ",
        carried!(),
        " WHERE s.id = l.subscription_id AND s.deleted_at IS NULL AND d.id = l.domain_id)
         RETURNING (SELECT o.client_id FROM pix.subscription o WHERE o.id = l.subscription_id)"
    ))
    .fetch_all(&mut *connection)
    .await?;
    sqlx::query(concat!(
        "INSERT INTO pix.pseudonym_load AS l (subscription_id, domain_id)
         SELECT s.id, d.id FROM pix.subscription s CROSS JOIN LATERAL ",
        carried!(),
        " WHERE s.deleted_at IS NULL
         ON CONFLICT (subscription_id) DO UPDATE
         SET domain_id = EXCLUDED.domain_id, after_person = NULL, questions = false, asked_at = now(),
             done_at = NULL
         WHERE l.domain_id IS DISTINCT FROM EXCLUDED.domain_id"
    ))
    .execute(&mut *connection)
    .await?;
    Ok(ended.into_iter().flatten().collect())
}

/// Begins the load of the subscription `id` anew, when it carries a domain.
///
/// # Errors
/// Returns [`StoreError::Query`] when a statement fails.
pub async fn begin(connection: &mut PgConnection, id: Uuid) -> Result<(), StoreError> {
    align(connection).await?;
    sqlx::query(
        "UPDATE pix.pseudonym_load SET after_person = NULL, questions = false, asked_at = now(),
             done_at = NULL
         WHERE subscription_id = $1 AND domain_id IS NOT NULL",
    )
    .bind(id)
    .execute(&mut *connection)
    .await?;
    Ok(())
}

/// Sends the subscription `id` the last word on each pseudonym that was in question, by a load
/// of their patients alone, or with every patient when one is under way.
///
/// # Errors
/// Returns [`StoreError::Query`] when the statement fails.
pub async fn questions(connection: &mut PgConnection, id: Uuid) -> Result<(), StoreError> {
    sqlx::query(
        "UPDATE pix.pseudonym_load
         SET questions = questions OR done_at IS NOT NULL, after_person = NULL,
             asked_at = now(), done_at = NULL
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
    let open: Option<(Uuid, Uuid, Option<Uuid>, bool)> =
        sqlx::query_as(sqlx::AssertSqlSafe(format!(
            "SELECT l.subscription_id, l.domain_id, l.after_person, l.questions {OPEN_LOADS}
         ORDER BY l.asked_at LIMIT 1 FOR UPDATE OF l SKIP LOCKED"
        )))
        .fetch_optional(&mut *transaction)
        .await
        .map_err(StoreError::from)?;
    let Some((id, domain, after, questions)) = open else {
        drop(transaction);
        return deaths(store).await;
    };
    let holders: Vec<Uuid> = sqlx::query_scalar(concat!(
        "SELECT n.id FROM (
             (SELECT s.person_id AS id FROM pix.pseudonym s
             WHERE s.domain_id = $1 AND ($2::uuid IS NULL OR s.person_id > $2) AND NOT $4
               AND NOT ",
        withdrawn!("s"),
        " ORDER BY s.person_id LIMIT $3)
             UNION
             (SELECT DISTINCT p.id FROM pix.pseudonym_question q
             JOIN pix.pseudonym s ON s.value = q.value AND s.domain_id = $1
             CROSS JOIN LATERAL (SELECT q.first_person UNION ALL
                                 SELECT o.person FROM pix.pseudonym_question_other o
                                 WHERE o.question = q.id) AS p (id)
             WHERE p.id IS NOT NULL AND ($2::uuid IS NULL OR p.id > $2)
              ORDER BY p.id LIMIT $3)
         ) n ORDER BY n.id LIMIT $3",
    ))
    .bind(domain)
    .bind(after)
    .bind(STEP)
    .bind(questions)
    .fetch_all(&mut *transaction)
    .await
    .map_err(StoreError::from)?;
    if !holders.is_empty() {
        let persons = active(&mut transaction, &holders).await?;
        merging::hold(&mut transaction, &persons, Vec::new()).await?;
        let mut subscriptions = subscription::fed_in(&mut *transaction, Audience::Sent).await?;
        subscriptions.retain(|fed| fed.id == id);
        let told = (persons.as_slice(), domain, Questions::All);
        tell_pseudonyms(&mut transaction, store, told, &subscriptions).await?;
    }
    sqlx::query(
        "UPDATE pix.pseudonym_load
         SET after_person = $2,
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

/// Writes the next message of the deaths that an upgrade made visible, for the subscription that
/// waits longest among those nothing else waits for, and returns whether one was open.
async fn deaths(store: &Store) -> Result<bool, FeedError> {
    let Some(settings) = store.feed() else {
        return Ok(false);
    };
    let mut transaction = store.pool().begin().await.map_err(StoreError::from)?;
    let open: Option<(Uuid, Option<Uuid>)> = sqlx::query_as(sqlx::AssertSqlSafe(format!(
        "SELECT l.subscription_id, l.after_person {OPEN_DEATHS}
         ORDER BY l.asked_at, l.subscription_id LIMIT 1 FOR UPDATE OF l SKIP LOCKED"
    )))
    .fetch_optional(&mut *transaction)
    .await
    .map_err(StoreError::from)?;
    let Some((id, after)) = open else {
        return Ok(false);
    };
    let dead: Vec<Uuid> = sqlx::query_scalar(
        "SELECT person_id FROM pix.person_served
         WHERE deceased IS NOT NULL AND ($1::uuid IS NULL OR person_id > $1)
         ORDER BY person_id LIMIT $2",
    )
    .bind(after)
    .bind(STEP)
    .fetch_all(&mut *transaction)
    .await
    .map_err(StoreError::from)?;
    if !dead.is_empty() {
        let persons = active(&mut transaction, &dead).await?;
        merging::hold(&mut transaction, &persons, Vec::new()).await?;
        let mut subscriptions = subscription::fed_in(&mut *transaction, Audience::Sent).await?;
        subscriptions.retain(|fed| fed.id == id);
        let changes: Vec<Change> = persons.into_iter().map(Change::Updated).collect();
        tell(
            &mut transaction,
            store,
            settings,
            (&changes, &subscriptions),
        )
        .await?;
    }
    sqlx::query(
        "UPDATE pix.death_load
         SET after_person = $2, done_at = CASE WHEN $2::uuid IS NULL THEN now() END
         WHERE subscription_id = $1",
    )
    .bind(id)
    .bind(dead.last())
    .execute(&mut *transaction)
    .await
    .map_err(StoreError::from)?;
    transaction.commit().await.map_err(StoreError::from)?;
    if dead.is_empty() {
        tracing::info!(subscription = %id, "the deaths the upgrade made visible are sent");
    }
    Ok(true)
}

/// The active persons `holders` are, each merged one as its survivor, once.
pub(super) async fn active(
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
