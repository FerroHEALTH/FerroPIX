// SPDX-FileCopyrightText: Cadasto B.V.
// SPDX-License-Identifier: BUSL-1.1

//! The identifiers a person holds in the domains that give a person one.
//!
//! A person holds every identifier the current versions of its records
//! carry, and each record's own: those of now, so one whose period is over counts no more
//! and one that has begun counts before the pass of [`crate::feed::ended`] has written it
//! (`carried_now!`). Two persons that hold different values in
//! one of those domains contradict each other, which no match, link or merge
//! a steward makes outweighs (`docs/architecture.md` §5.1). The values are
//! compared by their HMAC, never by a masked text. No specification governs
//! the comparison: our own design.

use std::collections::{BTreeMap, BTreeSet};

use sqlx::{PgConnection, Postgres, QueryBuilder};
use uuid::Uuid;

use crate::matching::subject::IdentifierKey;
use crate::store::StoreError;
use crate::store::blocking::unpacked_keys;
use crate::store::record::{self, PersonId};
use crate::store::shared_number::Numbers;

/// The packed keys of the identifiers the head of the record `r` carries now, over its
/// block row `b`: that row's own, and for a record with a period those that are not over and
/// those that have begun (`begun!`).
macro_rules! carried_now {
    () => {
        concat!(
            "CASE WHEN r.dated THEN (
                 SELECT string_agg(uuid_send(n.domain_id) || n.identifier_hmac, ''::bytea)
                 FROM (SELECT c.domain_id, c.identifier_hmac
                       FROM pix.carried_identifier c
                       LEFT JOIN pix.identifier_period i ON i.carried_id = c.id
                       WHERE c.record_id = r.id AND c.version = r.head_version
                         AND (i.over_at IS NULL OR i.over_at > now())
                       UNION ALL
                       SELECT a.domain_id, a.identifier_hmac
                       FROM pix.identifier_ahead a
                       WHERE ",
            $crate::store::xref::begun!("r.id", "r.head_version"),
            ") n
             ) ELSE b.carried END"
        )
    };
}

/// The packed identifier keys the open links of the person `p` hold: each
/// record's own identifier until it is over and those its head carries now.
macro_rules! held_keys {
    () => {
        concat!(
            "(SELECT string_agg(CASE WHEN r.own_over_at <= now() THEN ''::bytea
                                     ELSE uuid_send(r.domain_id) || r.identifier_hmac END
                                || coalesce(",
            $crate::store::held::carried_now!(),
            ", ''::bytea), ''::bytea)
              FROM pix.link l
              JOIN pix.source_record r ON r.id = l.record_id
              LEFT JOIN pix.record_block b ON b.record_id = r.id
              WHERE l.person_id = p.id AND upper_inf(l.valid))"
        )
    };
}

/// The identifiers `i` the head of the record `r` states now, its own and those it
/// carries, each with its domain `d`, over the links `l`.
macro_rules! held_identifiers {
    () => {
        concat!(
            "pix.link l
             JOIN pix.source_record r ON r.id = l.record_id
             CROSS JOIN LATERAL (
                 SELECT r.domain_id, r.identifier_hmac AS hmac, r.identifier_sealed AS sealed,
                        r.identifier_value AS plain
                 WHERE r.own_over_at IS NULL OR r.own_over_at > now()
                 UNION ALL
                 SELECT c.domain_id, c.identifier_hmac, c.identifier_sealed, c.identifier_value
                 FROM pix.carried_identifier c
                 LEFT JOIN pix.identifier_period p ON p.carried_id = c.id
                 WHERE c.record_id = r.id AND c.version = r.head_version
                   AND (p.over_at IS NULL OR p.over_at > now())
                 UNION ALL
                 SELECT a.domain_id, a.identifier_hmac, a.identifier_sealed, a.identifier_value
                 FROM pix.identifier_ahead a
                 WHERE ",
            $crate::store::xref::begun!("r.id", "r.head_version"),
            "
             ) i
             JOIN pix.identifier_domain d ON d.id = i.domain_id"
        )
    };
}

pub(crate) use {carried_now, held_identifiers, held_keys};

/// The identifiers a person holds in the domains that give a person one.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Held(BTreeSet<IdentifierKey>);

impl Held {
    /// Reads the packed keys `packed`, keeping those that name one person by
    /// `numbers`.
    ///
    /// # Errors
    /// Returns [`StoreError::Seal`] when the bytes are not whole keys.
    pub fn read(packed: Option<&[u8]>, numbers: &Numbers) -> Result<Self, StoreError> {
        let mut keys = BTreeSet::new();
        for key in unpacked_keys(packed) {
            let key = key.map_err(StoreError::Seal)?;
            if numbers.names_one(&key) {
                keys.insert(key);
            }
        }
        Ok(Self(keys))
    }

    /// Whether it holds no identifier.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    /// Takes the identifiers of `other` too.
    pub fn absorb(&mut self, other: Self) {
        self.0.extend(other.0);
    }

    /// Returns whether `other` holds a different value in a domain both
    /// hold one in.
    #[must_use]
    pub fn contradicts(&self, other: &Self) -> bool {
        self.0
            .iter()
            .any(|mine| other.0.iter().any(|theirs| mine.contradicts(theirs)))
    }

    /// Returns whether it holds another value than `key` in the domain of `key`,
    /// and not `key` itself.
    #[must_use]
    pub fn differs(&self, key: &IdentifierKey) -> bool {
        !self.0.contains(key) && self.0.iter().any(|mine| mine.contradicts(key))
    }

    /// Returns the domains in which `other` holds a different value.
    #[must_use]
    pub fn contradicted(&self, other: &Self) -> BTreeSet<Uuid> {
        self.0
            .iter()
            .filter(|mine| other.0.iter().any(|theirs| mine.contradicts(theirs)))
            .map(IdentifierKey::domain)
            .collect()
    }
}

impl<'k> FromIterator<&'k IdentifierKey> for Held {
    fn from_iter<I: IntoIterator<Item = &'k IdentifierKey>>(keys: I) -> Self {
        Self(keys.into_iter().copied().collect())
    }
}

/// Pushes the subquery of the persons that hold two different numbers in one of
/// the domains `single`, a person once for each such domain. A number many
/// persons hold is nobody's, so it counts for none.
///
/// A person holds the identifiers of the records whose
/// open link names it, and those the records' heads carry now.
pub fn push_holding_two(query: &mut QueryBuilder<Postgres>, single: &[Uuid]) {
    query.push(
        "SELECT h.person_id
         FROM (SELECT b.person_id, b.domain_id, r.identifier_hmac
               FROM pix.record_block b
               JOIN pix.source_record r ON r.id = b.record_id
               WHERE b.person_id IS NOT NULL
                 AND (r.own_over_at IS NULL OR r.own_over_at > now()) AND NOT EXISTS (
                   SELECT 1 FROM pix.shared_number s
                   WHERE s.domain_id = b.domain_id AND s.identifier_hmac = r.identifier_hmac)
                 AND b.domain_id = ANY(",
    );
    query.push_bind(single.to_vec());
    query.push(
        ")
               UNION ALL
               SELECT b.person_id, c.domain_id, c.identifier_hmac
               FROM pix.record_block b
               JOIN pix.source_record r ON r.id = b.record_id
               JOIN pix.carried_identifier c
                   ON c.record_id = r.id AND c.version = r.head_version
               WHERE b.person_id IS NOT NULL AND b.carried IS NOT NULL AND NOT EXISTS (
                   SELECT 1 FROM pix.shared_number s
                   WHERE s.domain_id = c.domain_id AND s.identifier_hmac = c.identifier_hmac)
                 AND NOT coalesce(CASE WHEN r.dated THEN (
                     SELECT i.over_at <= now() FROM pix.identifier_period i WHERE i.carried_id = c.id
                 ) END, false)
                 AND c.domain_id = ANY(",
    );
    query.push_bind(single.to_vec());
    query.push(concat!(
        ")
               UNION ALL
               SELECT b.person_id, a.domain_id, a.identifier_hmac
               FROM pix.identifier_ahead a
               JOIN pix.source_record r ON ",
        crate::store::xref::begun!("r.id", "r.head_version"),
        "
               JOIN pix.record_block b ON b.record_id = r.id
               WHERE b.person_id IS NOT NULL AND NOT EXISTS (
                   SELECT 1 FROM pix.shared_number s
                   WHERE s.domain_id = a.domain_id AND s.identifier_hmac = a.identifier_hmac)
                 AND a.domain_id = ANY(",
    ));
    query.push_bind(single.to_vec());
    query.push(
        ")) h
         GROUP BY h.person_id, h.domain_id
         HAVING min(h.identifier_hmac) <> max(h.identifier_hmac)",
    );
}

/// Reads what each of `persons` holds that names one person by `numbers`.
///
/// # Errors
/// Returns [`StoreError`] when the statement fails or stored keys do not read.
pub async fn of_persons(
    connection: &mut PgConnection,
    persons: &[Uuid],
    numbers: &Numbers,
) -> Result<BTreeMap<Uuid, Held>, StoreError> {
    let rows: Vec<(Uuid, Option<Vec<u8>>)> = sqlx::query_as(concat!(
        "SELECT p.id, ",
        held_keys!(),
        " FROM pix.person p WHERE p.id = ANY($1)"
    ))
    .bind(persons)
    .fetch_all(&mut *connection)
    .await?;
    rows.into_iter()
        .map(|(person, keys)| Ok((person, Held::read(keys.as_deref(), numbers)?)))
        .collect()
}

/// Reads the packed keys of the identifiers the heads of `records` carry now.
///
/// # Errors
/// Returns [`StoreError::Query`] when the statement fails.
pub async fn carried_by(
    connection: &mut PgConnection,
    records: &[Uuid],
) -> Result<BTreeMap<Uuid, Option<Vec<u8>>>, StoreError> {
    let rows: Vec<(Uuid, Option<Vec<u8>>)> = sqlx::query_as(concat!(
        "SELECT r.id, ",
        carried_now!(),
        " FROM pix.source_record r LEFT JOIN pix.record_block b ON b.record_id = r.id
         WHERE r.id = ANY($1)"
    ))
    .bind(records)
    .fetch_all(&mut *connection)
    .await?;
    Ok(rows.into_iter().collect())
}

/// Reads the domains in which the persons `first` and `second` hold
/// different identifiers, of those that give a person one and a number many
/// persons hold aside.
///
/// # Errors
/// Returns [`StoreError`] when a statement fails or stored keys do not read.
pub async fn contradictions(
    connection: &mut PgConnection,
    first: PersonId,
    second: PersonId,
) -> Result<BTreeSet<Uuid>, StoreError> {
    let numbers = record::domains_seen(&mut *connection).await?.numbers;
    let mut held = of_persons(connection, &[first.uuid(), second.uuid()], &numbers).await?;
    let first = held.remove(&first.uuid()).unwrap_or_default();
    let second = held.remove(&second.uuid()).unwrap_or_default();
    Ok(first.contradicted(&second))
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;

    use uuid::Uuid;

    use super::Held;
    use crate::matching::subject::IdentifierKey;
    use crate::store::blocking::packed_keys;
    use crate::store::shared_number::Numbers;

    const NATIONAL: Uuid = Uuid::from_u128(1);
    const OTHER: Uuid = Uuid::from_u128(2);

    fn held(keys: &[(Uuid, u8)]) -> Held {
        let hmacs: Vec<(Uuid, [u8; 32])> = keys.iter().map(|(d, h)| (*d, [*h; 32])).collect();
        let packed = packed_keys(hmacs.iter().map(|(domain, hmac)| (*domain, hmac)));
        Held::read(packed.as_deref(), &numbers(&[])).expect("whole keys")
    }

    /// The numbers of a store in which many persons hold the national numbers
    /// `shared`.
    fn numbers(shared: &[u8]) -> Numbers {
        let shared = shared
            .iter()
            .map(|h| IdentifierKey::new(NATIONAL, [*h; 32]))
            .collect();
        Numbers::new(BTreeSet::from([NATIONAL]), shared)
    }

    #[test]
    fn a_number_many_persons_hold_is_nobody_s() {
        let packed = packed_keys([(NATIONAL, &[1; 32]), (NATIONAL, &[2; 32])]);
        let kept = Held::read(packed.as_deref(), &numbers(&[1])).expect("whole keys");
        assert_eq!(held(&[(NATIONAL, 2)]), kept, "the other number stays");
        assert!(!kept.contradicts(&held(&[(NATIONAL, 2)])));
        let more = numbers(&[]).with(BTreeSet::from([IdentifierKey::new(NATIONAL, [1; 32])]));
        assert_eq!(numbers(&[1]), more);
    }

    #[test]
    fn two_values_in_one_domain_that_gives_a_person_one_contradict() {
        let mine = held(&[(NATIONAL, 1)]);
        assert!(mine.contradicts(&held(&[(NATIONAL, 2)])));
        assert_eq!(
            BTreeSet::from([NATIONAL]),
            mine.contradicted(&held(&[(NATIONAL, 2)]))
        );
        assert!(
            mine.contradicts(&held(&[(NATIONAL, 1), (NATIONAL, 2)])),
            "a person that holds both values already is no clean match for either"
        );
    }

    #[test]
    fn an_equal_or_an_absent_value_and_another_domain_do_not_contradict() {
        let mine = held(&[(NATIONAL, 1), (OTHER, 1)]);
        assert!(!mine.contradicts(&held(&[(NATIONAL, 1)])));
        assert!(!mine.contradicts(&held(&[])));
        assert!(
            !mine.contradicts(&held(&[(OTHER, 2)])),
            "a domain that may give a person several holds no contradiction"
        );
    }

    #[test]
    fn what_a_person_absorbs_counts_as_its_own() {
        let mut mine = held(&[]);
        mine.absorb([IdentifierKey::new(NATIONAL, [1; 32])].iter().collect());
        assert!(mine.contradicts(&held(&[(NATIONAL, 2)])));
    }
}
