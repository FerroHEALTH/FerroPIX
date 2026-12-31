// SPDX-FileCopyrightText: Cadasto B.V.
// SPDX-License-Identifier: BUSL-1.1

//! What the feed of a client carries of the pseudonyms it may read.
//!
//! A client that reads the pseudonyms of a domain gets them in its feed only when
//! the domain names it as a subscriber. One that is not named is told so in the
//! answer to its `Subscription`, and its operator in the log, the operator API and
//! the console. PMIR 1.6.0 says nothing of a pseudonym: our own design.

use std::collections::BTreeMap;

use fhir_types::r4::extension::{Extension, ExtensionValue};
use uuid::Uuid;

use crate::store::subscription::{Carries, carried, past_end};
use crate::store::{Store, StoreError};

/// The extension by which a `Subscription` states whether its messages carry
/// pseudonyms ([`CARRIED`]), and in words what the client may read and is not
/// sent ([`TEXT`]).
///
/// Its definition is served at this address (`website/landing/fhir/`).
pub const PSEUDONYMS: &str = "https://ferropix.eu/fhir/StructureDefinition/subscription-pseudonyms";

/// The part of [`PSEUDONYMS`] that is `true` when the messages carry pseudonyms.
pub const CARRIED: &str = "carried";

/// The part of [`PSEUDONYMS`] that says in words what is not sent.
pub const TEXT: &str = "text";

/// What a client is told that may read no pseudonym, whether or not any exist.
pub const NONE: &str = "This feed carries no pseudonyms.";

/// What a client is told that may read pseudonyms, none of which its feed carries.
pub const LEFT_OUT: &str = "This feed carries no pseudonyms, and this client may read some. To get them here, ask the administrator of FerroPIX to add this client to subscriber_client_ids of exactly one pseudonym domain.";

/// What a client is told whose feed carries the pseudonyms of one of the domains it
/// may read.
pub const OTHERS_LEFT_OUT: &str = "This feed carries the pseudonyms of one pseudonym domain. This client may read those of another too, and a feed never carries the pseudonyms of two.";

/// The pseudonymisation domains a client may read, by what its feed does with them.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Told {
    /// The one whose pseudonyms its feed carries.
    pub carries: Option<Carries>,
    /// Those whose pseudonyms it does not carry, by namespace.
    pub left_out: Vec<Carries>,
}

impl Told {
    /// The statement of it on the client's `Subscription`, which names no domain.
    pub(crate) fn extension(&self) -> Extension {
        let text = match (&self.carries, self.left_out.is_empty()) {
            (None, true) => Some(NONE),
            (None, false) => Some(LEFT_OUT),
            (Some(_), true) => None,
            (Some(_), false) => Some(OTHERS_LEFT_OUT),
        };
        let carried = ExtensionValue::Boolean(self.carries.is_some().into());
        let mut parts = vec![part(CARRIED, carried)];
        parts.extend(text.map(|text| part(TEXT, ExtensionValue::String(text.into()))));
        Extension {
            url: PSEUDONYMS.to_owned(),
            extension: parts,
            ..Extension::default()
        }
    }

    /// Warns of each domain `client` may read whose pseudonyms a feed without any
    /// does not carry.
    fn warn(&self, client: &str) {
        if self.carries.is_some() {
            return;
        }
        for domain in &self.left_out {
            tracing::warn!(
                client,
                namespace = domain.namespace.as_str(),
                "a subscriber may read the pseudonyms of a domain and its feed carries none; name the client in subscriber_client_ids of exactly one domain if it takes them"
            );
        }
    }
}

/// The part `url` of an extension, with `value`.
fn part(url: &str, value: ExtensionValue) -> Extension {
    Extension {
        url: url.to_owned(),
        value: Some(value),
        ..Extension::default()
    }
}

/// Returns what the feed of each of `clients` carries. One that may read no domain
/// is not in it.
///
/// # Errors
/// Returns [`StoreError::Query`] when the statement fails.
pub async fn told<'c, E>(
    executor: E,
    clients: &[&str],
) -> Result<BTreeMap<String, Told>, StoreError>
where
    E: sqlx::PgExecutor<'c>,
{
    let rows: Vec<(String, Uuid, String, bool)> = sqlx::query_as(concat!(
        "SELECT s.client_id, r.id, r.namespace, r.id IS NOT DISTINCT FROM d.id
         FROM (SELECT DISTINCT unnest($1::text[]) AS client_id) s
         JOIN pix.pseudonym_domain r ON r.retired_at IS NULL
              AND s.client_id = ANY(r.consumer_client_ids || r.reader_client_ids)
         LEFT JOIN LATERAL ",
        carried!(),
        " ON true ORDER BY s.client_id, r.namespace"
    ))
    .bind(clients)
    .fetch_all(executor)
    .await?;
    let mut told = BTreeMap::<String, Told>::new();
    for (client, domain, namespace, carried) in rows {
        let of = told.entry(client).or_default();
        let domain = Carries { domain, namespace };
        if carried {
            of.carries = Some(domain);
        } else {
            of.left_out.push(domain);
        }
    }
    Ok(told)
}

/// Warns of each client whose live subscription is sent to and carries none of the
/// pseudonyms the client may read: of those in `among`, or of all when it is `None`.
///
/// # Errors
/// Returns [`StoreError::Query`] when a statement fails.
pub async fn warn_left_out(store: &Store, among: Option<&[&str]>) -> Result<(), StoreError> {
    let clients: Vec<String> = sqlx::query_scalar(concat!(
        "SELECT DISTINCT s.client_id FROM pix.subscription s
         WHERE s.client_id IS NOT NULL AND s.deleted_at IS NULL
           AND s.status IN ('active', 'error')
           AND ($1::text[] IS NULL OR s.client_id = ANY($1))
           AND NOT ",
        past_end!()
    ))
    .bind(among)
    .fetch_all(store.pool())
    .await?;
    let clients: Vec<&str> = clients.iter().map(String::as_str).collect();
    for (client, told) in told(store.pool(), &clients).await? {
        told.warn(&client);
    }
    Ok(())
}

/// Warns as [`warn_left_out`] does of `clients`, whose subscriptions or lists a
/// committed change wrote. The change stands, so a failed read is logged alone.
pub(crate) async fn warn_written(store: &Store, clients: &[&str]) {
    if clients.is_empty() {
        return;
    }
    if let Err(error) = warn_left_out(store, Some(clients)).await {
        tracing::error!(error = %ferrohealth_server::run::chain(&error), "the pseudonyms a feed leaves out could not be read");
    }
}

/// Returns the clients that may read the pseudonyms of `domain`, have a live
/// subscription that is sent to, and are sent no pseudonyms, by name.
///
/// # Errors
/// Returns [`StoreError::Query`] when the statement fails.
pub async fn left_out_of<'c, E>(executor: E, domain: Uuid) -> Result<Vec<String>, StoreError>
where
    E: sqlx::PgExecutor<'c>,
{
    Ok(sqlx::query_scalar(concat!(
        "SELECT DISTINCT s.client_id
         FROM pix.subscription s
         JOIN pix.pseudonym_domain r ON r.id = $1 AND r.retired_at IS NULL
              AND s.client_id = ANY(r.consumer_client_ids || r.reader_client_ids)
         LEFT JOIN LATERAL ",
        carried!(),
        " ON true
         WHERE s.deleted_at IS NULL AND s.status IN ('active', 'error')
           AND d.id IS NULL AND NOT ",
        past_end!(),
        " ORDER BY s.client_id"
    ))
    .bind(domain)
    .fetch_all(executor)
    .await?)
}
