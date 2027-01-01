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
use crate::feed::attempt::Identity;
use crate::feed::unclear::{Holder, Unclear};
use crate::feed::write::Locked;
use crate::feed::{FeedError, link, store};
use crate::matching::conflict;
use crate::matching::features::{self, Another};
use crate::matching::subject::{IdentifierKey, Subject};
use crate::store::StoreError;
use crate::store::demographics;
use crate::store::record::{Domains, RecordId};
use crate::store::seal::{IdentifierValue, Sealer};
use crate::store::shared_number::Numbers;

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

/// Gives `patient` the given names and the day of birth that the messages `earlier` stated last,
/// when it states none of its own.
pub(super) fn complete(patient: &mut Patient, earlier: &[Waiting]) {
    let read = subject(patient);
    if firsts(&read).is_empty() {
        let mut stated = earlier.iter().rev().flat_map(|one| &one.patient.name);
        let full = stated.find(|name| !name.given.is_empty());
        match (patient.name.first_mut(), full) {
            (Some(name), Some(full)) => name.given.clone_from(&full.given),
            (None, Some(full)) => patient.name.push(full.clone()),
            (_, None) => {}
        }
    }
    let dated = |read: &Subject| read.birth.is_some_and(|birth| birth.day.is_some());
    if !dated(&read) {
        let mut earlier = earlier.iter().rev().map(|one| &one.patient);
        if let Some(born) = earlier.find(|one| dated(&subject(one))) {
            patient.birth_date.clone_from(&born.birth_date);
        }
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
    let shared = |a: &str| other.iter().any(|b| features::one_name(a, b));
    firsts(one).into_iter().any(shared)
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

/// Whether `message` leaves out a number of which a person has one that `person` states and the
/// patient `held` does not have: it does not say then which of the two it is about.
pub(super) fn leaves_out(
    (keys, domains): (&Sealer, &Domains),
    (person, held): (&Patient, &Patient),
    message: &Patient,
) -> bool {
    let stated = numbers(keys, domains, message);
    let left_out = |number: &IdentifierKey| {
        stated
            .iter()
            .all(|stated| stated.domain() != number.domain())
    };
    let theirs = &numbers(keys, domains, person) - &numbers(keys, domains, held);
    theirs.iter().any(left_out)
}

/// What tells the person of a message apart from the patient who has the number.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Told {
    /// The first given name, the birth date and the numbers a person has one of: a system gave
    /// the number itself.
    Apart,
    /// The family name, the first given name, the birth date and the sex, one of which is
    /// enough: the last day of the number was taken back, so it can have passed on (#1437).
    Lifted,
    /// Anything both state, for a question that asks whose the number is (#1515): each person who
    /// can have it is asked about.
    Past,
}

impl Told {
    /// Reads it of `record`.
    pub(super) async fn of(
        connection: &mut PgConnection,
        record: RecordId,
    ) -> Result<Self, StoreError> {
        let sql = "SELECT lifted FROM pix.source_record WHERE id = $1";
        let lifted: bool = sqlx::query_scalar(sql)
            .bind(record.uuid())
            .fetch_one(connection)
            .await?;
        Ok(if lifted { Self::Lifted } else { Self::Apart })
    }
}

/// Whether `message` can be about `person`, whom a question asks about.
///
/// Under a number whose last day was taken back one without a name can be about anybody.
pub(super) fn fits(
    (keys, domains, told): (&Sealer, &Domains, Told),
    (person, message): (&Patient, &Patient),
) -> Result<bool, StoreError> {
    let asked = subject(person);
    if told == Told::Past {
        return Ok(conflict::may_be_one(&asked, &subject(message)));
    }
    if told == Told::Lifted {
        let message = subject(message);
        let named = message.names.is_empty() || conflict::may_be_named(&asked, &message);
        return Ok(named && !features::born_apart(&asked, &message));
    }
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

/// The digests, keyed for `record`, of who `person` is under a number whose last day was taken
/// back ([`Told::Lifted`]): each family name and first given name, a birth date stated to the
/// day and the sex, without what the patient `held` has too.
pub(super) fn lifted(
    keys: &Sealer,
    record: RecordId,
    (person, held): (&Patient, &Patient),
) -> Vec<Vec<u8>> {
    let marks = |patient: &Patient| -> BTreeSet<String> {
        let subject = subject(patient);
        let born = subject.birth.and_then(|born| {
            let (month, day) = born.day?;
            Some(format!("born {:04}-{month:02}-{day:02}", born.year))
        });
        let families = subject.names.iter().filter_map(|name| name.family.as_ref());
        let families = families.map(|family| format!("family {family}"));
        let firsts = firsts(&subject).into_iter();
        let firsts = firsts.map(|first| format!("given {first}"));
        let sex = subject.gender.iter().map(|sex| format!("sex {sex}"));
        families.chain(firsts).chain(born).chain(sex).collect()
    };
    (&marks(person) - &marks(held))
        .into_iter()
        .filter_map(IdentifierValue::new)
        .map(|mark| keys.hmac(record.uuid(), &mark).to_vec())
        .collect()
}

/// The digests, keyed for `record`, of what `person` is told apart by, as `told` says, and the
/// patient `held` does not have. A first given name that can be the one held, as an initial of
/// it, is of both.
pub(super) fn digests(
    (keys, domains, told): (&Sealer, &Domains, Told),
    record: RecordId,
    (person, held): (&Patient, &Patient),
) -> Vec<Vec<u8>> {
    if told == Told::Lifted {
        return lifted(keys, record, (person, held));
    }
    let mut theirs = &marks(keys, domains, person) - &marks(keys, domains, held);
    let (person, held) = (subject(person), subject(held));
    for name in firsts(&person) {
        if firsts(&held)
            .iter()
            .any(|held| features::one_name(name, held))
        {
            theirs.remove(name);
        }
    }
    theirs
        .into_iter()
        .filter_map(IdentifierValue::new)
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
    if numbers_apart(&mine, &last_stated(connection, locked, me.numbers).await?) {
        return Err(FeedError::HolderUnclear(Unclear::Person));
    }
    Ok(())
}

/// Returns the numbers of which a person has one that the patient `locked` held before this
/// message was last stated with, of each domain those of the newest version that has any: a
/// message without the number takes it off the record, and says nothing of whose it is. What
/// was stated before a removal is of somebody else.
async fn last_stated(
    connection: &mut PgConnection,
    locked: &Locked,
    numbers: &Numbers,
) -> Result<BTreeSet<IdentifierKey>, FeedError> {
    let held: Vec<(Uuid, Vec<u8>)> = sqlx::query_as(
        "WITH stated AS (
             SELECT c.domain_id, c.identifier_hmac, c.version,
                    max(c.version) OVER (PARTITION BY c.domain_id) AS last
             FROM pix.carried_identifier c
             JOIN pix.source_record_version v
               ON v.record_id = c.record_id AND v.version = c.version
             WHERE c.record_id = $1 AND c.version <= $2
               AND v.received_at >= coalesce(
                   (SELECT max(a.at) FROM pix.link l
                    JOIN pix.steward_action a ON a.id = l.ended_by_action
                    WHERE l.record_id = $1 AND a.kind = 'remove'), '-infinity'))
         SELECT domain_id, identifier_hmac FROM stated WHERE version = last",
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
        if numbers.names_one(&key) {
            theirs.insert(key);
        }
    }
    Ok(theirs)
}

/// Returns the numbers of which a person has one that the message `patient` states itself, those
/// read with its `identity`, when it says that the patient died.
pub(in crate::feed) fn dying(
    patient: &Patient,
    identity: &Identity,
    domains: &Domains,
) -> Option<BTreeSet<IdentifierKey>> {
    reports::reported(patient)?;
    let keys = identity
        .carried
        .iter()
        .map(|one| IdentifierKey::new(one.domain.uuid(), one.hmac));
    Some(keys.filter(|key| domains.numbers.names_one(key)).collect())
}

/// Refuses a message that the patient `locked` held as living died when it states itself
/// another first given name or birth date than that patient has, as `differs` says, or another
/// number than theirs among `mine`: one difference is enough. A death written on somebody who
/// lives stops their care, and one that waits is an invitation too many.
///
/// # Errors
/// Returns [`FeedError::HolderUnclear`] for such a message, and [`FeedError::Store`] when a
/// statement fails.
pub(in crate::feed) async fn died(
    connection: &mut PgConnection,
    locked: &Locked,
    (mine, numbers): (&BTreeSet<IdentifierKey>, &Numbers),
    differs: bool,
) -> Result<(), FeedError> {
    let before: String = sqlx::query_scalar(
        "SELECT demographics::text FROM pix.source_record_version
         WHERE record_id = $1 AND version = $2",
    )
    .bind(locked.id.uuid())
    .bind(locked.head)
    .fetch_one(&mut *connection)
    .await
    .map_err(store)?;
    if reports::reported(&demographics::patient(&before)?).is_some() {
        return Ok(());
    }
    if differs || numbers_apart(mine, &last_stated(connection, locked, numbers).await?) {
        return Err(FeedError::HolderUnclear(match locked.holder {
            Holder::Local => Unclear::Death,
            _ => Unclear::DeathRefused,
        }));
    }
    Ok(())
}
