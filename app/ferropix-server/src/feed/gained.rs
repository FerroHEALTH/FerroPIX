// SPDX-FileCopyrightText: Cadasto B.V.
// SPDX-License-Identifier: BUSL-1.1

//! The identifiers a merge gives the record that survives it, and how an undo
//! takes them back (`docs/architecture.md` §4.3).
//!
//! The Manager replaces its references to the subsumed identifier by the
//! surviving one (ITI TF-2 §3.8.4.2.3, PIXm 3.1.0 §2:3.104.4.2.3), so what the
//! subsumed record was found by finds the survivor. An ADT^A40 states the
//! survivor's identifiers itself, in PID-3 (ITI TF-2 §3.8.4.2.2.4).
//!
//! Such an identifier names the merges that gave it (`Given`), and the
//! survivor's demographics stay as they are, so its version states no part of
//! the record. A list its Source states later replaces what merges gave. An
//! undo takes its merge off, and an identifier no merge is left for goes. How
//! the identifiers are given and taken back is our own design.

use fhir_types::r4::patient::Patient;
use sqlx::PgConnection;
use uuid::Uuid;

use crate::feed::ahead;
use crate::feed::attempt::{current, local_keys};
use crate::feed::change::{Part, Parts, Stated, complete};
use crate::feed::unclear::{Holder, Question};
use crate::feed::version::{self, Version};
use crate::feed::write::{self, Carried, Given, Locked};
use crate::feed::{Context, FeedError};
use crate::matching::subject::{IdentifierKey, Subject};
use crate::store::held::Held;
use crate::store::record::{self, Blocks, Domain, DomainId, RecordId};
use crate::store::seal::{SealError, Sealer};
use crate::store::{Store, StoreError, demographics};

/// What the message of a merge states of the patient who survives.
#[derive(Debug, Clone)]
pub struct Survivor {
    /// The identifiers beside the one of the merge, on a `Patient` that holds
    /// nothing else.
    pub identifiers: Patient,
    /// When the event was.
    pub at: Option<jiff::Timestamp>,
}

/// An identifier a merge named and the record did not take or keep: its domain,
/// and the HMAC of the domain and the value.
pub type Declined = (DomainId, [u8; 32]);

/// What a merge gives the record that survives it.
#[derive(Debug, Clone, Copy)]
pub(super) struct Gift<'a> {
    /// The merge, `None` when the store kept none, so none can be undone.
    pub merge: Option<Uuid>,
    /// When the event was, as the message says.
    pub at: Option<jiff::Timestamp>,
    /// The identifiers the message states of the survivor.
    pub stated: &'a [Carried],
    /// Those of the subsumed record, the ones the message names first.
    pub subsumed: [&'a [Carried]; 2],
    /// What the survivor's person held before the merge.
    pub person: &'a Held,
}

/// What becomes of each identifier a merge offers a record.
#[derive(Debug, Default)]
struct Chosen {
    /// Those the record takes.
    taken: Vec<Carried>,
    /// Those other merges gave it already.
    held: Vec<Declined>,
    /// Those it does not take.
    declined: Vec<Declined>,
}

/// Returns what becomes of each identifier of `gift` at a record that holds
/// `held`.
///
/// In a domain that gives a person one identifier the record takes the one the
/// first list with any names, when it holds none and the list names no two:
/// nothing tells which of two is the patient's. One of the subsumed record is not
/// taken either when another record of the survivor's person holds a different
/// one, where the Source's word on the survivor stands as it does in a feed.
fn choose(held: &[Carried], gift: &Gift<'_>, domains: &[Domain]) -> Chosen {
    let [named, before] = gift.subsumed;
    let lists = [gift.stated, named, before];
    let mut chosen = Chosen::default();
    let mut seen: Vec<Declined> = Vec::new();
    for number in lists.iter().copied().flatten() {
        let key = (number.domain, number.hmac);
        if seen.contains(&key) {
            continue;
        }
        seen.push(key);
        if let Some(has) = held.iter().find(|has| has.is(number)) {
            if has.given.is_some() {
                chosen.held.push(key);
            }
            continue;
        }
        let beside = |other: &&Carried| other.domain == number.domain;
        let states = |list: &[Carried]| list.iter().any(|other| other.is(number));
        let elsewhere = !states(gift.stated)
            && gift
                .person
                .differs(&IdentifierKey::new(number.domain.uuid(), number.hmac));
        let one = !single(domains, number.domain)
            || (!elsewhere
                && !held.iter().any(|other| beside(&other))
                && lists
                    .iter()
                    .find(|list| list.iter().any(|other| beside(&other)))
                    .is_some_and(|list| list.iter().filter(beside).all(|other| other.is(number))));
        if one {
            chosen.taken.push(number.clone());
        } else {
            chosen.declined.push(key);
        }
    }
    chosen
}

/// Whether `domain` gives a person one identifier.
fn single(domains: &[Domain], domain: DomainId) -> bool {
    domains.iter().any(|d| d.id == domain && d.single)
}

/// Gives the locked record `kept`, which holds `numbers`, those of `gift` it
/// does not hold, and returns whether that made a version of it, and the ones it
/// declines: all of them when a newer message stated its list.
pub(super) async fn give(
    connection: &mut PgConnection,
    keys: &Sealer,
    (kept, mut numbers): (&Locked, Vec<Carried>),
    gift: Gift<'_>,
    domains: &[Domain],
    context: &Context,
) -> Result<(bool, Vec<Declined>), FeedError> {
    let mut chosen = choose(&numbers, &gift, domains);
    if chosen.taken.is_empty() && chosen.held.is_empty() {
        return Ok((false, chosen.declined));
    }
    let head = write::head(&mut *connection, kept)
        .await?
        .ok_or(FeedError::Contention)?;
    let claim = Stated {
        parts: [Part::Identifiers].into_iter().collect(),
        at: gift.at,
        late: false,
        names: None,
        home_numbers: None,
        dead: false,
        multiple: false,
    };
    let applied = match &head.stated {
        Some(before) if claim.needs_history(before) => {
            write::history(&mut *connection, kept.id).await?
        }
        before => before.iter().copied().collect(),
    };
    let claim = claim.take(&applied);
    if !claim.parts.has(Part::Identifiers) {
        let late = chosen.taken.iter().map(|n| (n.domain, n.hmac));
        chosen.declined.extend(late);
        return Ok((false, chosen.declined));
    }
    if let Some(merge) = gift.merge {
        let again = numbers
            .iter_mut()
            .filter(|number| chosen.held.contains(&(number.domain, number.hmac)))
            .filter_map(|number| number.given.as_mut());
        for given in again {
            if !given.merges.contains(&merge) {
                given.merges.push(merge);
            }
            given.at = given.at.max(claim.at);
        }
    }
    if chosen.taken.is_empty() {
        version::mark(connection, kept.id, kept.head, &numbers).await?;
        return Ok((false, chosen.declined));
    }
    numbers.extend(chosen.taken.into_iter().map(|number| Carried {
        given: gift.merge.map(|merge| Given {
            merges: vec![merge],
            at: claim.at,
        }),
        ..number
    }));
    let patient = demographics::patient(&head.demographics)?;
    let nothing = Stated {
        parts: Parts::default(),
        ..claim
    };
    let next = complete(patient, head.stated.as_ref(), &Patient::default(), nothing);
    let version = (next.patient.as_ref(), Some(next.stated));
    relist(connection, keys, kept, version, numbers, context).await?;
    Ok((true, chosen.declined))
}

/// Adds to `carried`, the list an older message states of a record that holds
/// `held`, the identifiers merges newer than `at` gave the record, and returns
/// the given ones the record does not keep.
pub(super) fn keep(
    carried: &mut Vec<Carried>,
    held: Vec<Carried>,
    at: Option<jiff::Timestamp>,
    domains: &[Domain],
) -> Vec<Declined> {
    let mut lost = Vec::new();
    for number in held {
        let Some(given) = &number.given else {
            continue;
        };
        if carried.iter().any(|listed| listed.is(&number)) {
            continue;
        }
        let newer = at.zip(given.at).is_some_and(|(at, given)| at < given);
        let second = single(domains, number.domain)
            && carried.iter().any(|listed| listed.domain == number.domain);
        if newer && !second {
            carried.push(number);
        } else {
            lost.push((number.domain, number.hmac));
        }
    }
    carried.sort_by_key(|number| (number.domain, number.hmac));
    lost
}

/// Returns the identifiers merges gave the version `record` had when it was
/// locked and that `carried`, the list its Source states since, leaves out.
pub(super) async fn dropped(
    connection: &mut PgConnection,
    record: &Locked,
    carried: &[Carried],
    domains: &[Domain],
) -> Result<Vec<Declined>, FeedError> {
    let given: Vec<(Uuid, Vec<u8>)> = sqlx::query_as(
        "SELECT c.domain_id, c.identifier_hmac
         FROM pix.carried_identifier c
         JOIN pix.identifier_given g ON g.carried_id = c.id
         WHERE c.record_id = $1 AND c.version = $2
         ORDER BY c.domain_id, c.identifier_hmac",
    )
    .bind(record.id.uuid())
    .bind(record.head)
    .fetch_all(&mut *connection)
    .await
    .map_err(StoreError::from)?;
    let mut dropped = Vec::new();
    for (domain, hmac) in given {
        let domain = domains.iter().find(|known| known.id.uuid() == domain);
        let (Some(domain), Ok(hmac)) = (domain, <[u8; 32]>::try_from(hmac)) else {
            return Err(StoreError::Seal(SealError::Malformed).into());
        };
        let key = (domain.id, hmac);
        if !carried
            .iter()
            .any(|number| (number.domain, number.hmac) == key)
        {
            dropped.push(key);
        }
    }
    Ok(dropped)
}

/// Writes the next version of `kept` with the demographics it has, `patient`,
/// and the identifiers `numbers`.
async fn relist(
    connection: &mut PgConnection,
    keys: &Sealer,
    kept: &Locked,
    (patient, stated): (&Patient, Option<Stated>),
    mut numbers: Vec<Carried>,
    context: &Context,
) -> Result<(), FeedError> {
    numbers.sort_by_key(|number| (number.domain, number.hmac));
    let subject = Subject::from_patient(patient, local_keys(&numbers)).begun(kept.began);
    let version = Version {
        record: kept,
        demographics: &demographics::stored(patient, None)?,
        blocks: &Blocks::of(&subject)?,
        carried: &numbers,
        action: None,
        stated,
        unchanged: Some(true),
        holder: None,
        message: None,
    };
    version::add_version(connection, keys, version, context, None).await?;
    Ok(())
}

/// Returns the records whose current version holds an identifier `merge` gave,
/// with the number of that version and when the record began, in id order. A removed record is left as it
/// is.
pub(super) async fn holders(
    connection: &mut PgConnection,
    merge: Uuid,
) -> Result<Vec<(Uuid, i32, i64)>, sqlx::Error> {
    sqlx::query_as(
        "SELECT DISTINCT r.id, r.head_version, extract(epoch FROM r.created_at)::bigint
         FROM pix.identifier_given g
         JOIN pix.source_record r ON r.id = g.record_id AND r.head_version = g.version
         WHERE g.given_by @> ARRAY[$1::uuid] AND r.removed_at IS NULL
         ORDER BY r.id",
    )
    .bind(merge)
    .fetch_all(&mut *connection)
    .await
}

/// Takes `merge` off the identifiers it gave, and an identifier no other merge
/// gave off its record.
///
/// The caller holds the records of [`holders`].
pub(super) async fn take_back(
    connection: &mut PgConnection,
    store: &Store,
    merge: Uuid,
    context: &Context,
) -> Result<(), FeedError> {
    let holders = holders(&mut *connection, merge)
        .await
        .map_err(StoreError::from)?;
    if holders.is_empty() {
        return Ok(());
    }
    let keys = store.sealer();
    let domains = record::domains(&mut *connection).await?;
    for (record, head, began) in holders {
        let kept = Locked {
            id: RecordId::from_uuid(record),
            created: false,
            head,
            active: true,
            removed: false,
            person: None,
            ending: None,
            began: record::began(began)?,
            question: Question::default(),
            holder: Holder::Settled,
        };
        let (_, mut numbers, _) = current(&mut *connection, keys, kept.id, &domains).await?;
        numbers.retain_mut(|number| {
            number.given.as_mut().is_none_or(|given| {
                given.merges.retain(|other| *other != merge);
                !given.merges.is_empty()
            })
        });
        let latest = write::head(&mut *connection, &kept)
            .await?
            .ok_or(FeedError::Contention)?;
        let patient = demographics::patient(&latest.demographics)?;
        let stated = latest.stated.map(|stated| Stated {
            parts: Parts::default(),
            ..stated
        });
        let version = (&patient, stated);
        relist(&mut *connection, keys, &kept, version, numbers, context).await?;
        ahead::follow(&mut *connection, kept.id, kept.head).await?;
    }
    Ok(())
}
