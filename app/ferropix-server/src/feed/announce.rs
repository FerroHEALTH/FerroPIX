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
//! messages in order. A subscription that carries the pseudonyms of a domain
//! gets them among the identifiers, with what is said of one in question
//! ([`IN_QUESTION`]), and no other learns that there are any. The
//! same call writes the ITI-10 notifications of the
//! change. No specification governs the outbox: our own design.

use std::collections::BTreeMap;

use fhir_types::r4::extension::{Extension, ExtensionValue};
use fhir_types::r4::identifier::Identifier;
use fhir_types::r4::patient::Patient;
use ihe_iti::pmir::server::notification::{self, Addressing, Notice};
use ihe_iti::pmir::server::subscription::Criteria;
use ihe_iti::server::format::Format;
use secrecy::SecretString;
use sqlx::PgConnection;
use url::Url;
use uuid::Uuid;

use crate::feed::{FeedError, merging};
use crate::pdqm::PdqError;
use crate::pdqm::patient;
use crate::store::outbox::{self, Carrying, Channel, Message};
use crate::store::pseudonym::{self, Questions};
use crate::store::record::PersonId;
use crate::store::subscription::{self, Audience, Carries, Fed, FeedSettings};
use crate::store::{Store, xref};

/// The extension of a `Patient` that says whose a pseudonym is that can be, or could have been,
/// of one of two patients, one for each pseudonym (#1470).
///
/// No specification governs it: our own design, published where its URL says.
pub const IN_QUESTION: &str = "https://ferropix.eu/fhir/StructureDefinition/pseudonym-in-question";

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
    let announced = feed(connection, store, changes, Audience::Sent).await?;
    Ok(announced.saturating_add(notified))
}

/// Writes the ITI-93 message of `changes` for each subscription of `store` that is of
/// `audience` and matches them, and returns how many it wrote.
pub(super) async fn feed(
    connection: &mut PgConnection,
    store: &Store,
    changes: &[Change],
    audience: Audience,
) -> Result<usize, FeedError> {
    let Some(settings) = store.feed() else {
        return Ok(0);
    };
    if changes.is_empty() {
        return Ok(0);
    }
    let subscriptions = subscription::fed_in(&mut *connection, audience).await?;
    if subscriptions.is_empty() {
        return Ok(0);
    }
    tell(connection, store, settings, (changes, &subscriptions)).await
}

/// Writes the ITI-93 message of `changes` for each of `subscriptions` that they match, and
/// returns how many it wrote.
pub(super) async fn tell(
    connection: &mut PgConnection,
    store: &Store,
    settings: &FeedSettings,
    (changes, subscriptions): (&[Change], &[Fed]),
) -> Result<usize, FeedError> {
    let mut patients = served(connection, store, settings, changes).await?;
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
    for fed in subscriptions {
        let plain = notices(fed, changes, &patients);
        if plain.is_empty() {
            continue;
        }
        let mut message = Written {
            notices: plain,
            carrying: None,
        };
        if let Some(carries) = &fed.carries {
            let (holding, decides) =
                with_pseudonyms(connection, &patients, carries, Questions::Now).await?;
            if !holding.is_empty() {
                let mut all = patients.clone();
                all.extend(holding);
                let without = std::mem::replace(&mut message.notices, notices(fed, changes, &all));
                message.carrying = Some(Pseudonyms {
                    domain: carries.domain,
                    without: Some(without),
                    decides,
                });
            }
        }
        written += usize::from(write(connection, store, settings, fed, &message).await?);
    }
    if written > 0 {
        tracing::info!(messages = written, "ITI-93 messages are queued");
    }
    Ok(written)
}

/// Writes for each subscription of `store` that carries the pseudonyms of
/// `domain` which ones each of `persons` has now, and returns how many
/// messages it wrote; no other subscription hears of it.
///
/// A pseudonym is a business identifier of the patient, so a new one and one that is
/// another patient's are changes to announce (PMIR 1.6.0 §2:3.93.4.1.1). The caller's
/// transaction made the change.
///
/// # Errors
/// As [`announce`].
pub async fn pseudonyms(
    connection: &mut PgConnection,
    store: &Store,
    persons: &[PersonId],
    domain: Uuid,
) -> Result<usize, FeedError> {
    if store.feed().is_none() {
        return Ok(0);
    }
    let mut subscriptions = subscription::fed_in(&mut *connection, Audience::Sent).await?;
    subscriptions.retain(|fed| {
        fed.carries
            .as_ref()
            .is_some_and(|carries| carries.domain == domain)
    });
    if subscriptions.is_empty() {
        return Ok(0);
    }
    // A change of a person written meanwhile would otherwise be overtaken.
    merging::hold(connection, persons, Vec::new()).await?;
    let told = (persons, domain, Questions::Now);
    tell_pseudonyms(connection, store, told, &subscriptions).await
}

/// Writes for each of `subscriptions` that carries the pseudonyms of `domain`
/// the message that states those of `persons` in it with the `questions` about them, each
/// person with one of either as an update, and returns how many it wrote.
///
/// The caller holds the persons. The message has no form without pseudonyms:
/// it says nothing else.
///
/// # Errors
/// As [`announce`].
pub(super) async fn tell_pseudonyms(
    connection: &mut PgConnection,
    store: &Store,
    (persons, domain, questions): (&[PersonId], Uuid, Questions),
    subscriptions: &[Fed],
) -> Result<usize, FeedError> {
    let Some(settings) = store.feed() else {
        return Ok(0);
    };
    let changes: Vec<Change> = persons.iter().copied().map(Change::Updated).collect();
    let patients = served(connection, store, settings, &changes).await?;
    let mut written = 0;
    for fed in subscriptions {
        let Some(carries) = fed.carries.as_ref().filter(|has| has.domain == domain) else {
            continue;
        };
        let (holding, decides) = with_pseudonyms(connection, &patients, carries, questions).await?;
        let message = Written {
            notices: notices(fed, &changes, &holding),
            carrying: Some(Pseudonyms {
                domain,
                without: None,
                decides,
            }),
        };
        if !message.notices.is_empty() {
            written += usize::from(write(connection, store, settings, fed, &message).await?);
        }
    }
    Ok(written)
}

/// One message to write for a subscription.
struct Written {
    /// What it tells.
    notices: Vec<Notice>,
    /// The pseudonyms in it, if any.
    carrying: Option<Pseudonyms>,
}

/// What a message with pseudonyms in it says of them.
struct Pseudonyms {
    /// Their domain.
    domain: Uuid,
    /// What the same message tells without them, if anything.
    without: Option<Vec<Notice>>,
    /// Whether it says whose one that was in question is.
    decides: bool,
}

/// Returns the `Patient` of each person `changes` concern, by id, as the PDQm
/// Supplier serves it.
async fn served(
    connection: &mut PgConnection,
    store: &Store,
    settings: &FeedSettings,
    changes: &[Change],
) -> Result<BTreeMap<Uuid, Patient>, FeedError> {
    let mut ids: Vec<Uuid> = changes
        .iter()
        .map(|change| change.person().uuid())
        .collect();
    ids.sort_unstable();
    ids.dedup();
    let persons: Vec<patient::Person> = patient::persons(&mut *connection, &ids)
        .await
        .map_err(feed_error)?
        .into_values()
        .collect();
    patient::patients(&mut *connection, store.sealer(), &settings.master, &persons)
        .await
        .map_err(feed_error)
}

/// Returns the notice of each of `changes` to one of `patients` that the
/// criteria of `fed` match.
fn notices(fed: &Fed, changes: &[Change], patients: &BTreeMap<Uuid, Patient>) -> Vec<Notice> {
    // NOTE: the criteria were read against PMIR 1.6.0 §2:3.94.4.1.2.1.1 when the subscription was stored, so one that no longer reads names no change.
    let Ok(criteria) = Criteria::parse(&fed.criteria) else {
        return Vec::new();
    };
    changes
        .iter()
        .filter_map(|change| {
            let served = patients.get(&change.person().uuid())?;
            criteria.matches(served).then(|| notice(*change, served))
        })
        .collect()
}

/// Returns each of `patients` that has a pseudonym in the domain `carries`
/// names, or whose merged persons have one, with those pseudonyms among its
/// identifiers and what is said of each in question beside them, and whether one of these is
/// decided.
///
/// The one of a merged person has `use` `old` (FHIR R4 `Identifier.use`). PMIR
/// says nothing of a pseudonym: our own design.
async fn with_pseudonyms(
    connection: &mut PgConnection,
    patients: &BTreeMap<Uuid, Patient>,
    carries: &Carries,
    questions: Questions,
) -> Result<(BTreeMap<Uuid, Patient>, bool), FeedError> {
    let ids: Vec<Uuid> = patients.keys().copied().collect();
    let mut holding: BTreeMap<Uuid, Patient> = BTreeMap::new();
    let mut decides = false;
    for stated in pseudonym::stated(connection, &ids, carries.domain, questions).await? {
        let Some(served) = patients.get(&stated.person) else {
            continue;
        };
        let holder = holding
            .entry(stated.person)
            .or_insert_with(|| served.clone());
        let identifier = Identifier {
            system: Some(carries.namespace.as_str().into()),
            value: Some(stated.value.to_string().as_str().into()),
            ..Identifier::default()
        };
        if let Some(question) = &stated.question {
            decides |= question.is_decided();
            holder
                .extension
                .push(in_question(identifier.clone(), question));
        }
        if let Some(current) = stated.current {
            holder.identifier.push(Identifier {
                r#use: (!current).then(|| "old".into()),
                ..identifier
            });
        }
    }
    Ok((holding, decides))
}

/// The extension that says whose the pseudonym `identifier` is ([`IN_QUESTION`]).
///
/// Of the other patient it says nothing: this one can be told of the one pseudonym alone
/// (GDPR Art. 5(1)(c)).
fn in_question(identifier: Identifier, question: &pseudonym::Question) -> Extension {
    let part = |url: &str, value: ExtensionValue| Extension {
        url: url.to_owned(),
        value: Some(value),
        ..Extension::default()
    };
    Extension {
        url: IN_QUESTION.to_owned(),
        extension: vec![
            part(
                "identifier",
                ExtensionValue::Identifier(Box::new(identifier)),
            ),
            part(
                "state",
                ExtensionValue::Code(question.state.as_str().into()),
            ),
            part(
                "since",
                ExtensionValue::DateTime(question.since.as_str().into()),
            ),
        ],
        ..Extension::default()
    }
}

/// Writes `message` to the outbox for `fed`, and returns whether it could be
/// addressed.
async fn write(
    connection: &mut PgConnection,
    store: &Store,
    settings: &FeedSettings,
    fed: &Fed,
    message: &Written,
) -> Result<bool, FeedError> {
    let Ok(destination) = Url::parse(&fed.endpoint) else {
        return Ok(false);
    };
    let format = Format::of_content_type(Some(&fed.payload)).unwrap_or(Format::Json);
    let compose = |notices: &[Notice]| payload(notices, settings, &destination, format);
    let carrying = match &message.carrying {
        Some(pseudonyms) => Some(Carrying {
            domain: pseudonyms.domain,
            without: pseudonyms.without.as_deref().map(compose).transpose()?,
            decides: pseudonyms.decides,
        }),
        None => None,
    };
    let written = outbox::enqueue(
        &mut *connection,
        store.sealer(),
        &Message {
            channel: Channel::Pmir,
            destination: fed.endpoint.clone(),
            media_type: format.media_type(),
            payload: compose(&message.notices)?,
            max_attempts: settings.max_attempts,
            subscription: Some(fed.id),
            consumer: None,
            carrying,
        },
    )
    .await?;
    Ok(written.is_some())
}

/// The ITI-93 message of `notices` to `destination`, encoded in `format`.
#[expect(
    clippy::disallowed_methods,
    reason = "a message id and a history id are non-key randomness, random version 4 UUIDs"
)]
fn payload(
    notices: &[Notice],
    settings: &FeedSettings,
    destination: &Url,
    format: Format,
) -> Result<SecretString, FeedError> {
    let message_id = Uuid::new_v4().to_string();
    let history_id = Uuid::new_v4().to_string();
    let bundle = notification::message(
        notices,
        &Addressing {
            message_id: &message_id,
            history_id: &history_id,
            registry: &settings.registry,
            destination,
        },
    );
    let bytes = crate::outcome::encoded(&bundle, format).ok_or(FeedError::Notice)?;
    String::from_utf8(bytes)
        .map(SecretString::from)
        .map_err(|_not_utf8| FeedError::Notice)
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
            served.identifier.push(patient::held_identifier(one));
        }
    }
}

/// The feed's error for a read of the served persons.
pub(super) fn feed_error(error: PdqError) -> FeedError {
    match error {
        PdqError::Store(error) => FeedError::Store(error),
        PdqError::Demographics(error) => FeedError::Demographics(error),
        _ => FeedError::Notice,
    }
}
