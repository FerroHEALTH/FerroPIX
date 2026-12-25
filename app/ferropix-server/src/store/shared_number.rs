// SPDX-FileCopyrightText: Cadasto B.V.
// SPDX-License-Identifier: BUSL-1.1

//! The numbers more persons hold than one number can belong to.
//!
//! A number typed for want of a patient's own ends up at many patients, and
//! nothing in the number says so: any value is accepted. So the store counts
//! who holds it. Once more than [`MOST_HOLDERS`] persons hold one number of an
//! `authoritative` domain, it says nothing about who a record is about: it
//! joins nobody, queues no pair and contradicts no other number, and a steward
//! sees it once, with its holders. An hourly pass takes it out again when its
//! Sources corrected it. No specification governs the rule: our own design
//! (`docs/architecture.md` §5.1).

use std::collections::BTreeSet;

use sqlx::PgConnection;
use uuid::Uuid;

use crate::matching::subject::IdentifierKey;
use crate::store::{Store, StoreError};

/// The most persons that may hold one number before it says nothing.
///
/// A number belongs to one person, whom several Sources may each state another
/// way, which makes a few persons of it until a steward links them. Above five,
/// that no longer explains it.
pub const MOST_HOLDERS: i64 = 5;

/// The current records `r`, with their block rows `b`, that carry the
/// identifier `c` and are in a person.
macro_rules! holders {
    () => {
        "pix.carried_identifier c
         JOIN pix.source_record r ON r.id = c.record_id AND r.head_version = c.version
         JOIN pix.record_block b
             ON b.record_id = r.id AND b.person_id IS NOT NULL AND b.active AND NOT b.removed"
    };
}

pub(crate) use holders;

/// Which numbers say who a record is about.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Numbers {
    /// The domains that give a person one number.
    single: BTreeSet<Uuid>,
    /// The numbers many persons hold.
    shared: BTreeSet<IdentifierKey>,
}

impl Numbers {
    /// Returns the numbers of a store whose domains `single` give a person one,
    /// and in which many persons hold each of `shared`.
    #[must_use]
    pub const fn new(single: BTreeSet<Uuid>, shared: BTreeSet<IdentifierKey>) -> Self {
        Self { single, shared }
    }

    /// Returns whether many persons hold `key`, so it says nothing.
    #[must_use]
    pub fn is_shared(&self, key: &IdentifierKey) -> bool {
        self.shared.contains(key)
    }

    /// Returns whether `key` is the one number its domain gives a person, so
    /// another value there is another person.
    #[must_use]
    pub fn names_one(&self, key: &IdentifierKey) -> bool {
        self.single.contains(&key.domain()) && !self.is_shared(key)
    }

    /// Returns these numbers with `noted` among those many persons hold.
    #[must_use]
    pub fn with(&self, noted: BTreeSet<IdentifierKey>) -> Self {
        let mut numbers = self.clone();
        numbers.shared.extend(noted);
        numbers
    }
}

/// Writes down each of `keys` that more than [`MOST_HOLDERS`] persons hold,
/// one more than the store's when `joining` a record in no person yet, and
/// returns them.
///
/// The caller holds the identity lock of every key, so two feeds count one
/// number after another.
///
/// # Errors
/// Returns [`StoreError`] when the statement fails or a stored key does not
/// read.
pub async fn note(
    connection: &mut PgConnection,
    keys: &[IdentifierKey],
    joining: bool,
) -> Result<BTreeSet<IdentifierKey>, StoreError> {
    let (domains, hmacs): (Vec<Uuid>, Vec<&[u8]>) = keys
        .iter()
        .map(|key| (key.domain(), key.hmac().as_slice()))
        .unzip();
    let noted: Vec<(Uuid, Vec<u8>)> = sqlx::query_as(concat!(
        "WITH held AS (
             SELECT (array_agg(c.id))[1] AS id
             FROM ",
        holders!(),
        "
             WHERE (c.domain_id, c.identifier_hmac)
                 IN (SELECT * FROM unnest($1::uuid[], $2::bytea[]))
             GROUP BY c.domain_id, c.identifier_hmac
             HAVING count(DISTINCT b.person_id) + CASE WHEN $3 THEN 1 ELSE 0 END > $4
         )
         INSERT INTO pix.shared_number
             (domain_id, identifier_hmac, identifier_sealed, identifier_value, key_id)
         SELECT c.domain_id, c.identifier_hmac, c.identifier_sealed, c.identifier_value, c.key_id
         FROM held JOIN pix.carried_identifier c ON c.id = held.id
         ON CONFLICT (domain_id, identifier_hmac) DO UPDATE SET key_id = excluded.key_id
         RETURNING domain_id, identifier_hmac",
    ))
    .bind(&domains)
    .bind(&hmacs)
    .bind(joining)
    .bind(MOST_HOLDERS)
    .fetch_all(&mut *connection)
    .await?;
    Ok(keys
        .iter()
        .filter(|key| {
            noted
                .iter()
                .any(|(domain, hmac)| *domain == key.domain() && hmac == key.hmac())
        })
        .copied()
        .collect())
}

/// Takes out each number that at most [`MOST_HOLDERS`] persons hold by now, and
/// returns how many it took out.
///
/// # Errors
/// Returns [`StoreError::Query`] when the statement fails.
pub async fn settle(store: &Store) -> Result<u64, StoreError> {
    let settled = sqlx::query(concat!(
        "DELETE FROM pix.shared_number s
         WHERE (SELECT count(DISTINCT b.person_id) FROM ",
        holders!(),
        "
                WHERE c.domain_id = s.domain_id AND c.identifier_hmac = s.identifier_hmac) <= $1",
    ))
    .bind(MOST_HOLDERS)
    .execute(store.pool())
    .await?;
    Ok(settled.rows_affected())
}
