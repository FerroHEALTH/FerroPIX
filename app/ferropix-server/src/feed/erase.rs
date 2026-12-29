// SPDX-FileCopyrightText: Cadasto B.V.
// SPDX-License-Identifier: BUSL-1.1

//! The erasure of one record of a Source (#1352, GDPR Art. 17(1)).
//!
//! The record, every version and all that is made of it leave the store in one
//! transaction, and the person is served again from the records that are left.
//!
//! A person goes with the last record, and with them the persons merged into them and
//! their pseudonyms. A record the Source replaced goes with the one that replaced it. A
//! held record goes nowhere. Before the caller commits, the store is read for each id
//! that was erased, and one that is still found refuses the erasure.
//!
//! No route calls it: an erasure that a restored backup would undo unseen is not
//! offered before its journal exists (#1353). A message for an erased number is not
//! refused yet either. IHE has a removal and no erasure (PIXm 3.1.0
//! §2:3.104.4.3.3, PMIR 1.6.0 §2:3.93.4.1.3.1): our own design.

use std::collections::BTreeSet;

use sqlx::{PgConnection, Postgres, Transaction};
use uuid::Uuid;

use crate::feed::announce::{self, Change};
use crate::feed::write::{self, Subjects};
use crate::feed::{Context, FeedError, link};
use crate::store::record::{PersonId, RecordId};
use crate::store::seal::{IdentifierValue, SealError};
use crate::store::{Store, StoreError};

/// The kind of the steward action an erasure leaves, which names nobody.
pub const ERASE: &str = "erase";

/// What a message that was withdrawn by an erasure reads as its last failure.
const WITHDRAWN: &str = "withdrawn: it told of an erased record";

/// The ground of an erasure, a point of GDPR Art. 17(1).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Ground {
    /// (a), no longer necessary.
    NoLongerNecessary,
    /// (b), the consent is withdrawn.
    ConsentWithdrawn,
    /// (c), the person objects.
    Objection,
    /// (d), unlawfully processed.
    Unlawful,
    /// (e), a legal obligation to erase.
    LegalObligation,
    /// (f), collected from a child.
    Child,
}

impl Ground {
    /// Returns its point of Art. 17(1).
    #[must_use]
    pub const fn point(self) -> &'static str {
        match self {
            Self::NoLongerNecessary => "a",
            Self::ConsentWithdrawn => "b",
            Self::Objection => "c",
            Self::Unlawful => "d",
            Self::LegalObligation => "e",
            Self::Child => "f",
        }
    }
}

/// The erasure an administrator asks for.
#[derive(Debug, Clone)]
pub struct Erasure {
    /// The system of the Source's domain, which the record has to be of.
    pub system: String,
    /// The record.
    pub record: RecordId,
    /// The version of it that was read.
    pub version: i32,
    /// The ground.
    pub ground: Ground,
    /// The administrator's own number of the case, which names no patient.
    pub case_number: String,
    /// Whether the records under the person's pseudonyms are dealt with.
    pub pseudonyms_settled: bool,
}

/// What an erasure did, which is what its administrator is told.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Erased {
    /// The act the store keeps, without an id of what it erased.
    pub act: Uuid,
    /// How many records went: the one asked for and those it had replaced.
    pub records: usize,
    /// How many persons went, none while another record is left.
    pub persons: usize,
    /// How many waiting messages were withdrawn.
    pub messages: usize,
}

/// Why nothing was erased.
#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum EraseError {
    /// The Source's domain holds no such record.
    #[error("the domain holds no record of this id")]
    NotFound,
    /// The record or its person changed since it was read.
    #[error("the record changed since it was read")]
    Stale,
    /// Its Source replaced the record, which goes with the one named here.
    #[error("the record was replaced, and goes with the one that replaced it")]
    Replaced(RecordId),
    /// A hold stands on the record or on one it replaced.
    #[error("a hold stands on the record")]
    Held,
    /// The record is a master identity's own, whose person has other records.
    #[error("the record is the master identity of a person who has other records")]
    Master,
    /// The person goes, and has a pseudonym in each of the domains named here.
    #[error("the person has pseudonyms, and the records under them are not said to be dealt with")]
    Pseudonyms(Vec<String>),
    /// A relation still names what was erased.
    #[error("the store still names the record in {}", .0.join(", "))]
    Named(Vec<String>),
    /// The store refused a statement.
    #[error("the store refused the erasure")]
    Feed(#[from] FeedError),
}

impl From<StoreError> for EraseError {
    fn from(error: StoreError) -> Self {
        Self::Feed(error.into())
    }
}

impl From<sqlx::Error> for EraseError {
    fn from(error: sqlx::Error) -> Self {
        StoreError::from(error).into()
    }
}

impl From<SealError> for EraseError {
    fn from(error: SealError) -> Self {
        StoreError::from(error).into()
    }
}

/// The persons the erased records were ever in, each with those merged into it.
#[derive(Debug, PartialEq, Eq)]
struct Persons {
    /// Those another record is left to.
    stay: Vec<Uuid>,
    /// Those no record is left to.
    gone: Vec<Uuid>,
}

/// Erases the record `asked` names, and returns the open transaction for the caller to
/// audit and commit, with what was done.
///
/// A record that stays with the person keeps its versions and its links. The links of
/// the person lose their evidence, which holds masked values of both records. Every
/// waiting message that tells of the person or of a number of the record is withdrawn,
/// and the persons it told of are announced again as they are now.
///
/// # Errors
/// Returns [`EraseError`], and the store is as before when the transaction is dropped.
pub async fn erase(
    store: &Store,
    asked: &Erasure,
    context: &Context,
) -> Result<(Transaction<'static, Postgres>, Erased), EraseError> {
    let mut transaction = store.pool().begin().await?;
    let (domain, records) = held(&mut transaction, asked).await?;
    let persons = persons(&mut transaction, &records).await?;
    let keys = persons.stay.iter().chain(&persons.gone);
    let keys = keys.map(|id| write::person_key(PersonId::from_uuid(*id)));
    write::advisory(&mut transaction, keys.collect()).await?;
    if persons != self::persons(&mut transaction, &records).await? {
        return Err(EraseError::Stale);
    }
    let named = pseudonyms(&mut transaction, &persons.gone).await?;
    if !asked.pseudonyms_settled && !named.is_empty() {
        return Err(EraseError::Pseudonyms(named));
    }
    let touched: Vec<Uuid> = persons.stay.iter().chain(&persons.gone).copied().collect();
    let numbers = numbers(&mut transaction, store, &records).await?;
    let (messages, mut told) = withdraw(&mut transaction, store, &touched, &numbers).await?;

    let subjects = Subjects::default();
    let action = write::recorded(&mut transaction, ERASE, context, subjects, None).await?;
    let mut heads = BTreeSet::new();
    for record in &records {
        let record = RecordId::from_uuid(*record);
        if let Some(person) = link::close_link(&mut transaction, record, action).await? {
            heads.insert(person.uuid());
        }
    }
    let gone = heads.iter().filter(|head| persons.gone.contains(head));
    let deleted: Vec<Change> = gone
        .map(|head| Change::Deleted(PersonId::from_uuid(*head)))
        .collect();
    announce::announce(&mut transaction, store, &deleted).await?;

    sqlx::query("SELECT pix.erase($1, $2, $3)")
        .bind(&records)
        .bind(&persons.gone)
        .bind(&touched)
        .execute(&mut *transaction)
        .await?;
    told.extend(heads);
    let changes = standing(&mut transaction, &told).await?;
    announce::announce(&mut transaction, store, &changes).await?;

    let erased: Vec<Uuid> = records.iter().chain(&persons.gone).copied().collect();
    let numbers: Vec<&str> = numbers.iter().map(|(_, value)| value.expose()).collect();
    let named: Vec<String> = sqlx::query_scalar("SELECT DISTINCT * FROM pix.naming($1, $2)")
        .bind(&erased)
        .bind(&numbers)
        .fetch_all(&mut *transaction)
        .await?;
    if !named.is_empty() {
        return Err(EraseError::Named(named));
    }
    let count = |many: usize| i32::try_from(many).unwrap_or(i32::MAX);
    let act = sqlx::query_scalar(
        "INSERT INTO pix.erasure
             (actor, domain_id, ground, case_number, records, persons, messages)
         VALUES ($1, $2, $3, $4, $5, $6, $7) RETURNING id",
    )
    .bind(&context.actor)
    .bind(domain)
    .bind(asked.ground.point())
    .bind(&asked.case_number)
    .bind(count(records.len()))
    .bind(count(persons.gone.len()))
    .bind(count(messages))
    .fetch_one(&mut *transaction)
    .await?;
    let done = Erased {
        act,
        records: records.len(),
        persons: persons.gone.len(),
        messages,
    };
    Ok((transaction, done))
}

/// Locks the record `asked` names with those it replaced, and returns its domain and
/// their ids.
async fn held(
    connection: &mut PgConnection,
    asked: &Erasure,
) -> Result<(Uuid, Vec<Uuid>), EraseError> {
    // NOTE: PostgreSQL explicit-locking §13.3.2: FOR UPDATE conflicts with the KEY SHARE of a
    // foreign key too, so no version, link or pair is made of a record while it goes.
    let found: Option<(Uuid, i32, Option<Uuid>)> = sqlx::query_as(
        "SELECT r.domain_id, r.head_version, r.replaced_by
         FROM pix.source_record r JOIN pix.identifier_domain d ON d.id = r.domain_id
         WHERE r.id = $1 AND d.system = $2 FOR UPDATE OF r",
    )
    .bind(asked.record.uuid())
    .bind(&asked.system)
    .fetch_optional(&mut *connection)
    .await?;
    let (domain, version, replaced) = found.ok_or(EraseError::NotFound)?;
    if let Some(by) = replaced {
        return Err(EraseError::Replaced(RecordId::from_uuid(by)));
    }
    if version != asked.version {
        return Err(EraseError::Stale);
    }
    let records: Vec<Uuid> = sqlx::query_scalar(
        "WITH RECURSIVE below (id) AS (
             SELECT $1::uuid
             UNION
             SELECT r.id FROM pix.source_record r JOIN below b ON r.replaced_by = b.id
             WHERE r.domain_id = $2
         )
         SELECT r.id FROM pix.source_record r WHERE r.id IN (SELECT id FROM below)
         ORDER BY r.id FOR UPDATE",
    )
    .bind(asked.record.uuid())
    .bind(domain)
    .fetch_all(&mut *connection)
    .await?;
    let hold: bool = sqlx::query_scalar(
        "SELECT EXISTS (SELECT 1 FROM pix.record_hold WHERE record_id = ANY($1))",
    )
    .bind(&records)
    .fetch_one(&mut *connection)
    .await?;
    if hold {
        return Err(EraseError::Held);
    }
    let master: bool = sqlx::query_scalar(
        "SELECT EXISTS (
             SELECT 1 FROM pix.link l
             JOIN pix.link o ON o.person_id = l.person_id AND upper_inf(o.valid)
             WHERE l.record_id = $1 AND upper_inf(l.valid) AND o.record_id <> ALL($2)
               AND (SELECT kind = 'master' FROM pix.identifier_domain WHERE id = $3))",
    )
    .bind(asked.record.uuid())
    .bind(&records)
    .bind(domain)
    .fetch_one(&mut *connection)
    .await?;
    if master {
        return Err(EraseError::Master);
    }
    Ok((domain, records))
}

/// Returns the persons `records` were ever in, with the survivor each was merged into
/// and all that were merged into that one.
///
/// A person stays while another record had its last link to them or to one of those
/// merged into them. A link another record had before that is history, which goes with
/// a person who goes.
async fn persons(connection: &mut PgConnection, records: &[Uuid]) -> Result<Persons, EraseError> {
    let rows: Vec<(Uuid, bool)> = sqlx::query_as(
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
         SELECT w.id, w.head IN (SELECT head FROM left_to) FROM within w ORDER BY w.id",
    )
    .bind(records)
    .fetch_all(&mut *connection)
    .await?;
    let (stay, gone): (Vec<_>, Vec<_>) = rows.into_iter().partition(|(_, stays)| *stays);
    let ids = |rows: Vec<(Uuid, bool)>| rows.into_iter().map(|(id, _)| id).collect();
    Ok(Persons {
        stay: ids(stay),
        gone: ids(gone),
    })
}

/// Returns the names of the pseudonym domains in which one of `gone` has a pseudonym.
async fn pseudonyms(
    connection: &mut PgConnection,
    gone: &[Uuid],
) -> Result<Vec<String>, EraseError> {
    Ok(sqlx::query_scalar(
        "SELECT DISTINCT d.name FROM pix.pseudonym p
         JOIN pix.pseudonym_domain d ON d.id = p.domain_id
         WHERE p.person_id = ANY($1) ORDER BY d.name",
    )
    .bind(gone)
    .fetch_all(&mut *connection)
    .await?)
}

/// Returns each number `records` ever carried that no other record carries, with its
/// domain.
async fn numbers(
    connection: &mut PgConnection,
    store: &Store,
    records: &[Uuid],
) -> Result<Vec<(Uuid, IdentifierValue)>, EraseError> {
    let rows: Vec<(Uuid, Option<Vec<u8>>, Option<String>)> = sqlx::query_as(
        "SELECT DISTINCT ON (c.domain_id, c.identifier_hmac)
                c.domain_id, c.identifier_sealed, c.identifier_value
         FROM (SELECT domain_id, identifier_hmac, identifier_sealed, identifier_value
               FROM pix.carried_identifier WHERE record_id = ANY($1)
               UNION ALL
               SELECT domain_id, identifier_hmac, identifier_sealed, identifier_value
               FROM pix.source_record WHERE id = ANY($1)) c
         WHERE NOT EXISTS (
             SELECT 1 FROM pix.carried_identifier o
             WHERE o.domain_id = c.domain_id AND o.identifier_hmac = c.identifier_hmac
               AND o.record_id <> ALL($1))
         ORDER BY c.domain_id, c.identifier_hmac",
    )
    .bind(records)
    .fetch_all(&mut *connection)
    .await?;
    let mut numbers = Vec::with_capacity(rows.len());
    for (domain, sealed, plain) in rows {
        let value = match sealed {
            Some(sealed) => Some(store.sealer().open(domain, &sealed)?),
            None => plain.and_then(IdentifierValue::new),
        };
        numbers.extend(value.map(|value| (domain, value)));
    }
    Ok(numbers)
}

/// Withdraws every waiting message that tells of one of `touched` or holds one of
/// `numbers`, and returns how many, with the persons they told of.
///
/// A row does not say whom it tells of, so that no feed pays for saying it; an erasure
/// opens each waiting one instead. An HL7 v2 message names a person by the numbers
/// alone, and one of another domain can have the same value, so the persons who have it
/// in any domain are told of again.
async fn withdraw(
    connection: &mut PgConnection,
    store: &Store,
    touched: &[Uuid],
    numbers: &[(Uuid, IdentifierValue)],
) -> Result<(usize, BTreeSet<Uuid>), EraseError> {
    let waiting: Vec<(Uuid, Vec<u8>)> = sqlx::query_as(
        "SELECT id, payload_sealed FROM pix.outbox
         WHERE delivered_at IS NULL AND abandoned_at IS NULL ORDER BY id FOR UPDATE",
    )
    .fetch_all(&mut *connection)
    .await?;
    let mut withdrawn = Vec::new();
    let mut told = BTreeSet::new();
    let mut values = BTreeSet::new();
    for (id, sealed) in waiting {
        let payload = store.sealer().open(id, &sealed)?;
        let text = payload.expose();
        let ids = ids_in(text);
        let found: Vec<&str> = numbers
            .iter()
            .map(|(_, value)| value.expose())
            .filter(|value| names(text, value))
            .collect();
        if found.is_empty() && !touched.iter().any(|person| ids.contains(person)) {
            continue;
        }
        withdrawn.push(id);
        told.extend(ids);
        values.extend(found);
    }
    if !withdrawn.is_empty() {
        sqlx::query(
            "UPDATE pix.outbox SET abandoned_at = now(), last_failure = $2 WHERE id = ANY($1)",
        )
        .bind(&withdrawn)
        .bind(WITHDRAWN)
        .execute(&mut *connection)
        .await?;
    }
    let domains: Vec<Uuid> = sqlx::query_scalar("SELECT id FROM pix.identifier_domain ORDER BY id")
        .fetch_all(&mut *connection)
        .await?;
    for value in values.into_iter().filter_map(IdentifierValue::new) {
        let hmacs: Vec<_> = domains
            .iter()
            .map(|domain| store.sealer().hmac(*domain, &value).to_vec())
            .collect();
        let persons: Vec<Uuid> = sqlx::query_scalar(
            "SELECT l.person_id FROM unnest($1::uuid[], $2::bytea[]) AS n (domain_id, hmac)
             JOIN pix.source_record r
               ON r.domain_id = n.domain_id AND r.identifier_hmac = n.hmac
             JOIN pix.link l ON l.record_id = r.id AND upper_inf(l.valid)",
        )
        .bind(&domains)
        .bind(&hmacs)
        .fetch_all(&mut *connection)
        .await?;
        told.extend(persons);
    }
    Ok((withdrawn.len(), told))
}

/// Returns each UUID `text` holds.
fn ids_in(text: &str) -> BTreeSet<Uuid> {
    text.split(|letter: char| !letter.is_ascii_hexdigit() && letter != '-')
        .filter(|word| word.len() == 36)
        .filter_map(|word| Uuid::parse_str(word).ok())
        .collect()
}

/// Whether the message `text` holds the number `value` as a whole: a component of an
/// HL7 v2 `CX`, or a quoted value of JSON or XML.
fn names(text: &str, value: &str) -> bool {
    text.match_indices(value).any(|(at, found)| {
        let before = text.get(..at).and_then(|before| before.chars().next_back());
        let after = text
            .get(at.saturating_add(found.len())..)
            .and_then(|after| after.chars().next());
        matches!(
            (before, after),
            (Some('|' | '~'), Some('^')) | (Some('"'), Some('"'))
        )
    })
}

/// Returns the change that tells of each of `told` who is a person still, as they are now.
async fn standing(
    connection: &mut PgConnection,
    told: &BTreeSet<Uuid>,
) -> Result<Vec<Change>, EraseError> {
    let told: Vec<Uuid> = told.iter().copied().collect();
    let rows: Vec<(Uuid, bool)> = sqlx::query_as(
        "SELECT id, status = 'merged' FROM pix.person WHERE id = ANY($1) ORDER BY id",
    )
    .bind(&told)
    .fetch_all(&mut *connection)
    .await?;
    Ok(rows
        .into_iter()
        .map(|(id, merged)| {
            let person = PersonId::from_uuid(id);
            if merged {
                Change::Merged(person)
            } else {
                Change::Updated(person)
            }
        })
        .collect())
}

#[cfg(test)]
mod tests {
    use super::{ids_in, names};

    #[test]
    fn a_number_is_found_as_a_whole_value_alone() {
        assert!(names("PID|1||H-1^^^HOSP&2.999&ISO||", "H-1"));
        assert!(names("PID|1||X^^^A~H-1^^^HOSP||", "H-1"));
        assert!(names(r#"{"value":"H-1"}"#, "H-1"));
        for other in ["PID|1||H-12^^^HOSP||", "PID|1||AH-1^^^HOSP||", "H-1"] {
            assert!(!names(other, "H-1"), "{other}");
        }
    }

    #[test]
    fn the_ids_of_a_message_are_read_from_its_references_and_ids() {
        let id = "01a2c095-4122-762b-a625-efacdbc53f90";
        let message = format!(r#"{{"id":"{id}","reference":"Patient/{id}","date":"2026-12-29"}}"#);
        assert_eq!(1, ids_in(&message).len());
    }
}
