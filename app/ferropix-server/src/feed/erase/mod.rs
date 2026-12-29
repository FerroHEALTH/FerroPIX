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
//! The operator API calls it ([`crate::operator::erasures`]). IHE has a removal and no
//! erasure (PIXm 3.1.0 §2:3.104.4.3.3, PMIR 1.6.0 §2:3.93.4.1.3.1): our own design.

use std::collections::{BTreeMap, BTreeSet};

use ihe_atna::balp::Exchange;
use sqlx::{PgConnection, Postgres, Transaction};
use uuid::Uuid;

use crate::audit::records::{self, Call};
use crate::feed::announce::Change;
use crate::feed::erase::entry::Entry;
use crate::feed::erase::journal::{Act, Content, Journal, JournalError, Says};
use crate::feed::erase::reach::{Goes, Reach};
use crate::feed::erase::trace::Left;
use crate::feed::write::{self, Subjects};
use crate::feed::{Context, FeedError, link};
use crate::store::ending::Ended;
use crate::store::outbox::News;
use crate::store::record::{self, PersonId, RecordId};
use crate::store::seal::{IdentifierValue, SealError};
use crate::store::{Store, StoreError};

pub mod accept;
mod entry;
pub mod journal;
pub mod reach;
pub mod replay;
pub mod standing;
pub(crate) mod stated;
mod told;
pub mod trace;

/// The kind of the steward action an erasure leaves, which names nobody.
pub const ERASE: &str = "erase";

/// Why an erasure ends a subscription, as its audit record says it.
const NAMED_THE_ERASED: &str = "its criteria named an erased record";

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
    /// The body it is for, which has to answer for the records of the domain.
    pub body: String,
    /// The system of the Source's domain, which the record has to be of.
    pub system: String,
    /// The record.
    pub record: RecordId,
    /// The number the record has in the domain, which says that no wrong id was given.
    pub number: IdentifierValue,
    /// What goes with it, as [`reach::goes`] read it.
    pub goes: Goes,
    /// The ground.
    pub ground: Ground,
    /// The administrator's own number of the case, which holds no number of the patient.
    pub case_number: String,
    /// The namespaces of the pseudonymisation domains whose records of the persons are
    /// dealt with.
    pub pseudonym_domains: BTreeSet<String>,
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

/// The recipients of what an erasure took away (GDPR Art. 19), each endpoint without the
/// credentials it can hold.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Recipients {
    /// The endpoints and the consumers a message of the erasure waits for.
    pub waiting: BTreeSet<String>,
    /// Those no message tells, whom the administrator tells.
    pub untold: BTreeSet<String>,
}

/// Whom an erasure concerned beside the person.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Told {
    /// Who is told and who is not.
    pub recipients: Recipients,
    /// The subscriptions it ended, since their criteria named what was erased.
    pub ended: Vec<Ended>,
}

impl Told {
    /// Returns the audit record of each subscription the erasure of `call` ended.
    pub fn records<'a>(&'a self, call: &'a Call) -> impl Iterator<Item = Exchange> + 'a {
        let ended = self.ended.iter();
        ended.map(|one| records::operator::subscription_end(call, one, NAMED_THE_ERASED))
    }
}

/// An erasure that is done in the store and not committed.
///
/// Its one way to be committed gives it its line in the journal ([`Erasing::lined`]).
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
    /// Whom it concerned.
    told: Told,
}

impl std::fmt::Debug for Erasing {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_tuple("Erasing").field(&self.done).finish()
    }
}

impl Erasing {
    /// What it did.
    #[must_use]
    pub const fn done(&self) -> Erased {
        self.done
    }

    /// Gives the erasure its line in `journal`, whose number the audit record names.
    ///
    /// The store and the journal move on together from here, so the journal's row stays
    /// locked until [`Lined::commit`].
    ///
    /// # Errors
    /// Returns [`EraseError::Journal`] when the journal and the store do not hold the
    /// same acts, and [`EraseError::Feed`] when the store refuses a statement. Nothing is
    /// erased then.
    pub async fn lined(self, journal: &Journal) -> Result<Lined, EraseError> {
        let mut line = self.line;
        let mut entry = Entry::next(self.transaction, journal, line.act.id).await?;
        line.number = entry.number;
        let marked = |(record, versions)| (record, journal.versions(record, versions));
        line.records = line.records.into_iter().map(marked).collect();
        line.pseudonyms = journal.pseudonyms(entry.of, line.pseudonyms);
        recorded(&mut entry.transaction, &line.act, None).await?;
        let system = &line.act.system;
        let traces = journal.traces();
        line.numbers = traces.left(system, &self.numbers, &self.pseudonyms)?;
        trace::keep(&mut entry.transaction, system, &line.numbers, traces).await?;
        Ok(Lined {
            entry,
            done: self.done,
            told: self.told,
            line,
        })
    }
}

/// An erasure that is done in the store with its line, and committed nowhere.
#[must_use = "an erasure that is dropped erases nothing"]
pub struct Lined {
    /// The transaction with its line.
    entry: Entry,
    /// What it did.
    done: Erased,
    /// Whom it concerned.
    told: Told,
    /// Its line.
    line: Content,
}

impl std::fmt::Debug for Lined {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_tuple("Lined").field(&self.done).finish()
    }
}

impl Lined {
    /// What it did and the number of its line.
    #[must_use]
    pub const fn done(&self) -> (Erased, u64) {
        (self.done, self.line.number)
    }

    /// Whom it concerned.
    #[must_use]
    pub const fn told(&self) -> &Told {
        &self.told
    }

    /// The connection of the erasure, for its audit records.
    pub fn connection(&mut self) -> &mut PgConnection {
        &mut self.entry.transaction
    }

    /// Commits the erasure with its line, and returns whether the line is safe.
    ///
    /// A line that is not safe is known after the next look at the journal, and a store that
    /// is restored before that look takes the erasure for one that was never done.
    ///
    /// # Errors
    /// Returns [`EraseError::Journal`] when the line cannot be written and
    /// [`EraseError::Feed`] when the store refuses the commit: nothing is erased then.
    /// Returns [`EraseError::Unknown`] when the connection broke during the commit.
    pub async fn commit(self) -> Result<bool, EraseError> {
        self.entry.commit(Says::Erasure(self.line)).await
    }
}

/// Why an erasure was not done, or is not known to be.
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
    /// The person has a pseudonym in each of the domains named here, and the request says
    /// that the records of others, or of fewer, are dealt with.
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
    /// A sender has the message `message`, which tells of the record and would arrive after
    /// the news of the erasure.
    #[error("a message about the record is with a sender")]
    Sending(Uuid),
    /// The case number holds a number or a pseudonym of the patient, and would stay.
    #[error("the case number holds a number of the patient")]
    NamesPatient,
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
    /// The body the request is for does not answer for the records of the domain.
    #[error("the domain does not name this body as the one that answers for its records")]
    NotAnswered,
    /// The store refuses no such number, so there is none to accept.
    #[error("the number is not refused as an erased one")]
    NotRefused,
    /// A record of the domain has the number that is accepted for another person.
    #[error(
        "a record of the domain still has the number, so the next message would be written over another person"
    )]
    Standing,
    /// The connection broke during the commit, so nobody knows whether it was done.
    #[error("the outcome of the erasure is not known")]
    Unknown(#[source] sqlx::Error),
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
    let reach = held(&mut transaction, store, asked).await?;
    let (id, at): (Uuid, i64) =
        sqlx::query_as("SELECT uuidv7(), (extract(epoch FROM now()) * 1000000)::bigint")
            .fetch_one(&mut *transaction)
            .await?;
    tells_of(&mut transaction, id).await?;
    let records: Vec<Uuid> = reach.goes.records.keys().map(|one| one.uuid()).collect();
    let versions = versions(&mut transaction, &records).await?;
    let pseudonyms = pseudonyms(&mut transaction, &reach.goes.persons).await?;
    let known = told::numbers(&mut transaction, store, &records).await?;
    let known = known.iter().map(|one| one.value.expose());
    let mut known = known.chain(pseudonyms.iter().map(|one| one.value.as_str()));
    if known.any(|value| stated::holds(&asked.case_number, value)) {
        return Err(EraseError::NamesPatient);
    }
    let mut numbers = Vec::new();
    for record in reach.goes.records.keys() {
        numbers.push(record::identifier(&mut *transaction, store.sealer(), *record).await?);
    }
    let (messages, ended) = remove(&mut transaction, store, &reach, context).await?;
    let recipients = told::recipients(&mut transaction, store, id, &messages, &ended).await?;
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
        told: Told { recipients, ended },
    })
}

/// Has each message the transaction writes from here on tell of the act `act`.
async fn tells_of(connection: &mut PgConnection, act: Uuid) -> Result<(), EraseError> {
    sqlx::query("SELECT set_config('pix.erasure', $1, true)")
        .bind(act.to_string())
        .execute(connection)
        .await?;
    Ok(())
}

/// Takes all that `reach` says goes out of the store, tells the subscribers and the
/// consumers, and returns the waiting messages it withdrew and the subscriptions it ended.
async fn remove(
    connection: &mut PgConnection,
    store: &Store,
    reach: &Reach,
    context: &Context,
) -> Result<(Vec<Uuid>, Vec<Ended>), EraseError> {
    let records: Vec<Uuid> = reach.goes.records.keys().map(|one| one.uuid()).collect();
    let gone: Vec<Uuid> = reach.goes.persons.iter().map(|one| one.uuid()).collect();
    let touched = reach.touched();
    told::hold(connection).await?;
    let numbers = told::numbers(connection, store, &records).await?;
    let (messages, named) = told::withdraw(connection, store, &touched, &numbers).await?;

    let subjects = Subjects::default();
    let action = write::recorded(connection, ERASE, context, subjects, None).await?;
    let of_them = named.iter().copied().filter(|one| touched.contains(one));
    let mut stay: BTreeSet<Uuid> = of_them.collect();
    for record in reach.goes.records.keys() {
        let left = link::close_link(connection, *record, action).await?;
        stay.extend(left.map(PersonId::uuid));
    }
    let deleted: Vec<Change> = reach.ended.iter().copied().map(Change::Deleted).collect();
    told::tell(connection, store, &deleted, News::Deletion).await?;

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
    let changes = told::standing(connection, &stay).await?;
    told::tell(connection, store, &changes, News::Stays).await?;
    let others = named.difference(&stay).copied().collect();
    let changes = told::standing(connection, &others).await?;
    told::tell(connection, store, &changes, News::Other).await?;

    let ended = told::unasked(connection, &reach.goes.persons, &numbers).await?;
    let erased: Vec<Uuid> = records.iter().chain(&gone).copied().collect();
    let hmacs: Vec<&[u8]> = numbers
        .iter()
        .map(|number| number.hmac.as_slice())
        .collect();
    let named: BTreeSet<String> = sqlx::query_scalar("SELECT * FROM pix.naming($1, $2, $3)")
        .bind(&erased)
        .bind(&hmacs)
        .bind(&keys)
        .fetch_all(&mut *connection)
        .await?
        .into_iter()
        .collect();
    if named.is_empty() {
        Ok((messages, ended))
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

/// Holds that `body` answers for the records of the domain `system` (GDPR Art. 4(7)).
///
/// # Errors
/// Returns [`EraseError::NotAnswered`] when the domain names another body or none.
pub async fn answers(
    connection: &mut PgConnection,
    system: &str,
    body: &str,
) -> Result<(), EraseError> {
    let named: bool = sqlx::query_scalar(
        "SELECT EXISTS (SELECT 1 FROM pix.identifier_domain WHERE system = $1 AND answered_by = $2)",
    )
    .bind(system)
    .bind(body)
    .fetch_one(connection)
    .await?;
    if named {
        Ok(())
    } else {
        Err(EraseError::NotAnswered)
    }
}

/// Locks all that the erasure `asked` for reaches and returns it, when it is what the
/// request states and nothing forbids that it goes.
async fn held(
    connection: &mut PgConnection,
    store: &Store,
    asked: &Erasure,
) -> Result<Reach, EraseError> {
    let number = asked.number.expose();
    reach::numbered(connection, store, (&asked.system, number), asked.record).await?;
    let reach = reach::locked(connection, &asked.system, asked.record).await?;
    answers(connection, &asked.system, &asked.body).await?;
    if reach.goes != asked.goes {
        return Err(EraseError::Stale);
    }
    allowed(connection, &reach, asked.record).await?;
    let pseudonyms = pseudonyms(connection, &reach.goes.persons).await?;
    let domains: BTreeMap<String, String> = pseudonyms
        .into_iter()
        .map(|one| (one.namespace, one.name))
        .collect();
    if !domains.keys().eq(&asked.pseudonym_domains) {
        return Err(EraseError::Pseudonyms(domains.into_values().collect()));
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
