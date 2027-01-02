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
//!
//! A subscription belongs to the client that made it, and to any other it is
//! not there. PMIR asks that a subscriber is authorized (§2:3.94.5) and does not
//! say for which subscription, so this is our own design. One made before the
//! client was on record is claimed by the first update that states its endpoint
//! and its headers exactly, or given to a client by an administrator. One with no
//! header value has nothing that proves a claim, so only an administrator gives it.

use fhir_types::r4::extension::{Extension, ExtensionValue};
use fhir_types::r4::subscription::Subscription;
use ihe_iti::pmir::server::subscription::RequestedSubscription;
use sqlx::PgConnection;
use uuid::Uuid;

use crate::feed::load;
use crate::store::channel_header::{Headers, NoValue};
use crate::store::outbox::Claimed;
use crate::store::seal::Sealer;
use crate::store::subscriber::{self, PSEUDONYMS, Told};
use crate::store::{Store, StoreError};

/// The loads of the deaths an upgrade made visible that are not over, of the
/// subscriptions nothing else waits for.
pub(crate) const OPEN_DEATHS: &str =
    "FROM pix.death_load l JOIN pix.subscription s ON s.id = l.subscription_id
     WHERE l.done_at IS NULL AND s.status IN ('active', 'error') AND s.deleted_at IS NULL
       AND NOT EXISTS (SELECT 1 FROM pix.outbox o
                       WHERE o.subscription_id = l.subscription_id
                         AND o.delivered_at IS NULL AND o.abandoned_at IS NULL)";

/// The extension by which a `Subscription` states that its feed goes on with the
/// first message the subscriber did not take, `true` on each one the Registry
/// answers with.
///
/// Its definition is served at this address (`website/landing/fhir/`). PMIR 1.6.0
/// does not say whether a Registry resumes there, so a subscriber reads it here
/// before it relies on it.
pub const RESUMES: &str = "https://ferropix.eu/fhir/StructureDefinition/subscription-resumes";

/// The one pseudonymisation domain whose pseudonyms the messages of the
/// subscription `s` carry, as the subquery `d (id, namespace)` of no or one
/// row.
///
/// The domain names the client that made the subscription, which reads its
/// pseudonyms. A client named by two domains gets those of neither.
// NOTE: GDPR Art 4(5): one message with the pseudonyms of two domains links them.
macro_rules! carried {
    () => {
        "(SELECT (array_agg(p.id))[1] AS id, (array_agg(p.namespace))[1] AS namespace
          FROM pix.pseudonym_domain p
          WHERE p.retired_at IS NULL AND s.client_id = ANY(p.subscriber_client_ids)
            AND s.client_id = ANY(p.consumer_client_ids || p.reader_client_ids)
          HAVING count(*) = 1) d"
    };
}
pub(crate) use carried;

/// Whether the subscription `s` is past the end its subscriber stated. An end PostgreSQL
/// cannot read is none.
macro_rules! past_end {
    () => {
        "(CASE WHEN pg_input_is_valid(s.resource ->> 'end', 'timestamptz')
               THEN (s.resource ->> 'end')::timestamptz <= now() END) IS TRUE"
    };
}

pub(crate) use past_end;

/// What became of an update.
#[derive(Debug, Clone, PartialEq)]
pub enum Updated {
    /// The subscription, as it now stands.
    Done {
        /// The subscription.
        subscription: Box<Subscription>,
        /// Whether the update claimed one that had no client on record.
        claimed: bool,
    },
    /// The client has no live subscription of the id.
    NotFound,
    /// The update asked for a status the subscriber may not set: only
    /// `off` and `requested` (§2:3.94.4.4).
    Status,
    /// A header states no value, and the Registry holds none for it.
    Header,
}

/// Stores `requested` as a new, active subscription of the client `client` and
/// returns it with its id, or [`NoValue`] for a header that states no value.
///
/// # Errors
/// Returns [`StoreError::Query`] when the statement fails and
/// [`StoreError::Seal`] when its headers cannot be sealed.
pub async fn create(
    connection: &mut PgConnection,
    keys: &Sealer,
    requested: &RequestedSubscription,
    client: &str,
) -> Result<Result<Subscription, NoValue>, StoreError> {
    let id = Uuid::now_v7();
    let (resource, headers) = stored(requested, id, "active");
    let headers = match headers.settled(&Headers::default()) {
        Ok(headers) => headers,
        Err(refused) => return Ok(Err(refused)),
    };
    let (sealed, key) = headers.sealed(keys, id)?.unzip();
    sqlx::query(
        "INSERT INTO pix.subscription
             (id, resource, status, criteria, endpoint, client_id, headers_sealed, key_id)
         VALUES ($1, $2, 'active', $3, $4, $5, $6, $7)",
    )
    .bind(id)
    .bind(sqlx::types::Json(&resource))
    .bind(criteria(requested))
    .bind(requested.endpoint().as_str())
    .bind(client)
    .bind(sealed)
    .bind(key)
    .execute(&mut *connection)
    .await?;
    load::begin(&mut *connection, id).await?;
    let told = subscriber::told(&mut *connection, &[client]).await?;
    let told = told.get(client).cloned().unwrap_or_default();
    Ok(Ok(answered(resource, &headers, &told)))
}

/// Reads the live subscription `id` of the client `client`, `None` when it has
/// none of that id.
///
/// # Errors
/// Returns [`StoreError::Query`] when the statement fails and
/// [`StoreError::Seal`] when its headers do not open.
pub async fn read(
    store: &Store,
    id: Uuid,
    client: &str,
) -> Result<Option<Subscription>, StoreError> {
    type Row = (
        sqlx::types::Json<Subscription>,
        String,
        Option<String>,
        Option<Vec<u8>>,
    );
    let found: Option<Row> = sqlx::query_as(
        "SELECT resource, status, error, headers_sealed FROM pix.subscription
         WHERE id = $1 AND client_id = $2 AND deleted_at IS NULL",
    )
    .bind(id)
    .bind(client)
    .fetch_optional(store.pool())
    .await?;
    let told = subscriber::told(store.pool(), &[client]).await?;
    let told = told.get(client).cloned().unwrap_or_default();
    found
        .map(|(resource, status, error, sealed)| {
            let mut resource = resource.0;
            resource.status = status.as_str().into();
            resource.error = error.map(|error| error.as_str().into());
            let headers = Headers::opened(store.sealer(), id, sealed.as_deref())?;
            Ok(answered(resource, &headers, &told))
        })
        .transpose()
}

/// Replaces the live subscription `id` of the client `client` with `requested`,
/// enabling or disabling it by the status it states (§2:3.94.4.4).
///
/// An enable starts at the first message the subscriber did not take, at once
/// and with every attempt before it. The messages that wait go to the endpoint
/// the update states. A subscription with no client on record becomes that of
/// `client` when `requested` states its endpoint and its headers exactly, one of
/// them with a value ([`Headers::prove`]). A
/// header stated by its name alone keeps its value while the endpoint stays
/// the same, so no value goes to an endpoint it was not written for.
///
/// # Errors
/// Returns [`StoreError::Query`] when a statement fails and
/// [`StoreError::Seal`] when its headers do not open or cannot be sealed.
pub async fn update(
    connection: &mut PgConnection,
    keys: &Sealer,
    id: Uuid,
    requested: &RequestedSubscription,
    client: &str,
) -> Result<Updated, StoreError> {
    let status = match requested.status() {
        "off" => "off",
        "requested" => "active",
        _ => return Ok(Updated::Status),
    };
    let held: Option<(Option<String>, String, Option<Vec<u8>>)> = sqlx::query_as(
        "SELECT client_id, endpoint, headers_sealed FROM pix.subscription
         WHERE id = $1 AND deleted_at IS NULL FOR UPDATE",
    )
    .bind(id)
    .fetch_optional(&mut *connection)
    .await?;
    let Some((owner, endpoint, sealed)) = held else {
        return Ok(Updated::NotFound);
    };
    let same_endpoint = endpoint == requested.endpoint().as_str();
    let held = Headers::opened(keys, id, sealed.as_deref())?;
    let (resource, headers) = stored(requested, id, status);
    let theirs = match &owner {
        Some(owner) => owner == client,
        None => same_endpoint && headers.prove(&held),
    };
    if !theirs {
        return Ok(Updated::NotFound);
    }
    let kept = if same_endpoint {
        held
    } else {
        Headers::default()
    };
    let Ok(headers) = headers.settled(&kept) else {
        return Ok(Updated::Header);
    };
    let (sealed, key) = headers.sealed(keys, id)?.unzip();
    sqlx::query(
        "UPDATE pix.subscription
         SET resource = $2, status = $3, criteria = $4, endpoint = $5, error = NULL,
             client_id = $6, headers_sealed = $7, key_id = $8
         WHERE id = $1",
    )
    .bind(id)
    .bind(sqlx::types::Json(&resource))
    .bind(status)
    .bind(criteria(requested))
    .bind(requested.endpoint().as_str())
    .bind(client)
    .bind(sealed)
    .bind(key)
    .execute(&mut *connection)
    .await?;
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
    let told = subscriber::told(&mut *connection, &[client]).await?;
    let told = told.get(client).cloned().unwrap_or_default();
    if status == "active" {
        load::begin(&mut *connection, id).await?;
    }
    Ok(Updated::Done {
        subscription: Box::new(answered(resource, &headers, &told)),
        claimed: owner.is_none(),
    })
}

/// Gives the live subscription `id` to the client `client`, which an
/// administrator names, and returns whether there is one. Its messages carry
/// the pseudonyms that client reads from then on.
///
/// # Errors
/// Returns [`StoreError::Query`] when the statement fails.
pub async fn assign(
    connection: &mut PgConnection,
    id: Uuid,
    client: &str,
) -> Result<bool, StoreError> {
    let changed = sqlx::query(
        "UPDATE pix.subscription SET client_id = $2 WHERE id = $1 AND deleted_at IS NULL",
    )
    .bind(id)
    .bind(client)
    .execute(&mut *connection)
    .await?
    .rows_affected();
    if changed == 0 {
        return Ok(false);
    }
    load::begin(&mut *connection, id).await?;
    Ok(true)
}

/// One live subscription as an administrator sees it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Listed {
    /// Its id.
    pub id: Uuid,
    /// The client it belongs to, `None` for one made before that was on record.
    pub client: Option<String>,
    /// Whether it belongs to nobody and its headers can prove a claim.
    pub claimable: bool,
    /// Its channel endpoint.
    pub endpoint: String,
    /// `active`, `off` or `error`.
    pub status: String,
    /// The names of the headers it asks for.
    pub headers: Vec<String>,
    /// When it was made, RFC 3339 UTC.
    pub made_at: String,
    /// What its messages carry of the pseudonyms its client may read.
    pub told: Told,
}

/// Returns every live subscription, those with no client on record first and
/// then the oldest first.
///
/// # Errors
/// Returns [`StoreError::Query`] when the statement fails and
/// [`StoreError::Seal`] when headers do not open.
pub async fn list(store: &Store) -> Result<Vec<Listed>, StoreError> {
    type Row = (
        Uuid,
        Option<String>,
        String,
        String,
        Option<Vec<u8>>,
        String,
    );
    let rows: Vec<Row> = sqlx::query_as(
        "SELECT id, client_id, endpoint, status, headers_sealed,
                to_char(created_at AT TIME ZONE 'UTC', 'YYYY-MM-DD\"T\"HH24:MI:SS\"Z\"')
         FROM pix.subscription WHERE deleted_at IS NULL
         ORDER BY client_id IS NOT NULL, created_at, id",
    )
    .fetch_all(store.pool())
    .await?;
    let clients: Vec<&str> = rows.iter().filter_map(|row| row.1.as_deref()).collect();
    let told = subscriber::told(store.pool(), &clients).await?;
    rows.into_iter()
        .map(|(id, client, endpoint, status, sealed, made_at)| {
            let told = client.as_ref().and_then(|client| told.get(client));
            let headers = Headers::opened(store.sealer(), id, sealed.as_deref())?;
            Ok(Listed {
                id,
                claimable: client.is_none() && headers.prove(&headers),
                client,
                endpoint,
                status,
                headers: headers.names(),
                made_at,
                told: told.cloned().unwrap_or_default(),
            })
        })
        .collect()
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
    /// The pseudonymisation domain whose pseudonyms its messages carry.
    pub carries: Option<Carries>,
}

/// A pseudonymisation domain whose pseudonyms a subscription carries.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Carries {
    /// The domain's id.
    pub domain: Uuid,
    /// Its namespace, the pseudonyms' system.
    pub namespace: String,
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

/// Which subscriptions a change is told to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Audience {
    /// Those that are sent to: `active` or in `error`.
    Sent,
    /// Those that hold what they were told before, which an erasure tells (GDPR Art. 19):
    /// one its subscriber disabled finds the message when it is enabled. One past the end its
    /// subscriber stated is left out, since an update holds the demographics of who stays.
    Holding,
    /// Those, the ones past the end their subscriber stated, and the ones that are ending
    /// ([`crate::store::ending`]), for a deletion.
    Deleted,
}

/// Returns every live subscription that is `active` or in `error`, by id.
///
/// A disabled or deleted one is sent nothing (§2:3.94.4.4, §2:3.94.4.5), and one
/// in error receives what it missed once it takes its messages again.
///
/// # Errors
/// Returns [`StoreError::Query`] when the statement fails.
pub async fn fed(store: &Store) -> Result<Vec<Fed>, StoreError> {
    fed_in(store.pool(), Audience::Sent).await
}

/// Returns every subscription of `audience`, by id, through `executor`: a transaction that
/// changes a person reads them inside itself.
///
/// One past the end its subscriber stated is told of a deletion alone, since it may hold the
/// patient ([`Audience::Deleted`]).
///
/// # Errors
/// Returns [`StoreError::Query`] when the statement fails.
pub async fn fed_in<'c, E>(executor: E, audience: Audience) -> Result<Vec<Fed>, StoreError>
where
    E: sqlx::PgExecutor<'c>,
{
    type Row = (
        Uuid,
        String,
        String,
        Option<String>,
        Option<Uuid>,
        Option<String>,
    );
    // NOTE: FHIR R4 Subscription.end: "The time for the server to turn the subscription off."
    let rows: Vec<Row> =
        sqlx::query_as(concat!(
        "SELECT s.id, s.criteria, s.endpoint, s.resource #>> '{channel,payload}', d.id, d.namespace
         FROM pix.subscription s LEFT JOIN LATERAL ",
        carried!(),
        " ON true
         WHERE (s.deleted_at IS NULL AND ($1 OR s.status IN ('active', 'error'))
                AND ($2 OR NOT ", past_end!(), "))
            OR ($2 AND s.ending_until > now())
         ORDER BY s.id"
    ))
        .bind(audience != Audience::Sent)
        .bind(audience == Audience::Deleted)
        .fetch_all(executor)
        .await?;
    Ok(rows
        .into_iter()
        .map(|(id, criteria, endpoint, payload, domain, namespace)| Fed {
            id,
            criteria,
            endpoint,
            payload: payload.unwrap_or_default(),
            carries: domain
                .zip(namespace)
                .map(|(domain, namespace)| Carries { domain, namespace }),
        })
        .collect())
}

/// Returns whether the messages of the subscription `id`, live or ending, carry the
/// pseudonyms of `domain` now.
///
/// # Errors
/// Returns [`StoreError::Query`] when the statement fails.
pub async fn carries(store: &Store, id: Uuid, domain: Uuid) -> Result<bool, StoreError> {
    Ok(sqlx::query_scalar(concat!(
        "SELECT EXISTS (SELECT 1 FROM pix.subscription s CROSS JOIN LATERAL ",
        carried!(),
        " WHERE s.id = $1 AND (s.deleted_at IS NULL OR s.ending_until IS NOT NULL) AND d.id = $2)"
    ))
    .bind(id)
    .bind(domain)
    .fetch_one(store.pool())
    .await?)
}

/// Returns the headers the claimed `row` is sent with (FHIR R4
/// `Subscription.channel.header`), empty for one of another channel and for a subscription
/// that asks none; `None` when the row is not to be sent now.
///
/// That is one settled since its claim, one that goes to another address by now, and one
/// whose subscription ended or is disabled (PMIR 1.6.0 §2:3.94.4.4 and §2:3.94.4.5). An
/// ending one is sent to within its time ([`crate::store::ending`]).
///
/// # Errors
/// Returns [`StoreError::Query`] when the statement fails and
/// [`StoreError::Seal`] when the headers do not open.
pub async fn sending(store: &Store, row: &Claimed) -> Result<Option<Headers>, StoreError> {
    let sent: Option<Option<Vec<u8>>> = sqlx::query_scalar(
        "SELECT s.headers_sealed
         FROM pix.outbox o LEFT JOIN pix.subscription s ON s.id = o.subscription_id
         WHERE o.id = $1 AND o.destination = $2
           AND o.delivered_at IS NULL AND o.abandoned_at IS NULL
           AND (o.subscription_id IS NULL
             OR (s.status IN ('active', 'error') AND s.deleted_at IS NULL)
             OR s.ending_until > now())",
    )
    .bind(row.id)
    .bind(&row.destination)
    .fetch_optional(store.pool())
    .await?;
    let Some(sealed) = sent else {
        return Ok(None);
    };
    match row.subscription {
        Some(id) => Headers::opened(store.sealer(), id, sealed.as_deref()).map(Some),
        None => Ok(Some(Headers::default())),
    }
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

/// `endpoint` without its user, its password and its query, each of which may
/// hold a credential; empty for a text that is no URL.
#[must_use]
pub fn address(endpoint: &str) -> String {
    let Ok(url) = url::Url::parse(endpoint) else {
        return String::new();
    };
    format!("{}{}", url.origin().ascii_serialization(), url.path())
}

/// The resource as stored: the subscriber's, with the Registry's id and
/// `status`, and beside it the headers it states.
fn stored(requested: &RequestedSubscription, id: Uuid, status: &str) -> (Subscription, Headers) {
    let mut resource = requested.resource().clone();
    let headers = Headers::taken(&mut resource);
    resource.id = Some(id.to_string());
    resource.status = status.into();
    resource.error = None;
    // A subscriber that writes back what it read carries the Registry's statements.
    resource
        .extension
        .retain(|extension| extension.url != RESUMES && extension.url != PSEUDONYMS);
    (resource, headers)
}

/// `resource` as the Registry answers it: with the names of its `headers`, the
/// statement that its feed resumes ([`RESUMES`]) and what it carries of the
/// pseudonyms ([`PSEUDONYMS`]).
fn answered(mut resource: Subscription, headers: &Headers, told: &Told) -> Subscription {
    resource.channel.header = headers
        .names()
        .into_iter()
        .map(|name| name.as_str().into())
        .collect();
    resource.extension.push(Extension {
        url: RESUMES.to_owned(),
        value: Some(ExtensionValue::Boolean(true.into())),
        ..Extension::default()
    });
    resource.extension.push(told.extension());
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

#[cfg(test)]
mod tests {
    use super::address;

    #[test]
    fn an_address_shows_no_user_no_password_and_no_query() {
        assert_eq!(
            "https://lab.example.org:8443/pmir",
            address("https://user:s3cret@lab.example.org:8443/pmir?key=s3cret#s3cret")
        );
        assert_eq!("", address("no url"));
    }
}
