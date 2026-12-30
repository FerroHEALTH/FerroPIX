// SPDX-FileCopyrightText: Cadasto B.V.
// SPDX-License-Identifier: BUSL-1.1

//! The next line of the journal of erasures, which a transaction takes and commits with.
//!
//! The line is on the disk before the commit and gets its number after it, so a store
//! never holds what the journal lacks. No specification governs it: our own design (#1353).

use sqlx::{Postgres, Transaction};
use uuid::Uuid;

use crate::feed::erase::journal::{Journal, JournalError, Says};
use crate::feed::erase::{EraseError, standing};

/// A transaction that holds the next line of the journal, which is not written yet.
pub(super) struct Entry {
    /// The transaction.
    pub transaction: Transaction<'static, Postgres>,
    /// The id of the journal.
    pub of: Uuid,
    /// The number of the line.
    pub number: u64,
    /// The journal.
    journal: Journal,
    /// The name of the line.
    name: String,
}

impl Entry {
    /// Takes the next line of `journal` for the act `act` in `transaction`.
    ///
    /// The store and the journal move on together from here, so the journal's row stays
    /// locked until [`Entry::commit`].
    ///
    /// # Errors
    /// Returns [`EraseError::Journal`] when the journal and the store do not hold the same
    /// acts, and [`EraseError::Feed`] when the store refuses a statement.
    pub(super) async fn next(
        mut transaction: Transaction<'static, Postgres>,
        journal: &Journal,
        act: Uuid,
    ) -> Result<Self, EraseError> {
        let head = standing::take(&mut transaction, journal).await?;
        let of = head.journal.ok_or(JournalError::NotBegun)?;
        let number = head.number.saturating_add(1);
        let name = journal.work(move |files| Ok(files.name(of, act))).await?;
        standing::moved(&mut transaction, of, number, &name).await?;
        Ok(Self {
            transaction,
            of,
            number,
            journal: journal.clone(),
            name,
        })
    }

    /// Commits the transaction with its line, which says `says`, and returns whether the
    /// line is safe.
    ///
    /// A line without its number is not safe: the next look at the journal gives it one
    /// ([`standing`]), and a store that is restored before that look takes the act for one
    /// that was never done.
    ///
    /// # Errors
    /// Returns [`EraseError::Journal`] when the line cannot be written and
    /// [`EraseError::Feed`] when the store refuses the commit: nothing is done then.
    /// Returns [`EraseError::Unknown`] when the connection broke during the commit.
    pub(super) async fn commit(self, says: Says) -> Result<bool, EraseError> {
        let (of, number) = (self.of, self.number);
        self.journal
            .work(move |files| files.write_pending(of, &says))
            .await?;
        match self.transaction.commit().await {
            Ok(()) => {}
            Err(refused @ sqlx::Error::Database(_)) => return Err(refused.into()),
            Err(broken) => return Err(EraseError::Unknown(broken)),
        }
        for last in [false, true] {
            let name = self.name.clone();
            let confirmed = self.journal.work(move |files| files.confirm(number, &name));
            match confirmed.await {
                Ok(()) => return Ok(true),
                Err(error) if last => {
                    let error = ferrohealth_server::run::chain(&error);
                    tracing::error!(line = number, error = %error, "an act is done and its line in the journal of erasures is not safe yet: restore nothing until the next look gave it its number");
                }
                Err(_tried_again) => {}
            }
        }
        Ok(false)
    }
}
