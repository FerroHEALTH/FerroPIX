// SPDX-FileCopyrightText: Cadasto B.V.
// SPDX-License-Identifier: BUSL-1.1

//! What an erasure reaches: the records and the persons that go, the persons who stay,
//! and the locks that keep every feed of any of them out until it is committed.
//!
//! No specification governs either: our own design (`docs/architecture.md` §4.2, §4.3).

use std::collections::{BTreeMap, BTreeSet};

use sqlx::PgConnection;
use uuid::Uuid;

use crate::feed::erase::{self, EraseError};
use crate::feed::write;
use crate::store::Store;
use crate::store::identifier::Rule;
use crate::store::record::{self, PersonId, RecordId};
use crate::store::seal::SealError;

/// What goes with a record that is erased, which its administrator reads before they ask.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Goes {
    /// The record and those it replaced, each with its version.
    pub records: BTreeMap<RecordId, i32>,
    /// The persons no other record is left to, those merged into them included.
    pub persons: BTreeSet<PersonId>,
}

/// A record that was ever in a person the erasure touches.
#[derive(Debug, PartialEq, Eq)]
struct Beside {
    /// The record.
    record: Uuid,
    /// Its domain.
    domain: Uuid,
    /// The HMAC of its own identifier.
    hmac: [u8; 32],
}

/// The whole reach of one erasure.
#[derive(Debug, PartialEq, Eq)]
pub(super) struct Reach {
    /// The domain of the Source.
    pub domain: Uuid,
    /// What goes.
    pub goes: Goes,
    /// The persons who go and are merged into nobody.
    pub ended: Vec<PersonId>,
    /// The persons another record is left to.
    pub stay: BTreeSet<PersonId>,
    /// Every record of all those persons, in id order.
    beside: Vec<Beside>,
}

/// Returns what goes with `record` of the domain `system`.
///
/// # Errors
/// Returns [`EraseError::NotFound`] when the domain holds no such record and
/// [`EraseError::Replaced`] when its Source replaced it.
pub async fn goes(store: &Store, system: &str, record: RecordId) -> Result<Goes, EraseError> {
    let mut connection = store.pool().acquire().await?;
    Ok(read(&mut connection, system, record).await?.goes)
}

/// Returns what goes with `record`, and the domains in which a person who goes has a
/// pseudonym, each namespace with its name.
///
/// The record has the number `number` in the domain `system`, for whose records `body`
/// has to answer.
///
/// # Errors
/// Returns [`EraseError::NotAnswered`] when it does not, and the errors of [`goes`].
pub async fn asked(
    store: &Store,
    (body, system, number): (&str, &str, &str),
    record: RecordId,
) -> Result<(Goes, BTreeMap<String, String>), EraseError> {
    let mut connection = store.pool().acquire().await?;
    erase::answers(&mut connection, system, body).await?;
    numbered(&mut connection, store, (system, number), record).await?;
    let goes = read(&mut connection, system, record).await?.goes;
    let pseudonyms = erase::pseudonyms(&mut connection, &goes.persons).await?;
    let domains = pseudonyms.into_iter().map(|one| (one.namespace, one.name));
    Ok((goes, domains.collect()))
}

/// Holds that `record` has the number `number` in the domain `system` now: an id says
/// nothing to who reads it, so a wrong one would erase another patient.
///
/// The number is read as a feed of the domain reads it. A record that gets another one gets
/// a version too, which the erasure compares under its locks.
///
/// # Errors
/// Returns [`EraseError::NotFound`] when it has another one, as when there is no record.
pub(super) async fn numbered(
    connection: &mut PgConnection,
    store: &Store,
    (system, number): (&str, &str),
    record: RecordId,
) -> Result<(), EraseError> {
    let number = Rule::of(system)
        .normalise(number)
        .map_err(|_no_number| EraseError::NotFound)?;
    let found: Option<(Uuid, Vec<u8>)> = sqlx::query_as(
        "SELECT r.domain_id, r.identifier_hmac
         FROM pix.source_record r JOIN pix.identifier_domain d ON d.id = r.domain_id
         WHERE r.id = $1 AND d.system = $2",
    )
    .bind(record.uuid())
    .bind(system)
    .fetch_optional(connection)
    .await?;
    match found {
        Some((domain, hmac)) if store.sealer().hmac(domain, &number).as_slice() == hmac => Ok(()),
        _ => Err(EraseError::NotFound),
    }
}

/// Reads what the erasure of `record` of the domain `system` reaches, without a lock.
pub(super) async fn read(
    connection: &mut PgConnection,
    system: &str,
    record: RecordId,
) -> Result<Reach, EraseError> {
    let found: Option<(Uuid, Option<Uuid>)> = sqlx::query_as(
        "SELECT r.domain_id, r.replaced_by
         FROM pix.source_record r JOIN pix.identifier_domain d ON d.id = r.domain_id
         WHERE r.id = $1 AND d.system = $2",
    )
    .bind(record.uuid())
    .bind(system)
    .fetch_optional(&mut *connection)
    .await?;
    let (domain, replaced) = found.ok_or(EraseError::NotFound)?;
    if let Some(by) = replaced {
        return Err(EraseError::Replaced(RecordId::from_uuid(by)));
    }
    let records: Vec<(Uuid, i32)> = sqlx::query_as(
        "WITH RECURSIVE below (id) AS (
             SELECT $1::uuid
             UNION
             SELECT r.id FROM pix.source_record r JOIN below b ON r.replaced_by = b.id
             WHERE r.domain_id = $2
         )
         SELECT r.id, r.head_version FROM pix.source_record r
         WHERE r.id IN (SELECT id FROM below)",
    )
    .bind(record.uuid())
    .bind(domain)
    .fetch_all(&mut *connection)
    .await?;
    let ids: Vec<Uuid> = records.iter().map(|(id, _)| *id).collect();
    let persons = persons(&mut *connection, &ids).await?;
    let touched: Vec<Uuid> = persons.iter().map(|(id, _, _)| *id).collect();
    let mut reach = Reach {
        domain,
        goes: Goes {
            records: records
                .into_iter()
                .map(|(id, version)| (RecordId::from_uuid(id), version))
                .collect(),
            persons: BTreeSet::new(),
        },
        ended: Vec::new(),
        stay: BTreeSet::new(),
        beside: beside(&mut *connection, &ids, &touched).await?,
    };
    for (person, head, stays) in persons {
        let person = PersonId::from_uuid(person);
        if stays {
            reach.stay.insert(person);
            continue;
        }
        reach.goes.persons.insert(person);
        if head {
            reach.ended.push(person);
        }
    }
    Ok(reach)
}

/// Locks all that the erasure of `record` of the domain `system` reaches and returns it,
/// or [`EraseError::Stale`] when it changed before the locks were held.
pub(super) async fn locked(
    connection: &mut PgConnection,
    system: &str,
    record: RecordId,
) -> Result<Reach, EraseError> {
    let seen = read(&mut *connection, system, record).await?;
    seen.hold(&mut *connection).await?;
    let reach = read(connection, system, record).await?;
    if reach == seen {
        Ok(reach)
    } else {
        Err(EraseError::Stale)
    }
}

/// Returns the persons `records` were ever in, with the survivor each was merged into
/// and all that were merged into that one: whether each is merged into nobody, and
/// whether it stays.
///
/// A person stays while another record had its last link to them or to one of those
/// merged into them. A link another record had before that is history, which goes with
/// a person who goes.
async fn persons(
    connection: &mut PgConnection,
    records: &[Uuid],
) -> Result<Vec<(Uuid, bool, bool)>, EraseError> {
    Ok(sqlx::query_as(
        "WITH RECURSIVE up (id, merged_into) AS (
             SELECT p.id, p.merged_into FROM pix.person p
             WHERE p.id IN (SELECT l.person_id FROM pix.link l WHERE l.record_id = ANY($1))
             UNION
             SELECT p.id, p.merged_into FROM up u JOIN pix.person p ON p.id = u.merged_into
         ), within (head, id) AS (
             SELECT u.id, u.id FROM up u WHERE u.merged_into IS NULL
             UNION
             SELECT w.head, m.id FROM within w JOIN pix.person m ON m.merged_into = w.id
         ), left_to (head) AS (
             SELECT DISTINCT w.head FROM within w JOIN pix.link l ON l.person_id = w.id
             WHERE l.record_id <> ALL($1)
               AND NOT EXISTS (SELECT 1 FROM pix.link n WHERE n.record_id = l.record_id
                                 AND lower(n.valid) > lower(l.valid))
         )
         SELECT w.id, w.id = w.head, w.head IN (SELECT head FROM left_to)
         FROM within w ORDER BY w.id",
    )
    .bind(records)
    .fetch_all(&mut *connection)
    .await?)
}

/// Returns `records` and every other record that ever had a link to one of `persons`.
async fn beside(
    connection: &mut PgConnection,
    records: &[Uuid],
    persons: &[Uuid],
) -> Result<Vec<Beside>, EraseError> {
    let rows: Vec<(Uuid, Uuid, Vec<u8>)> = sqlx::query_as(
        "SELECT r.id, r.domain_id, r.identifier_hmac FROM pix.source_record r
         WHERE r.id = ANY($1)
            OR r.id IN (SELECT l.record_id FROM pix.link l WHERE l.person_id = ANY($2))
         ORDER BY r.id",
    )
    .bind(records)
    .bind(persons)
    .fetch_all(&mut *connection)
    .await?;
    rows.into_iter()
        .map(|(record, domain, hmac)| {
            let hmac = hmac.try_into().map_err(|_other| SealError::Malformed)?;
            Ok(Beside {
                record,
                domain,
                hmac,
            })
        })
        .collect()
}

impl Reach {
    /// Every person it touches, in id order.
    pub(super) fn touched(&self) -> Vec<Uuid> {
        let touched: BTreeSet<Uuid> = self
            .stay
            .iter()
            .chain(&self.goes.persons)
            .map(|person| person.uuid())
            .collect();
        touched.into_iter().collect()
    }

    /// Locks all of it for the transaction, in the order every other transaction locks:
    /// the identifiers, the records, the persons (`docs/architecture.md` §4.3).
    ///
    /// A feed that revises a record serves its person before it takes the person's lock,
    /// so the records of the Sources that stay are locked too. Otherwise such a feed
    /// would wait on the served row and then write what it had read of the erased one.
    /// The caller reads the reach again: what came to be before the locks is in it.
    async fn hold(&self, connection: &mut PgConnection) -> Result<(), EraseError> {
        // A load holds its row while it waits for the persons it tells of.
        sqlx::query("SELECT 1 FROM pix.pseudonym_load ORDER BY subscription_id FOR UPDATE")
            .execute(&mut *connection)
            .await?;
        // A change of a domain serves the persons of its records and locks none of them.
        let domains: BTreeSet<Uuid> = self.beside.iter().map(|one| one.domain).collect();
        let domains: Vec<Uuid> = domains.into_iter().collect();
        sqlx::query("SELECT 1 FROM pix.identifier_domain WHERE id = ANY($1) ORDER BY id FOR SHARE")
            .bind(&domains)
            .execute(&mut *connection)
            .await?;
        let numbers = self
            .beside
            .iter()
            .map(|one| record::identity_key(&one.hmac));
        write::advisory(connection, numbers.collect()).await?;
        let records: Vec<Uuid> = self.beside.iter().map(|one| one.record).collect();
        write::hold_records(connection, &records).await?;
        let touched = self.touched();
        let keys = touched
            .iter()
            .map(|person| write::person_key(PersonId::from_uuid(*person)));
        write::advisory(connection, keys.collect()).await?;
        // NOTE: PostgreSQL explicit-locking §13.3.2: FOR UPDATE conflicts with the KEY SHARE of a
        // foreign key, so no link, pair, pseudonym or view is made of what goes from here on.
        let going: Vec<Uuid> = self.goes.records.keys().map(|one| one.uuid()).collect();
        sqlx::query("SELECT 1 FROM pix.source_record WHERE id = ANY($1) ORDER BY id FOR UPDATE")
            .bind(&going)
            .execute(&mut *connection)
            .await?;
        sqlx::query("SELECT 1 FROM pix.person WHERE id = ANY($1) ORDER BY id FOR UPDATE")
            .bind(&touched)
            .execute(&mut *connection)
            .await?;
        Ok(())
    }
}
