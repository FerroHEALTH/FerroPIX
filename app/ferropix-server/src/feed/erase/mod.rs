// SPDX-FileCopyrightText: Cadasto B.V.
// SPDX-License-Identifier: BUSL-1.1

//! The erasure of one record of a Source (#1352, GDPR Art. 17(1)).
//!
//! The record, every version and all that is made of it leave the store in one
//! transaction, and the person is served again from the records that are left.
//!
//! A person goes with the last record, and with them the persons merged into them and
//! their pseudonyms. A record the Source replaced goes with the one that replaced it. A
//! held record goes nowhere. The request states all of it as it was read, and one that
//! does not hold any more erases nothing. Before the caller commits, the store is read
//! for each id and each value that was erased, and one that is still found refuses the
//! erasure.
//!
//! No route calls it: an erasure that a restored backup would undo unseen is not
//! offered before its journal exists (#1353). A message for an erased number is not
//! refused yet either. IHE has a removal and no erasure (PIXm 3.1.0
//! §2:3.104.4.3.3, PMIR 1.6.0 §2:3.93.4.1.3.1): our own design.

use std::collections::BTreeSet;

use sqlx::{PgConnection, Postgres, Transaction};
use uuid::Uuid;

use crate::feed::announce::Change;
use crate::feed::erase::reach::{Goes, Reach};
use crate::feed::write::{self, Subjects};
use crate::feed::{Context, FeedError, link};
use crate::store::record::{PersonId, RecordId};
use crate::store::seal::SealError;
use crate::store::{Store, StoreError};

pub mod reach;
mod told;

/// The kind of the steward action an erasure leaves, which names nobody.
pub const ERASE: &str = "erase";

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
    /// What goes with it, as [`reach::goes`] read it.
    pub goes: Goes,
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
    /// The request does not state what goes as it is now.
    #[error("the record or its person changed since it was read")]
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
    /// The waiting message `message` does not open, so nobody can say whom it tells of.
    ///
    /// An operator who passes over it lets the erasure go on.
    #[error("the waiting message {message} does not open under the store's key")]
    Unreadable {
        /// The message.
        message: Uuid,
        /// Why it does not open.
        #[source]
        source: SealError,
    },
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

/// Erases the record `asked` names, and returns the open transaction for the caller to
/// audit and commit, with what was done.
///
/// A record that stays with the person keeps its versions and its links. The links of
/// the person lose their evidence, which holds masked values of both records. Every
/// waiting message that tells of the person or of a number of the record is withdrawn,
/// and the persons it told of are announced again as they are now. A person who goes is
/// announced as deleted, also when the Source removed the record before: that message
/// can be one of those withdrawn.
///
/// # Errors
/// Returns [`EraseError`], and the store is as before when the transaction is dropped.
pub async fn erase(
    store: &Store,
    asked: &Erasure,
    context: &Context,
) -> Result<(Transaction<'static, Postgres>, Erased), EraseError> {
    let mut transaction = store.pool().begin().await?;
    let reach = held(&mut transaction, asked).await?;
    let records: Vec<Uuid> = reach.goes.records.keys().map(|one| one.uuid()).collect();
    let gone: Vec<Uuid> = reach.goes.persons.iter().map(|one| one.uuid()).collect();
    let touched = reach.touched();
    let numbers = told::numbers(&mut transaction, store, &records).await?;
    let (messages, mut again) = told::withdraw(&mut transaction, store, &touched, &numbers).await?;

    let subjects = Subjects::default();
    let action = write::recorded(&mut transaction, ERASE, context, subjects, None).await?;
    for record in reach.goes.records.keys() {
        let left = link::close_link(&mut transaction, *record, action).await?;
        again.extend(left.map(PersonId::uuid));
    }
    let deleted: Vec<Change> = reach.ended.iter().copied().map(Change::Deleted).collect();
    told::tell(&mut transaction, store, &deleted).await?;

    // Each value is read before its rows go, and looked for afterwards.
    let keys: Vec<String> = sqlx::query_scalar(
        "SELECT DISTINCT k.value
         FROM pix.record_block b
         CROSS JOIN LATERAL unnest(ARRAY[b.block_phonetic, b.block_postal]) AS k (value)
         WHERE b.record_id = ANY($1) AND k.value IS NOT NULL",
    )
    .bind(&records)
    .fetch_all(&mut *transaction)
    .await?;
    sqlx::query("SELECT pix.erase($1, $2, $3)")
        .bind(&records)
        .bind(&gone)
        .bind(&touched)
        .execute(&mut *transaction)
        .await?;
    let changes = told::standing(&mut transaction, &again).await?;
    told::tell(&mut transaction, store, &changes).await?;

    let asked_for = told::asked_for(&mut transaction, &reach.goes.persons, &numbers).await?;
    let erased: Vec<Uuid> = records.iter().chain(&gone).copied().collect();
    let hmacs: Vec<&[u8]> = numbers
        .iter()
        .map(|number| number.hmac.as_slice())
        .collect();
    let mut named: BTreeSet<String> = sqlx::query_scalar("SELECT * FROM pix.naming($1, $2, $3)")
        .bind(&erased)
        .bind(&hmacs)
        .bind(&keys)
        .fetch_all(&mut *transaction)
        .await?
        .into_iter()
        .collect();
    if asked_for {
        named.insert(String::from("subscription"));
    }
    if !named.is_empty() {
        return Err(EraseError::Named(named.into_iter().collect()));
    }
    let done = Erased {
        act: recorded(&mut transaction, asked, &reach, messages, context).await?,
        records: records.len(),
        persons: gone.len(),
        messages,
    };
    Ok((transaction, done))
}

/// Writes the act, which names neither the record nor the person, and returns its id.
async fn recorded(
    connection: &mut PgConnection,
    asked: &Erasure,
    reach: &Reach,
    messages: usize,
    context: &Context,
) -> Result<Uuid, EraseError> {
    let count = |many: usize| i32::try_from(many).unwrap_or(i32::MAX);
    Ok(sqlx::query_scalar(
        "INSERT INTO pix.erasure
             (actor, domain_id, ground, case_number, records, persons, messages)
         VALUES ($1, $2, $3, $4, $5, $6, $7) RETURNING id",
    )
    .bind(&context.actor)
    .bind(reach.domain)
    .bind(asked.ground.point())
    .bind(&asked.case_number)
    .bind(count(reach.goes.records.len()))
    .bind(count(reach.goes.persons.len()))
    .bind(count(messages))
    .fetch_one(&mut *connection)
    .await?)
}

/// Locks all that the erasure `asked` for reaches and returns it, when it is what the
/// request states and nothing forbids that it goes.
async fn held(connection: &mut PgConnection, asked: &Erasure) -> Result<Reach, EraseError> {
    let seen = reach::read(&mut *connection, &asked.system, asked.record).await?;
    seen.hold(&mut *connection).await?;
    let reach = reach::read(&mut *connection, &asked.system, asked.record).await?;
    if reach != seen || reach.goes != asked.goes {
        return Err(EraseError::Stale);
    }
    let records: Vec<Uuid> = reach.goes.records.keys().map(|one| one.uuid()).collect();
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
    .bind(reach.domain)
    .fetch_one(&mut *connection)
    .await?;
    if master {
        return Err(EraseError::Master);
    }
    let gone: Vec<Uuid> = reach.goes.persons.iter().map(|one| one.uuid()).collect();
    let pseudonyms: Vec<String> = sqlx::query_scalar(
        "SELECT DISTINCT d.name FROM pix.pseudonym p
         JOIN pix.pseudonym_domain d ON d.id = p.domain_id
         WHERE p.person_id = ANY($1) ORDER BY d.name",
    )
    .bind(&gone)
    .fetch_all(&mut *connection)
    .await?;
    if !asked.pseudonyms_settled && !pseudonyms.is_empty() {
        return Err(EraseError::Pseudonyms(pseudonyms));
    }
    Ok(reach)
}
