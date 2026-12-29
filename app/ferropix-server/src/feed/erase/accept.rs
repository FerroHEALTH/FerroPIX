// SPDX-FileCopyrightText: Cadasto B.V.
// SPDX-License-Identifier: BUSL-1.1

//! The acceptance of an erased number, which a source may send again from then on (#1352).
//!
//! A hospital gives a number to somebody else, or the same patient comes back. A steward or
//! an administrator says which of the two it is and why. The acceptance has its own line in
//! the journal of erasures, since a replay would else write the trace of the number back and
//! the messages of the new person would be refused. A pseudonym is never accepted: its value
//! is random and nobody else has it. No specification governs it: our own design.

use sqlx::PgConnection;
use uuid::Uuid;

use crate::feed::Context;
use crate::feed::erase::entry::Entry;
use crate::feed::erase::journal::{Acceptance, Journal, Says};
use crate::feed::erase::trace::Traces;
use crate::feed::erase::{EraseError, told};
use crate::store::Store;
use crate::store::identifier::Rule;
use crate::store::seal::IdentifierValue;

/// Whom an erased number is accepted for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Whom {
    /// The number was given to another person.
    Another,
    /// The same patient is registered again.
    Same,
}

impl Whom {
    /// Returns the word the journal and the audit record have for it.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Another => "another-person",
            Self::Same => "same-patient",
        }
    }
}

/// An acceptance that is done in the store and not committed.
#[must_use = "an acceptance that is dropped accepts nothing"]
pub struct Accepting {
    /// The transaction with its line.
    entry: Entry,
    /// What the line says.
    says: Acceptance,
}

impl std::fmt::Debug for Accepting {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Accepting")
            .field("line", &self.entry.number)
            .finish_non_exhaustive()
    }
}

/// Has `store` take the number `value` of the domain `system` again, for `whom`, and
/// returns it uncommitted for the caller to audit and commit.
///
/// The number is read as a feed of the domain reads it.
///
/// # Errors
/// Returns [`EraseError::NotRefused`] when the store refuses no such number,
/// [`EraseError::Standing`] when it is for another person and a record has it, and
/// [`EraseError::Journal`] when the journal cannot take the line. Nothing is accepted then.
pub async fn accept(
    store: &Store,
    journal: &Journal,
    (system, value): (&str, &str),
    whom: Whom,
    context: &Context,
) -> Result<Accepting, EraseError> {
    let value = Rule::of(system)
        .normalise(value)
        .map_err(|_no_number| EraseError::NotRefused)?;
    let trace = journal.traces().text(system, &value)?;
    let mut transaction = store.pool().begin().await?;
    let (id, at): (Uuid, i64) =
        sqlx::query_as("SELECT uuidv7(), (extract(epoch FROM now()) * 1000000)::bigint")
            .fetch_one(&mut *transaction)
            .await?;
    let mut entry = Entry::next(transaction, journal, id).await?;
    if !lifted(&mut entry.transaction, &trace).await? {
        return Err(EraseError::NotRefused);
    }
    if whom == Whom::Another && has(&mut entry.transaction, store, system, &value).await? {
        return Err(EraseError::Standing);
    }
    let says = Acceptance {
        number: entry.number,
        id,
        at,
        actor: context.actor.clone(),
        whom: whom.as_str().to_owned(),
        system: system.to_owned(),
        key: journal.traces().key(),
        trace,
    };
    Ok(Accepting { entry, says })
}

impl Accepting {
    /// The number of its line.
    #[must_use]
    pub const fn line(&self) -> u64 {
        self.entry.number
    }

    /// The connection of the acceptance, for its action and its audit record.
    pub fn connection(&mut self) -> &mut PgConnection {
        &mut self.entry.transaction
    }

    /// Commits the acceptance with its line, and returns whether the line is safe.
    ///
    /// # Errors
    /// As an erasure's: [`EraseError::Journal`] and [`EraseError::Feed`] when nothing is
    /// accepted, [`EraseError::Unknown`] when nobody knows.
    pub async fn commit(self) -> Result<bool, EraseError> {
        self.entry.commit(Says::Acceptance(self.says)).await
    }
}

/// Takes the trace `trace` of a number, as base64, out of the store, and returns whether
/// it was there.
pub(super) async fn lifted(connection: &mut PgConnection, trace: &str) -> Result<bool, EraseError> {
    let gone = sqlx::query(
        "DELETE FROM pix.erased_number WHERE trace = decode($1, 'base64') AND NOT lasting",
    )
    .bind(trace)
    .execute(connection)
    .await?;
    Ok(gone.rows_affected() > 0)
}

/// Whether a record of the domain `system` has the number `value`: one that an erasure
/// left standing after a restore, which the next message would be written over.
async fn has(
    connection: &mut PgConnection,
    store: &Store,
    system: &str,
    value: &IdentifierValue,
) -> Result<bool, EraseError> {
    let domain: Option<Uuid> =
        sqlx::query_scalar("SELECT id FROM pix.identifier_domain WHERE system = $1")
            .bind(system)
            .fetch_optional(&mut *connection)
            .await?;
    let Some(domain) = domain else {
        return Ok(false);
    };
    let has = sqlx::query_scalar(
        "SELECT EXISTS (SELECT 1 FROM pix.source_record
                        WHERE domain_id = $1 AND identifier_hmac = $2)",
    )
    .bind(domain)
    .bind(store.sealer().hmac(domain, value).as_slice())
    .fetch_one(connection)
    .await?;
    Ok(has)
}

/// How many records [`stands`] reads at a time.
const BATCH: i64 = 10_000;

/// Returns the record of the domain that has the number `taken` gives to another person.
///
/// The line does not say the number, so each record of the domain is read and its trace
/// compared. A replay does that once for each acceptance.
pub(super) async fn stands(
    connection: &mut PgConnection,
    store: &Store,
    traces: &Traces,
    taken: &Acceptance,
) -> Result<Option<Uuid>, EraseError> {
    type Row = (Uuid, Uuid, Option<Vec<u8>>, Option<String>);
    if taken.whom != Whom::Another.as_str() {
        return Ok(None);
    }
    let mut after = Uuid::nil();
    loop {
        let rows: Vec<Row> = sqlx::query_as(
            "SELECT r.id, r.domain_id, r.identifier_sealed, r.identifier_value
             FROM pix.source_record r JOIN pix.identifier_domain d ON d.id = r.domain_id
             WHERE d.system = $1 AND r.id > $2 ORDER BY r.id LIMIT $3",
        )
        .bind(&taken.system)
        .bind(after)
        .bind(BATCH)
        .fetch_all(&mut *connection)
        .await?;
        let Some((last, ..)) = rows.last() else {
            return Ok(None);
        };
        after = *last;
        for (record, domain, sealed, plain) in rows {
            let value = told::opened(store, domain, sealed, plain)?;
            if traces.text(&taken.system, &value)? == taken.trace {
                return Ok(Some(record));
            }
        }
    }
}
