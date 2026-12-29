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
//! It commits only with its line in the [`journal`] outside the database, so that a
//! store restored from a backup is not served before it was erased again
//! ([`standing`], [`replay`]).
//!
//! The number of each record leaves its [`trace`], so a source that sends it again is
//! refused.
//!
//! No route calls it. IHE has a
//! removal and no erasure (PIXm 3.1.0 §2:3.104.4.3.3, PMIR 1.6.0 §2:3.93.4.1.3.1): our
//! own design.

use std::collections::{BTreeMap, BTreeSet};

use sqlx::{PgConnection, Postgres, Transaction};
use uuid::Uuid;

use crate::feed::announce::Change;
use crate::feed::erase::journal::{Act, Content, Journal, JournalError};
use crate::feed::erase::reach::{Goes, Reach};
use crate::feed::erase::trace::Left;
use crate::feed::write::{self, Subjects};
use crate::feed::{Context, FeedError, link};
use crate::store::record::{self, PersonId, RecordId};
use crate::store::seal::{IdentifierValue, SealError};
use crate::store::{Store, StoreError};

pub mod journal;
pub mod reach;
pub mod replay;
pub mod standing;
mod told;
pub mod trace;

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

/// An erasure that is done in the store and not committed.
///
/// Its one way to be committed writes its line in the journal first.
#[must_use = "an erasure that is dropped erases nothing"]
pub struct Erasing {
    /// The transaction.
    transaction: Transaction<'static, Postgres>,
    /// What it did.
    done: Erased,
    /// Its line, without a number yet.
    line: Content,
    /// The own numbers of the records, which leave their traces.
    numbers: Vec<IdentifierValue>,
    /// The pseudonyms of the persons, which leave theirs.
    pseudonyms: BTreeSet<Pseudonym>,
}

impl std::fmt::Debug for Erasing {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_tuple("Erasing").field(&self.done).finish()
    }
}

impl Erasing {
    /// What it did, with the connection for the audit record of it.
    pub fn done(&mut self) -> (Erased, &mut PgConnection) {
        (self.done, &mut self.transaction)
    }

    /// Commits the erasure with its line in `journal`.
    ///
    /// The line is on the disk before the commit and gets its number after it. When the
    /// server ends in between, or the journal fails there, the next look at the journal
    /// gives it its number ([`standing`]).
    ///
    /// # Errors
    /// Returns [`EraseError::Journal`] when the line cannot be written or the journal
    /// and the store do not hold the same acts, and [`EraseError::Feed`] when the store
    /// refuses the commit. Nothing is erased then, unless the connection broke during the
    /// commit itself, and the next look at the journal finds out.
    pub async fn commit(mut self, journal: &Journal) -> Result<Erased, EraseError> {
        let head = standing::take(&mut self.transaction, journal).await?;
        let of = head.journal.ok_or(JournalError::NotBegun)?;
        let number = head.number.saturating_add(1);
        let mut line = self.line;
        line.number = number;
        let marked = |(record, versions)| (record, journal.versions(record, versions));
        line.records = line.records.into_iter().map(marked).collect();
        line.pseudonyms = journal.pseudonyms(of, line.pseudonyms);
        let act = line.act.id;
        let name = journal.work(move |files| Ok(files.name(of, act))).await?;
        recorded(&mut self.transaction, &line.act, None).await?;
        let system = &line.act.system;
        line.numbers = journal
            .traces()
            .left(system, &self.numbers, &self.pseudonyms)?;
        trace::keep(
            &mut self.transaction,
            system,
            &line.numbers,
            journal.traces(),
        )
        .await?;
        standing::moved(&mut self.transaction, of, number, &name).await?;
        journal
            .work(move |files| files.write_pending(of, &line))
            .await?;
        self.transaction.commit().await?;
        if let Err(error) = journal
            .work(move |files| files.confirm(number, &name))
            .await
        {
            let error = ferrohealth_server::run::chain(&error);
            tracing::error!(error = %error, "an erasure is done and its line has no number yet; the next look gives it one");
        }
        Ok(self.done)
    }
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
    /// A replay finds a version the erasure did not know.
    #[error("a source sent the record again after the store was restored")]
    Since,
    /// A replay finds a record beside the erased one that the erasure did not take.
    #[error(
        "the store takes another record for one it replaced, which was undone before the erasure"
    )]
    Beside,
    /// The journal of erasures cannot take the line, so nothing was erased.
    #[error("the journal of erasures cannot take the erasure")]
    Journal(#[from] JournalError),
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

/// Erases the record `asked` names, and returns it uncommitted for the caller to audit
/// and commit.
///
/// A record that stays with the person keeps its versions and its links. The links of
/// the person lose their evidence, which holds masked values of both records. Every
/// waiting message that tells of the person or of a number of the record is withdrawn,
/// and the persons it told of are announced again as they are now. A person who goes is
/// announced as deleted, also when the Source removed the record before: that message
/// can be one of those withdrawn.
///
/// # Errors
/// Returns [`EraseError`], and the store is as before when the erasure is dropped.
pub async fn erase(
    store: &Store,
    asked: &Erasure,
    context: &Context,
) -> Result<Erasing, EraseError> {
    let mut transaction = store.pool().begin().await?;
    let reach = held(&mut transaction, asked).await?;
    let (id, at): (Uuid, i64) =
        sqlx::query_as("SELECT uuidv7(), (extract(epoch FROM now()) * 1000000)::bigint")
            .fetch_one(&mut *transaction)
            .await?;
    let records: Vec<Uuid> = reach.goes.records.keys().map(|one| one.uuid()).collect();
    let versions = versions(&mut transaction, &records).await?;
    let pseudonyms = pseudonyms(&mut transaction, &reach.goes.persons).await?;
    let mut numbers = Vec::new();
    for record in reach.goes.records.keys() {
        numbers.push(record::identifier(&mut *transaction, store.sealer(), *record).await?);
    }
    let messages = remove(&mut transaction, store, &reach, context, News::Told).await?;
    let done = Erased {
        act: id,
        records: records.len(),
        persons: reach.goes.persons.len(),
        messages: messages.len(),
    };
    let count = |many: usize| i32::try_from(many).unwrap_or(i32::MAX);
    let line = Content {
        number: 0,
        act: Act {
            id,
            at,
            actor: context.actor.clone(),
            system: asked.system.clone(),
            ground: asked.ground.point().to_owned(),
            case_number: asked.case_number.clone(),
            records: count(done.records),
            persons: count(done.persons),
            messages: count(done.messages),
        },
        records: versions,
        pseudonyms: pseudonyms.iter().map(|one| one.value.clone()).collect(),
        numbers: Left::default(),
    };
    Ok(Erasing {
        transaction,
        done,
        line,
        numbers,
        pseudonyms,
    })
}

/// Whether the others are told of an erasure.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum News {
    /// The subscribers and the consumers are told, as of any change (GDPR Art. 19).
    Told,
    /// They were told when it was first done.
    Known,
}

/// Takes all that `reach` says goes out of the store, and returns the waiting messages
/// it withdrew.
async fn remove(
    connection: &mut PgConnection,
    store: &Store,
    reach: &Reach,
    context: &Context,
    news: News,
) -> Result<Vec<Uuid>, EraseError> {
    let records: Vec<Uuid> = reach.goes.records.keys().map(|one| one.uuid()).collect();
    let gone: Vec<Uuid> = reach.goes.persons.iter().map(|one| one.uuid()).collect();
    let touched = reach.touched();
    let numbers = told::numbers(connection, store, &records).await?;
    let (messages, mut again) = told::withdraw(connection, store, &touched, &numbers).await?;

    let subjects = Subjects::default();
    let action = write::recorded(connection, ERASE, context, subjects, None).await?;
    for record in reach.goes.records.keys() {
        let left = link::close_link(connection, *record, action).await?;
        again.extend(left.map(PersonId::uuid));
    }
    match news {
        News::Told => {
            let deleted: Vec<Change> = reach.ended.iter().copied().map(Change::Deleted).collect();
            told::tell(connection, store, &deleted).await?;
        }
        News::Known => again.retain(|person| !touched.contains(person)),
    }

    // Each value is read before its rows go, and looked for afterwards.
    let keys: Vec<String> = sqlx::query_scalar(
        "SELECT DISTINCT k.value
         FROM pix.record_block b
         CROSS JOIN LATERAL unnest(ARRAY[b.block_phonetic, b.block_postal]) AS k (value)
         WHERE b.record_id = ANY($1) AND k.value IS NOT NULL",
    )
    .bind(&records)
    .fetch_all(&mut *connection)
    .await?;
    sqlx::query("SELECT pix.erase($1, $2, $3)")
        .bind(&records)
        .bind(&gone)
        .bind(&touched)
        .execute(&mut *connection)
        .await?;
    let changes = told::standing(connection, &again).await?;
    told::tell(connection, store, &changes).await?;

    let asked_for = told::asked_for(connection, &reach.goes.persons, &numbers).await?;
    let erased: Vec<Uuid> = records.iter().chain(&gone).copied().collect();
    let hmacs: Vec<&[u8]> = numbers
        .iter()
        .map(|number| number.hmac.as_slice())
        .collect();
    let mut named: BTreeSet<String> = sqlx::query_scalar("SELECT * FROM pix.naming($1, $2, $3)")
        .bind(&erased)
        .bind(&hmacs)
        .bind(&keys)
        .fetch_all(&mut *connection)
        .await?
        .into_iter()
        .collect();
    if asked_for {
        named.insert(String::from("subscription"));
    }
    if named.is_empty() {
        Ok(messages)
    } else {
        Err(EraseError::Named(named.into_iter().collect()))
    }
}

/// Returns each version of `records` as its number and the instant it was received, in
/// their order: together they name one version of one history.
async fn versions(
    connection: &mut PgConnection,
    records: &[Uuid],
) -> Result<BTreeMap<Uuid, Vec<String>>, EraseError> {
    let rows: Vec<(Uuid, String)> = sqlx::query_as(
        "SELECT record_id, version || ' ' || (extract(epoch FROM received_at) * 1000000)::bigint
         FROM pix.source_record_version WHERE record_id = ANY($1) ORDER BY record_id, version",
    )
    .bind(records)
    .fetch_all(connection)
    .await?;
    let mut versions: BTreeMap<Uuid, Vec<String>> = BTreeMap::new();
    for (record, version) in rows {
        versions.entry(record).or_default().push(version);
    }
    Ok(versions)
}

/// A pseudonym of a person who goes.
#[derive(Clone, PartialEq, Eq, PartialOrd, Ord, sqlx::FromRow)]
struct Pseudonym {
    /// Its value.
    value: String,
    /// The namespace of its domain.
    namespace: String,
    /// The name of its domain.
    name: String,
}

/// Returns each pseudonym of `persons`.
async fn pseudonyms(
    connection: &mut PgConnection,
    persons: &BTreeSet<PersonId>,
) -> Result<BTreeSet<Pseudonym>, EraseError> {
    let persons: Vec<Uuid> = persons.iter().map(|one| one.uuid()).collect();
    let rows: Vec<Pseudonym> = sqlx::query_as(
        "SELECT p.value::text AS value, d.namespace, d.name FROM pix.pseudonym p
         JOIN pix.pseudonym_domain d ON d.id = p.domain_id WHERE p.person_id = ANY($1)",
    )
    .bind(&persons)
    .fetch_all(connection)
    .await?;
    Ok(rows.into_iter().collect())
}

/// Writes the act, which names neither the record nor the person; `left_by` is the
/// administrator who left its records standing after a restore.
async fn recorded(
    connection: &mut PgConnection,
    act: &Act,
    left_by: Option<&str>,
) -> Result<(), StoreError> {
    sqlx::query(
        "INSERT INTO pix.erasure
             (id, at, actor, domain_id, ground, case_number, records, persons, messages, left_by)
         VALUES ($1, timestamptz 'epoch' + $2 * interval '1 microsecond', $3,
                 (SELECT id FROM pix.identifier_domain WHERE system = $4),
                 $5, $6, $7, $8, $9, $10)",
    )
    .bind(act.id)
    .bind(act.at)
    .bind(&act.actor)
    .bind(&act.system)
    .bind(&act.ground)
    .bind(&act.case_number)
    .bind(act.records)
    .bind(act.persons)
    .bind(act.messages)
    .bind(left_by)
    .execute(connection)
    .await?;
    Ok(())
}

/// Locks all that the erasure `asked` for reaches and returns it, when it is what the
/// request states and nothing forbids that it goes.
async fn held(connection: &mut PgConnection, asked: &Erasure) -> Result<Reach, EraseError> {
    let reach = reach::locked(connection, &asked.system, asked.record).await?;
    if reach.goes != asked.goes {
        return Err(EraseError::Stale);
    }
    allowed(connection, &reach, asked.record).await?;
    let pseudonyms = pseudonyms(connection, &reach.goes.persons).await?;
    if !asked.pseudonyms_settled && !pseudonyms.is_empty() {
        let domains: BTreeSet<String> = pseudonyms.into_iter().map(|one| one.name).collect();
        return Err(EraseError::Pseudonyms(domains.into_iter().collect()));
    }
    Ok(reach)
}

/// Refuses what `reach` says goes with `record` when a hold stands on any of it, or when
/// the record is the master identity of a person who has others.
async fn allowed(
    connection: &mut PgConnection,
    reach: &Reach,
    record: RecordId,
) -> Result<(), EraseError> {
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
    .bind(record.uuid())
    .bind(&records)
    .bind(reach.domain)
    .fetch_one(&mut *connection)
    .await?;
    if master {
        return Err(EraseError::Master);
    }
    Ok(())
}
