// SPDX-FileCopyrightText: Cadasto B.V.
// SPDX-License-Identifier: BUSL-1.1

//! What one attempt of a feed reads before it writes: the record's current
//! state, the condition it is held to, the identity and local keys it
//! blocks on, and the person changes it announces. No specification governs
//! this split: our own design.

use crate::config::section::domain::DomainKind;
use crate::feed::change::Stated;
use crate::feed::gained::Survivor;
use crate::feed::link::{Current, Me};
use crate::feed::write::{self, Carried, Given, Valid};
use crate::feed::{FeedError, announce, master, store};
use crate::matching::blocking;
use crate::matching::subject::{IdentifierKey, Subject};
use crate::store::Store;
use crate::store::StoreError;
use crate::store::demographics;
use crate::store::identifier::{Rule, Validity};
use crate::store::record::{self, Domain, Domains, PersonId, RecordId};
use crate::store::seal::Sealer;
use crate::store::shared_number::Numbers;
use fhir_types::r4::patient::Patient;
use ihe_iti::pixm::server::feed::Revision;
use jiff::Timestamp;
use jiff::tz::Offset;
use secrecy::ExposeSecret as _;
use sqlx::PgConnection;
use std::collections::BTreeSet;
use std::sync::Arc;
use uuid::Uuid;

/// The changes a feed made to persons: each merged person, then the person
/// its record is in, created when `created` and updated otherwise.
pub(super) fn announced(
    person: Option<PersonId>,
    (merged, left): (&[PersonId], Option<PersonId>),
    created: bool,
) -> Vec<announce::Change> {
    let mut changes: Vec<announce::Change> = merged
        .iter()
        .copied()
        .map(announce::Change::Merged)
        .collect();
    changes.extend(person.map(|person| {
        if created {
            announce::Change::Created(person)
        } else {
            announce::Change::Updated(person)
        }
    }));
    let left = left.filter(|left| person != Some(*left));
    changes.extend(left.map(announce::Change::Updated));
    changes
}

/// Which record a revision writes.
#[derive(Debug, Clone, Copy)]
pub(super) struct Revising<'a> {
    /// The domain's system.
    pub(super) system: &'a str,
    /// The identifier's value, as sent.
    pub(super) value: &'a str,
    /// The master identity an ITI-93 change writes, `None` for a feed.
    pub(super) master: Option<master::Identity>,
    /// The parts of the record the message states, `None` when it states the
    /// whole record.
    pub(super) stated: Option<Stated>,
    /// Whose a steward or its Source said that it is.
    pub(super) said: Said,
}

/// Whose a message is by the word of a steward or its Source.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Said {
    /// Nobody said so.
    Nothing,
    /// The patient's who has this record, unless its number had another patient before.
    Of(RecordId),
    /// The patient's who has this record, whoever had its number before: the answer to whose the
    /// number is (#1515).
    Has(RecordId),
    /// The next patient's, to whom this record passes its number, which they had at the moment.
    After(RecordId, Timestamp),
}

impl Said {
    /// Whether it is said to be of the patient the record holds.
    pub(super) const fn held(self) -> bool {
        matches!(self, Self::Of(_) | Self::Has(_))
    }
}

impl<'a> Revising<'a> {
    /// Returns the record `revision` writes, stating the parts `stated` of it or
    /// the whole.
    pub(super) fn of(revision: &'a Revision, stated: Option<Stated>) -> Self {
        Self {
            system: revision.identifier().system(),
            value: revision.identifier().value().expose_secret(),
            master: None,
            stated,
            said: Said::Nothing,
        }
    }
}

/// Which record a resolved duplicate subsumes, and into which.
#[derive(Debug, Clone, Copy)]
pub(super) struct Resolving<'a> {
    /// The domain of both records.
    pub(super) system: &'a str,
    /// The subsumed identifier's value.
    pub(super) subsumed: &'a str,
    /// The surviving identifier's value.
    pub(super) survivor: &'a str,
    /// What the message states of the patient who survives, `None` when it
    /// states the subsumed one alone.
    pub(super) states: Option<&'a Survivor>,
}

/// Returns the domain `system` names and the normalised `value`.
pub(super) fn condition<'d>(
    domains: &'d [Domain],
    system: &str,
    value: &str,
) -> Result<(&'d Domain, crate::store::seal::IdentifierValue), FeedError> {
    let domain = record::in_use(domains, system).ok_or(FeedError::UnknownDomain)?;
    let value = Rule::of(system)
        .normalise(value)
        .map_err(|source| FeedError::Identifier {
            system: system.to_owned(),
            source,
        })?;
    Ok((domain, value))
}

/// What a revision's identifier and the identifiers it carries are under
/// the store's domains.
#[derive(Debug)]
pub(super) struct Identity {
    /// The domain of the record's own identifier.
    pub(super) domain: Domain,
    /// Its value, as the domain's rule normalised it.
    pub(super) value: crate::store::seal::IdentifierValue,
    /// The identifiers the revision carries.
    pub(super) carried: Vec<Carried>,
    /// The HMAC of the record's own identifier.
    pub(super) own: [u8; 32],
}

/// Returns the identity of the revision of `value` in `system` carrying
/// `patient`'s identifiers, under `domains`.
fn identify(
    domains: &[Domain],
    (system, value): (&str, &str),
    (patient, zone): (&Patient, Option<Offset>),
    keys: &Sealer,
) -> Result<Identity, FeedError> {
    let (domain, value) = condition(domains, system, value)?;
    let carried = write::carried(patient, domains, keys, (Valid::Now, zone))?;
    let own = keys.hmac(domain.id.uuid(), &value);
    Ok(Identity {
        domain: domain.clone(),
        value,
        carried,
        own,
    })
}

/// Returns the revision's identity under the domains `store` keeps, before
/// its transaction opens, or `None` when none are kept or they refuse it.
///
/// The transaction then opens with the identity's locks
/// ([`crate::feed::write::begin_holding`]), and the statement that locks the
/// record tells whether the domains still stand. A refusal is not trusted
/// here: [`identified`] answers it once it has read the store's domains.
pub(super) fn foreseen(
    store: &Store,
    revised: (&str, &str),
    patient: (&Patient, Option<Offset>),
) -> Option<(Arc<Domains>, Identity)> {
    let cached = store.domains().cached()?;
    let found = identify(&cached.list, revised, patient, store.sealer()).ok()?;
    Some((cached, found))
}

/// Takes the identity locks of the revision of `value` in `system` carrying
/// `patient`'s identifiers, and returns the store's domains with the
/// revision's identity under them.
///
/// The domains `store` keeps are checked in the statement that takes the
/// locks (#1078); when the store's moved, or none are kept yet, they are read
/// again and the locks taken under them. A lock taken under the domains read
/// before may then be out of key order, which the database answers as a
/// deadlock that the feed's next attempt retries.
pub(super) async fn identified(
    connection: &mut PgConnection,
    store: &Store,
    revised: (&str, &str),
    patient: (&Patient, Option<Offset>),
) -> Result<(Arc<Domains>, Identity), FeedError> {
    let keys = store.sealer();
    let cache = store.domains();
    if let Some(cached) = cache.cached() {
        let attempt = identify(&cached.list, revised, patient, keys);
        // NOTE: no specification governs this: our own design; a revision these domains
        // refuse takes no lock, and is refused once the domains are known to be current.
        let locks = attempt.as_ref().map_or_else(
            |_refused| Vec::new(),
            |found| identity_keys(&found.own, &found.carried),
        );
        let seen = write::advisory_seeing_domains(&mut *connection, locks).await?;
        if seen == cached.fingerprint {
            return attempt.map(|found| (cached, found));
        }
    }
    let fresh = cache.read(&mut *connection).await?;
    let found = identify(&fresh.list, revised, patient, keys)?;
    write::advisory(&mut *connection, identity_keys(&found.own, &found.carried)).await?;
    Ok((fresh, found))
}

/// Returns the advisory keys of the record's own identifier and of every
/// authoritative identifier it carries.
pub(super) fn identity_keys(own: &[u8; 32], carried: &[Carried]) -> Vec<i64> {
    let mut keys = authoritative_keys(carried);
    keys.push(record::identity_key(own));
    keys
}

/// Returns the advisory key of every authoritative identifier `carried` holds.
pub(super) fn authoritative_keys(carried: &[Carried]) -> Vec<i64> {
    carried
        .iter()
        .filter(|c| c.kind == DomainKind::Authoritative)
        .map(|c| record::identity_key(&c.hmac))
        .collect()
}

/// Returns the keys of the identifiers `carried` holds in `local` domains.
pub(super) fn local_keys(carried: &[Carried]) -> BTreeSet<IdentifierKey> {
    carried
        .iter()
        .filter(|c| c.kind == DomainKind::Local)
        .map(|c| IdentifierKey::new(c.domain.uuid(), c.hmac))
        .collect()
}

/// Returns the version the cross-referencing runs over, of a record in the
/// master domain when `master`, compared in the `local` domains
/// `local_domains` and, over persons, by `numbers`, of which one many persons
/// hold is left out.
pub(super) fn me<'s>(
    record: RecordId,
    version: i32,
    subject: &'s Subject,
    carried: &[Carried],
    (local_domains, numbers): (&'s BTreeSet<Uuid>, &'s Numbers),
    master: bool,
) -> Me<'s> {
    Me {
        record,
        version,
        master,
        identity: None,
        subject,
        authoritative: carried
            .iter()
            .filter(|c| c.kind == DomainKind::Authoritative)
            .map(|c| IdentifierKey::new(c.domain.uuid(), c.hmac))
            .filter(|key| !numbers.is_shared(key))
            .collect(),
        own: None,
        numbers,
        local_domains,
        phonetic: blocking::phonetic_key(subject),
        postal: blocking::postal_key(subject),
        unchanged: false,
        renumbered: false,
        current: Current::Unread,
        holders: Vec::new(),
    }
}

/// A carried identifier as stored: domain, HMAC, sealed value, plain value, the
/// merges that gave it, and when, the period it is valid for, and
/// when that begins, may be over and is over.
type CarriedRow = (
    Uuid,
    Vec<u8>,
    Option<Vec<u8>>,
    Option<String>,
    Option<Vec<Uuid>>,
    Option<i64>,
    Option<String>,
    Option<i64>,
    Option<i64>,
    Option<i64>,
);

/// Reads the current version of `record`: its subject, the identifiers it
/// carries, opened, and its number.
pub(super) async fn current(
    connection: &mut PgConnection,
    keys: &Sealer,
    record: RecordId,
    domains: &[Domain],
) -> Result<(Subject, Vec<Carried>, i32), FeedError> {
    let (version, text, began): (i32, String, i64) = sqlx::query_as(
        "SELECT v.version, v.demographics::text, extract(epoch FROM r.created_at)::bigint
         FROM pix.source_record r
         JOIN pix.source_record_version v ON v.record_id = r.id AND v.version = r.head_version
         WHERE r.id = $1",
    )
    .bind(record.uuid())
    .fetch_one(&mut *connection)
    .await
    .map_err(store)?;
    let rows: Vec<CarriedRow> = sqlx::query_as(
        "SELECT c.domain_id, c.identifier_hmac, c.identifier_sealed, c.identifier_value,
                g.given_by, g.given_at, p.period,
                (extract(epoch FROM p.from_at) * 1000000)::bigint,
                (extract(epoch FROM p.doubt_at) * 1000000)::bigint,
                (extract(epoch FROM p.over_at) * 1000000)::bigint
         FROM pix.carried_identifier c
         LEFT JOIN pix.identifier_given g ON g.carried_id = c.id
         LEFT JOIN pix.identifier_period p ON p.carried_id = c.id
         WHERE c.record_id = $1 AND c.version = $2
         ORDER BY c.domain_id, c.identifier_hmac",
    )
    .bind(record.uuid())
    .bind(version)
    .fetch_all(&mut *connection)
    .await
    .map_err(store)?;
    let malformed = || FeedError::Store(StoreError::Seal(crate::store::seal::SealError::Malformed));
    let mut carried = Vec::with_capacity(rows.len());
    for (domain_id, hmac, sealed, plain, given_by, given_at, period, from_at, doubt_at, over_at) in
        rows
    {
        let Some(domain) = domains.iter().find(|d| d.id.uuid() == domain_id) else {
            return Err(malformed());
        };
        let value = match (sealed, plain) {
            (Some(sealed), _) => keys.open(domain_id, &sealed).map_err(StoreError::Seal)?,
            (None, Some(plain)) => {
                crate::store::seal::IdentifierValue::new(plain).ok_or_else(malformed)?
            }
            (None, None) => return Err(malformed()),
        };
        let moment = |at: Option<i64>| {
            at.map(Timestamp::from_microsecond)
                .transpose()
                .map_err(|_range| malformed())
        };
        let at = moment(given_at)?;
        let begins_from = moment(from_at)?;
        let (doubt_from, over_from) = (moment(doubt_at)?, moment(over_at)?);
        carried.push(Carried {
            domain: domain.id,
            kind: domain.kind,
            sensitive: domain.sensitive,
            value,
            hmac: hmac.try_into().map_err(|_short| malformed())?,
            given: given_by.map(|merges| Given { merges, at }),
            validity: period.map(|period| {
                Box::new(Validity {
                    period,
                    begins_from,
                    doubt_from,
                    over_from,
                })
            }),
        });
    }
    let patient = demographics::patient(&text)?;
    Ok((
        Subject::from_patient(&patient, local_keys(&carried)).begun(record::began(began)?),
        carried,
        version,
    ))
}
