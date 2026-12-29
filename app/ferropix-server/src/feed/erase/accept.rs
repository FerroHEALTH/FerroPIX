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
use crate::feed::erase::EraseError;
use crate::feed::erase::entry::Entry;
use crate::feed::erase::journal::{Acceptance, Journal, Says};
use crate::store::Store;
use crate::store::identifier::Rule;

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
/// Returns [`EraseError::NotRefused`] when the store refuses no such number, and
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
    let says = Acceptance {
        number: entry.number,
        id,
        at,
        actor: context.actor.clone(),
        whom: whom.as_str().to_owned(),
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
