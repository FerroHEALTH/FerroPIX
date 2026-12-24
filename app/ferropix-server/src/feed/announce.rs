// SPDX-FileCopyrightText: Cadasto B.V.
// SPDX-License-Identifier: BUSL-1.1

//! The ITI-93 messages a change to persons sends, written to the outbox
//! inside the transaction that made the change, so a committed change is
//! never unannounced (PMIR 1.6.0 §2:3.93.4.1.1).
//!
//! Each subscription that is sent to, in `error` or not, and whose criteria match a
//! changed person gets one
//! message naming every change of the transaction it matches, in the
//! subscription's payload format (§2:3.94.4.1.2.1.1). A person is matched
//! as the PDQm Supplier serves it. The sender delivers each subscription's
//! messages in order. The same call writes the ITI-10 notifications of the
//! change. No specification governs the outbox: our own design.

use fhir_types::r4::patient::Patient;
use ihe_iti::pmir::server::notification::{self, Addressing, Notice};
use ihe_iti::pmir::server::subscription::Criteria;
use ihe_iti::server::format::Format;
use secrecy::SecretString;
use sqlx::PgConnection;
use url::Url;
use uuid::Uuid;

use crate::feed::FeedError;
use crate::pdqm::PdqError;
use crate::pdqm::patient;
use crate::store::outbox::{self, Channel, Message};
use crate::store::record::PersonId;
use crate::store::xref;
use crate::store::{Store, subscription};

/// One change a transaction made to a person, as the feed reports it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Change {
    /// The person was created, by its Source's id (an ITI-93 create).
    Created(PersonId),
    /// The person's records or demographics changed.
    Updated(PersonId),
    /// The person was merged into another (§2:3.93.4.1.2.4).
    Merged(PersonId),
    /// The person's master identity was deleted (an ITI-93 delete).
    Deleted(PersonId),
}

impl Change {
    /// The person the change concerns.
    const fn person(self) -> PersonId {
        match self {
            Self::Created(person)
            | Self::Updated(person)
            | Self::Merged(person)
            | Self::Deleted(person) => person,
        }
    }
}

/// Writes the ITI-93 message of `changes` for each subscription of `store` that
/// is sent to and matches them, through `connection`, and returns how many
/// messages it wrote; none while PMIR is off.
///
/// # Errors
/// Returns [`FeedError::Store`] when a statement fails or a message cannot
/// be sealed, [`FeedError::Demographics`] when a person's stored
/// demographics do not read, and [`FeedError::Notice`] when a message cannot
/// be encoded.
pub async fn announce(
    connection: &mut PgConnection,
    store: &Store,
    changes: &[Change],
) -> Result<usize, FeedError> {
    let notified = crate::feed::notify::notify(&mut *connection, store, changes).await?;
    let announced = feed(connection, store, changes).await?;
    Ok(announced.saturating_add(notified))
}

/// Writes the ITI-93 message of `changes` for each subscription of `store` that
/// is sent to and matches them, and returns how many it wrote.
#[expect(
    clippy::disallowed_methods,
    reason = "a message id and a history id are non-key randomness, random version 4 UUIDs"
)]
async fn feed(
    connection: &mut PgConnection,
    store: &Store,
    changes: &[Change],
) -> Result<usize, FeedError> {
    let Some(settings) = store.feed() else {
        return Ok(0);
    };
    if changes.is_empty() {
        return Ok(0);
    }
    let subscriptions = subscription::fed_in(&mut *connection).await?;
    if subscriptions.is_empty() {
        return Ok(0);
    }
    let mut ids: Vec<Uuid> = changes
        .iter()
        .map(|change| change.person().uuid())
        .collect();
    ids.sort_unstable();
    ids.dedup();
    let persons = patient::persons(&mut *connection, &ids)
        .await
        .map_err(feed_error)?;
    let persons: Vec<patient::Person> = persons.into_values().collect();
    let mut patients =
        patient::patients(&mut *connection, store.sealer(), &settings.master, &persons)
            .await
            .map_err(feed_error)?;
    for change in changes {
        if let Change::Merged(person) | Change::Deleted(person) = change
            && let Some(served) = patients.get_mut(&person.uuid())
        {
            let held =
                xref::closed_identifiers(&mut *connection, store.sealer(), person.uuid()).await?;
            add_held(served, &held);
        }
    }
    let mut written = 0;
    for active in &subscriptions {
        // NOTE: the criteria were read against PMIR 1.6.0 §2:3.94.4.1.2.1.1 when the subscription was stored, so one that no longer reads names no change.
        let Ok(criteria) = Criteria::parse(&active.criteria) else {
            continue;
        };
        let notices: Vec<Notice> = changes
            .iter()
            .filter_map(|change| {
                let served = patients.get(&change.person().uuid())?;
                criteria.matches(served).then(|| notice(*change, served))
            })
            .collect();
        if notices.is_empty() {
            continue;
        }
        let Ok(destination) = Url::parse(&active.endpoint) else {
            continue;
        };
        let format = Format::of_content_type(Some(&active.payload)).unwrap_or(Format::Json);
        let message_id = Uuid::new_v4().to_string();
        let history_id = Uuid::new_v4().to_string();
        let bundle = notification::message(
            &notices,
            &Addressing {
                message_id: &message_id,
                history_id: &history_id,
                registry: &settings.registry,
                destination: &destination,
            },
        );
        let bytes = crate::outcome::encoded(&bundle, format).ok_or(FeedError::Notice)?;
        let payload = String::from_utf8(bytes).map_err(|_not_utf8| FeedError::Notice)?;
        outbox::enqueue(
            &mut *connection,
            store.sealer(),
            &Message {
                channel: Channel::Pmir,
                destination: active.endpoint.clone(),
                media_type: format.media_type(),
                payload: SecretString::from(payload),
                max_attempts: settings.max_attempts,
                subscription: Some(active.id),
                consumer: None,
            },
        )
        .await?;
        written += 1;
    }
    if written > 0 {
        tracing::info!(messages = written, "ITI-93 messages are queued");
    }
    Ok(written)
}

/// The notice of `change` to the person served as `served`.
fn notice(change: Change, served: &Patient) -> Notice {
    let patient = Box::new(served.clone());
    match change {
        Change::Created(_) => Notice::Created(patient),
        Change::Updated(_) => Notice::Updated(patient),
        Change::Merged(_) => Notice::Merged(patient),
        Change::Deleted(_) => Notice::Deleted(patient),
    }
}

/// Adds to `served`, a merged or deleted person's Patient, each identifier
/// of `held` it does not carry yet: the identifiers its records held before
/// the merge or the removal. PMIR 1.6.0 §2:3.93.4.1.2.4 leaves the Merged
/// Patient Profile's `Patient.identifier` at 0..*, and the History Bundle
/// Profile's `PMIREntryDelete.resource` at 0..1, so a Consumer that keys its
/// state by source identifier learns which identifiers the change concerns.
fn add_held(served: &mut Patient, held: &[xref::Held]) {
    for one in held {
        let carried = served.identifier.iter().any(|identifier| {
            identifier
                .system
                .as_ref()
                .and_then(|system| system.value.as_deref())
                == Some(one.system.as_str())
                && identifier
                    .value
                    .as_ref()
                    .and_then(|value| value.value.as_deref())
                    == Some(one.value.expose())
        });
        if !carried {
            served.identifier.push(patient::identifier(
                &one.system,
                one.kind,
                one.value.expose(),
            ));
        }
    }
}

/// The feed's error for a read of the served persons.
fn feed_error(error: PdqError) -> FeedError {
    match error {
        PdqError::Store(error) => FeedError::Store(error),
        PdqError::Demographics(error) => FeedError::Demographics(error),
        _ => FeedError::Notice,
    }
}
