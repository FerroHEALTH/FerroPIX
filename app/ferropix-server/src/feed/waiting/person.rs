// SPDX-FileCopyrightText: Cadasto B.V.
// SPDX-License-Identifier: BUSL-1.1

//! What the person of a message is told apart from the patient held by: the first given name,
//! the birth date and the numbers a person has one of (#1447, #1448). No specification governs
//! this: our own design.

use std::collections::BTreeSet;

use fhir_types::r4::patient::Patient;
use sqlx::PgConnection;
use uuid::Uuid;

use super::{Waiting, malformed, reports, said};
use crate::feed::unclear::Unclear;
use crate::feed::write::Locked;
use crate::feed::{FeedError, link, store};
use crate::matching::features::{self, Another};
use crate::matching::subject::{IdentifierKey, Subject};
use crate::store::StoreError;

use crate::store::record::{Domains, RecordId};
use crate::store::seal::{IdentifierValue, Sealer};

/// Returns `patient` as the matching reads it, without an identifier.
pub(super) fn subject(patient: &Patient) -> Subject {
    Subject::from_patient(patient, BTreeSet::new())
}

/// Returns the person of the messages `waiting`, with each number they state.
pub(super) fn of(waiting: &[Waiting]) -> Patient {
    let numbers = waiting.iter().flat_map(|one| &one.patient.identifier);
    Patient {
        identifier: numbers.cloned().collect(),
        ..said(waiting)
    }
}

/// The first given name of each name of `subject`: a second name or an initial behind it can
/// be of anybody.
pub(super) fn firsts(subject: &Subject) -> BTreeSet<&str> {
    let first = subject.names.iter().filter_map(|name| name.given.first());
    first.map(String::as_str).collect()
}

/// Whether a first given name of `one` is one of `other` or its beginning, as an initial is.
pub(super) fn share_a_name(one: &Subject, other: &Subject) -> bool {
    let other = firsts(other);
    let begins = |a: &str| other.iter().any(|b| a.starts_with(b) || b.starts_with(a));
    firsts(one).into_iter().any(begins)
}

/// The numbers `patient` states of which a person has one, those many persons hold aside.
fn numbers(keys: &Sealer, domains: &Domains, patient: &Patient) -> BTreeSet<IdentifierKey> {
    reports::stated(keys, &domains.list, [patient])
        .iter()
        .flat_map(|(domain, held)| held.keys().map(|hmac| IdentifierKey::new(*domain, *hmac)))
        .filter(|key| domains.numbers.names_one(key))
        .collect()
}

/// Whether a domain that gives a person one number gave `one` and `other` each their own.
fn numbers_apart(one: &BTreeSet<IdentifierKey>, other: &BTreeSet<IdentifierKey>) -> bool {
    one.iter()
        .any(|a| !other.contains(a) && other.iter().any(|b| a.contradicts(b)))
}

/// Whether `message` can be about `person`, whom a question asks about.
pub(super) fn fits(
    keys: &Sealer,
    domains: &Domains,
    (person, message): (&Patient, &Patient),
) -> Result<bool, StoreError> {
    let asked = subject(person);
    let features = features::encode(&asked)?;
    let changed = features::changed(&features, &subject(message), asked.birth_month)?;
    let number = |patient| numbers(keys, domains, patient);
    let apart = changed.differs && numbers_apart(&number(person), &number(message));
    Ok(changed.another == Another::No && !apart)
}

/// What `patient` is told apart by: each first given name, a birth date stated to the day and
/// each number a person has one of.
fn marks(keys: &Sealer, domains: &Domains, patient: &Patient) -> BTreeSet<String> {
    let subject = subject(patient);
    let born = subject.birth.and_then(|born| {
        let (month, day) = born.day?;
        Some(format!("{:04}-{month:02}-{day:02}", born.year))
    });
    let numbers = numbers(keys, domains, patient);
    let numbers = numbers.iter().map(|key| format!("{:?}", key.hmac()));
    let names = firsts(&subject).into_iter().map(str::to_owned);
    names.chain(born).chain(numbers).collect()
}

/// The digests, keyed for `record`, of what `person` is told apart by and the patient `held`
/// does not have.
pub(super) fn digests(
    (keys, domains): (&Sealer, &Domains),
    record: RecordId,
    (person, held): (&Patient, &Patient),
) -> Vec<Vec<u8>> {
    let theirs = &marks(keys, domains, person) - &marks(keys, domains, held);
    theirs
        .iter()
        .filter_map(|mark| IdentifierValue::new(mark))
        .map(|mark| keys.hmac(record.uuid(), &mark).to_vec())
        .collect()
}

/// Refuses a message that gives the patient `locked` holds another first given name or birth
/// date when `me`, the record it makes, has another number than that patient in a domain that
/// gives a person one: twins, or a father and son with one name.
///
/// # Errors
/// Returns [`FeedError::HolderUnclear`] for such a message, and [`FeedError::Store`] when the
/// statement fails.
pub(in crate::feed) async fn numbered(
    connection: &mut PgConnection,
    locked: &Locked,
    me: &link::Me<'_>,
) -> Result<(), FeedError> {
    let mine: BTreeSet<IdentifierKey> = me.single().copied().collect();
    let held: Vec<(Uuid, Vec<u8>)> = sqlx::query_as(
        "SELECT domain_id, identifier_hmac FROM pix.carried_identifier
         WHERE record_id = $1 AND version = $2",
    )
    .bind(locked.id.uuid())
    .bind(locked.head)
    .fetch_all(connection)
    .await
    .map_err(store)?;
    let mut theirs = BTreeSet::new();
    for (domain, hmac) in held {
        let hmac = hmac.try_into().map_err(|_length| malformed())?;
        let key = IdentifierKey::new(domain, hmac);
        if me.numbers.names_one(&key) {
            theirs.insert(key);
        }
    }
    if numbers_apart(&mine, &theirs) {
        return Err(FeedError::HolderUnclear(Unclear::Person));
    }
    Ok(())
}
