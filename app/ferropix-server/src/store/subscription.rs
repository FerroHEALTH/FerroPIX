// SPDX-FileCopyrightText: Cadasto B.V.
// SPDX-License-Identifier: BUSL-1.1

//! The PMIR subscriptions the Registry keeps (PMIR 1.6.0 §2:3.94.4.1.3).
//!
//! Each is the `Subscription` as the subscriber wrote it, with the Registry's
//! own id and status, its criteria and its channel endpoint beside it.
//!
//! A create activates the subscription at once, so it is stored `active`
//! (§2:3.94.4.1.3: "When the subscription has been activated, the
//! Subscription Resource status shall be changed to active"). An update with
//! status `off` disables it and one with `requested` activates it again
//! (§2:3.94.4.4). A delete marks the row deleted and keeps it (§2:3.94.4.5).
//!
//! `error` says that the subscriber does not take its messages and why
//! (§2:3.94.4.1.3). It ends nothing: the messages go on waiting, new ones wait
//! behind them, and the first that is taken makes the subscription `active`
//! again. Only `off` and a delete stop them. No text of PMIR says what an error
//! stops, so this is our own design.

use fhir_types::r4::extension::{Extension, ExtensionValue};
use fhir_types::r4::subscription::Subscription;
use ihe_iti::pmir::server::subscription::RequestedSubscription;
use sqlx::PgConnection;
use uuid::Uuid;

use crate::store::{Store, StoreError};

/// The extension by which a `Subscription` states that its feed goes on with the
/// first message the subscriber did not take, `true` on each one the Registry
/// answers with.
///
/// Its definition is served at this address (`website/landing/fhir/`). PMIR 1.6.0
/// does not say whether a Registry resumes there, so a subscriber reads it here
/// before it relies on it.
pub const RESUMES: &str = "https://ferropix.eu/fhir/StructureDefinition/subscription-resumes";

/// What became of an update.
#[derive(Debug, Clone, PartialEq)]
pub enum Updated {
    /// The subscription, as it now stands.
    Done(Box<Subscription>),
    /// No live subscription has the id.
    NotFound,
    /// The update asked for a status the subscriber may not set: only
    /// `off` and `requested` (§2:3.94.4.4).
    Status,
}

/// Stores `requested` as a new, active subscription and returns it with its
/// id.
///
/// # Errors
/// Returns [`StoreError::Query`] when the statement fails.
pub async fn create(
    connection: &mut PgConnection,
    requested: &RequestedSubscription,
) -> Result<Subscription, StoreError> {
    let id = Uuid::now_v7();
    let resource = stored(requested, id, "active");
    sqlx::query(
        "INSERT INTO pix.subscription (id, resource, status, criteria, endpoint)
         VALUES ($1, $2, 'active', $3, $4)",
    )
    .bind(id)
    .bind(sqlx::types::Json(&resource))
    .bind(criteria(requested))
    .bind(requested.endpoint().as_str())
    .execute(&mut *connection)
    .await?;
    Ok(resuming(resource))
}

/// Reads the live subscription `id`, `None` when there is none.
///
/// # Errors
/// Returns [`StoreError::Query`] when the statement fails.
pub async fn read(store: &Store, id: Uuid) -> Result<Option<Subscription>, StoreError> {
    let found: Option<(sqlx::types::Json<Subscription>, String, Option<String>)> = sqlx::query_as(
        "SELECT resource, status, error FROM pix.subscription WHERE id = $1 AND deleted_at IS NULL",
    )
    .bind(id)
    .fetch_optional(store.pool())
    .await?;
    Ok(found.map(|(resource, status, error)| {
        let mut resource = resource.0;
        resource.status = status.as_str().into();
        resource.error = error.map(|error| error.as_str().into());
        resuming(resource)
    }))
}

/// Replaces the live subscription `id` with `requested`, enabling or
/// disabling it by the status it states (§2:3.94.4.4).
///
/// An enable starts at the first message the subscriber did not take, at once
/// and with every attempt before it. The messages that wait go to the endpoint
/// the update states.
///
/// # Errors
/// Returns [`StoreError::Query`] when the statement fails.
pub async fn update(
    connection: &mut PgConnection,
    id: Uuid,
    requested: &RequestedSubscription,
) -> Result<Updated, StoreError> {
    let status = match requested.status() {
        "off" => "off",
        "requested" => "active",
        _ => return Ok(Updated::Status),
    };
    let resource = stored(requested, id, status);
    let changed = sqlx::query(
        "UPDATE pix.subscription
         SET resource = $2, status = $3, criteria = $4, endpoint = $5, error = NULL
         WHERE id = $1 AND deleted_at IS NULL",
    )
    .bind(id)
    .bind(sqlx::types::Json(&resource))
    .bind(status)
    .bind(criteria(requested))
    .bind(requested.endpoint().as_str())
    .execute(&mut *connection)
    .await?
    .rows_affected();
    if changed == 0 {
        return Ok(Updated::NotFound);
    }
    sqlx::query(
        "UPDATE pix.outbox
         SET destination = $2,
             attempts = CASE WHEN $3 THEN 0 ELSE attempts END,
             next_at = CASE WHEN $3 THEN now() ELSE next_at END
         WHERE subscription_id = $1 AND delivered_at IS NULL AND abandoned_at IS NULL",
    )
    .bind(id)
    .bind(requested.endpoint().as_str())
    .bind(status == "active")
    .execute(&mut *connection)
    .await?;
    Ok(Updated::Done(Box::new(resuming(resource))))
}

/// Deletes the live subscription `id`, returning whether there was one. What
/// waited for it is settled as abandoned, so its retention ends it.
///
/// # Errors
/// Returns [`StoreError::Query`] when the statement fails.
pub async fn delete(connection: &mut PgConnection, id: Uuid) -> Result<bool, StoreError> {
    let changed = sqlx::query(
        "UPDATE pix.subscription SET deleted_at = now(), status = 'off'
         WHERE id = $1 AND deleted_at IS NULL",
    )
    .bind(id)
    .execute(&mut *connection)
    .await?
    .rows_affected();
    sqlx::query(
        "UPDATE pix.outbox SET abandoned_at = now()
         WHERE subscription_id = $1 AND delivered_at IS NULL AND abandoned_at IS NULL",
    )
    .bind(id)
    .execute(&mut *connection)
    .await?;
    Ok(changed > 0)
}

/// One subscription the changes are written for, as the ITI-93 sender reads it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Fed {
    /// The subscription's id.
    pub id: Uuid,
    /// Its criteria, as written.
    pub criteria: String,
    /// Its channel endpoint.
    pub endpoint: String,
    /// The media type its channel asks the messages in (FHIR R4
    /// `Subscription.channel.payload`).
    pub payload: String,
}

/// What the Registry sends a subscriber with.
///
/// It holds the Registry's FHIR base, the Master Patient Identification
/// Domain's system, the attempts after which a subscription is in `error`
/// (`[pmir.feed]`), and
/// what wakes the sender once a message is committed.
#[derive(Debug, Clone)]
pub struct FeedSettings {
    /// The Registry's FHIR base, `{public_base_url}/fhir`, the messages'
    /// source (PMIR 1.6.0 §2:3.93.4.1.3).
    pub registry: url::Url,
    /// The system of the Master Patient Identification Domain, the public
    /// base URL.
    pub master: String,
    /// The attempts of one message after which its subscription is in `error`.
    pub max_attempts: u32,
    /// What wakes the outbox sender.
    pub wake: crate::store::outbox::Wake,
}

/// Returns every live subscription that is `active` or in `error`, by id.
///
/// A disabled or deleted one is sent nothing (§2:3.94.4.4, §2:3.94.4.5), and one
/// in error receives what it missed once it takes its messages again.
///
/// # Errors
/// Returns [`StoreError::Query`] when the statement fails.
pub async fn fed(store: &Store) -> Result<Vec<Fed>, StoreError> {
    fed_in(store.pool()).await
}

/// Returns the subscriptions [`fed`] does, through `executor`: a transaction that
/// changes a person reads them inside itself.
///
/// # Errors
/// Returns [`StoreError::Query`] when the statement fails.
pub async fn fed_in<'c, E>(executor: E) -> Result<Vec<Fed>, StoreError>
where
    E: sqlx::PgExecutor<'c>,
{
    let rows: Vec<(Uuid, String, String, Option<String>)> = sqlx::query_as(
        "SELECT id, criteria, endpoint, resource #>> '{channel,payload}' FROM pix.subscription
         WHERE status IN ('active', 'error') AND deleted_at IS NULL ORDER BY id",
    )
    .fetch_all(executor)
    .await?;
    Ok(rows
        .into_iter()
        .map(|(id, criteria, endpoint, payload)| Fed {
            id,
            criteria,
            endpoint,
            payload: payload.unwrap_or_default(),
        })
        .collect())
}

/// Returns the headers the live subscription `id` asks each message to carry
/// (FHIR R4 `Subscription.channel.header`), empty when it asks none or is
/// gone.
///
/// # Errors
/// Returns [`StoreError::Query`] when the statement fails.
pub async fn headers(store: &Store, id: Uuid) -> Result<Vec<String>, StoreError> {
    let headers: Option<sqlx::types::Json<Vec<String>>> = sqlx::query_scalar(
        "SELECT coalesce(resource #> '{channel,header}', '[]'::jsonb) FROM pix.subscription
         WHERE id = $1 AND deleted_at IS NULL",
    )
    .bind(id)
    .fetch_optional(store.pool())
    .await?;
    Ok(headers.map_or_default(|headers| headers.0))
}

/// Sets the subscription `id` to `error` with `text`, its latest failure.
///
/// The sender does so once its message was tried as often as `[pmir.feed]` allows (PMIR 1.6.0
/// §2:3.94.4.1.3); returns whether it is one that is sent to.
///
/// # Errors
/// Returns [`StoreError::Query`] when the statement fails.
pub async fn failed(store: &Store, id: Uuid, text: &str) -> Result<bool, StoreError> {
    let changed = sqlx::query(
        "UPDATE pix.subscription SET status = 'error', error = $2
         WHERE id = $1 AND status IN ('active', 'error') AND deleted_at IS NULL",
    )
    .bind(id)
    .bind(text)
    .execute(store.pool())
    .await?
    .rows_affected();
    Ok(changed > 0)
}

/// The last delivery to one live subscription, as the dependency report
/// names it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LastDelivery {
    /// The channel endpoint.
    pub endpoint: String,
    /// Whether the subscription is in error, with the error text.
    pub error: Option<String>,
    /// Whether the latest attempted message was delivered, with its last
    /// failure when it was not; `None` before the first attempt.
    pub last: Option<Result<(), String>>,
    /// When the latest message was delivered, RFC 3339 UTC.
    pub at: Option<String>,
}

/// Returns the last delivery to every live subscription, by id.
///
/// # Errors
/// Returns [`StoreError::Query`] when the statement fails.
pub async fn deliveries(store: &Store) -> Result<Vec<LastDelivery>, StoreError> {
    type Row = (
        String,
        String,
        Option<String>,
        Option<bool>,
        Option<String>,
        Option<String>,
    );
    let rows: Vec<Row> = sqlx::query_as(
        "SELECT s.endpoint, s.status, s.error, o.delivered_at IS NOT NULL, o.last_failure,
                to_char(o.delivered_at AT TIME ZONE 'UTC', 'YYYY-MM-DD\"T\"HH24:MI:SS\"Z\"')
         FROM pix.subscription s
         LEFT JOIN LATERAL (
             SELECT delivered_at, last_failure FROM pix.outbox
             WHERE subscription_id = s.id AND attempts > 0
             ORDER BY created_at DESC, id DESC LIMIT 1) o ON true
         WHERE s.deleted_at IS NULL ORDER BY s.id",
    )
    .fetch_all(store.pool())
    .await?;
    Ok(rows
        .into_iter()
        .map(
            |(endpoint, status, error, delivered, failure, at)| LastDelivery {
                endpoint,
                error: (status == "error").then(|| error.unwrap_or_default()),
                last: delivered.map(|delivered| {
                    if delivered {
                        Ok(())
                    } else {
                        Err(failure.unwrap_or_default())
                    }
                }),
                at,
            },
        )
        .collect())
}

/// The resource as stored: the subscriber's, with the Registry's id and
/// `status`.
fn stored(requested: &RequestedSubscription, id: Uuid, status: &str) -> Subscription {
    let mut resource = requested.resource().clone();
    resource.id = Some(id.to_string());
    resource.status = status.into();
    resource.error = None;
    // A subscriber that writes back what it read carries the Registry's statement.
    resource
        .extension
        .retain(|extension| extension.url != RESUMES);
    resource
}

/// `resource` with the Registry's statement that its feed resumes ([`RESUMES`]).
fn resuming(mut resource: Subscription) -> Subscription {
    resource.extension.push(Extension {
        url: RESUMES.to_owned(),
        value: Some(ExtensionValue::Boolean(true.into())),
        ..Extension::default()
    });
    resource
}

/// The criteria text the subscription states.
fn criteria(requested: &RequestedSubscription) -> String {
    requested
        .resource()
        .criteria
        .value
        .clone()
        .unwrap_or_default()
}
