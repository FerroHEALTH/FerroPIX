// SPDX-FileCopyrightText: Cadasto B.V.
// SPDX-License-Identifier: BUSL-1.1

//! What a journal says of a store: whether both hold the same acts, and which lines are
//! past their time.
//!
//! Only a line that opens under the key, or whose time is over, says that a store lacks an
//! erasure. A file that is no line of the journal is damage: the store beside it is not
//! known to be restored. No specification governs it: our own design (#1353).

use std::fs;

use uuid::Uuid;

use crate::feed::erase::journal::{Content, Files, Head, JournalError, Line, Newest, at, or_gone};

/// A journal that holds what its store does.
pub(in crate::feed::erase) struct Compared {
    /// Its newest line.
    pub newest: Newest,
    /// The files of the lines whose erasures were asked for and not done.
    pub undone: Vec<String>,
}

/// What a look at the old lines of a journal did and found.
#[derive(Debug, Default, PartialEq, Eq)]
pub(in crate::feed::erase) struct Lapsed {
    /// How many lines lost what they said.
    pub lines: usize,
    /// The lines that are missing or do not read; of a gap its first.
    pub damaged: Vec<u64>,
}

impl Files {
    /// Holds the journal against `head`, the store's row, which the caller has locked.
    ///
    /// A line the store holds and that waits for its number gets it: the server ended
    /// between the two. One that the store does not hold was not done, and
    /// [`Files::forget`] takes it away.
    pub(in crate::feed::erase) fn against(&self, head: &Head) -> Result<Compared, JournalError> {
        let mut last = None;
        if let Some(name) = &head.name {
            self.confirm(head.number, name)?;
            let line = self
                .line(head.number)?
                .ok_or(JournalError::Behind(head.number))?;
            if Some(line.journal) != head.journal || line.name != *name {
                return Err(JournalError::Another(head.number));
            }
            // Another key is found here, and not at the replay that needs the right one.
            self.content(&line)?;
            last = Some(line);
        }
        self.nothing_after(head)?;
        let journal = head.journal.ok_or(JournalError::NotBegun)?;
        let begun = self.begun()?.ok_or(JournalError::Behind(0))?;
        if begun.journal != journal {
            return Err(JournalError::Another(0));
        }
        let mut undone = self.names()?;
        undone.retain(|name| name.ends_with(".pending"));
        let last = last.unwrap_or(begun);
        Ok(Compared {
            newest: Newest {
                number: last.number,
                at: last.at,
            },
            undone: undone.into_iter().collect(),
        })
    }

    /// Holds that no line comes after those of `head`.
    fn nothing_after(&self, head: &Head) -> Result<(), JournalError> {
        let later = self.numbers()?.split_off(&head.number.saturating_add(1));
        if later.is_empty() {
            return Ok(());
        }
        let journal = match head.journal {
            Some(journal) => journal,
            None => self.begun()?.ok_or(JournalError::Behind(0))?.journal,
        };
        let mut newest: Option<u64> = None;
        let mut strange = None;
        for number in later {
            match self.of(journal, number) {
                Ok(_) => newest = Some(number),
                // Damage right after a line that reads is that of the next erasure.
                Err(JournalError::Damaged { .. })
                    if newest.is_some_and(|line| line.checked_add(1) == Some(number)) =>
                {
                    newest = Some(number);
                }
                Err(error @ (JournalError::Damaged { .. } | JournalError::Another(_))) => {
                    strange = strange.or(Some(error));
                }
                Err(error) => return Err(error),
            }
        }
        match (newest, strange) {
            (Some(journal), _) => Err(JournalError::Restored {
                store: head.number,
                journal,
            }),
            (None, Some(strange)) => Err(strange),
            (None, None) => Ok(()),
        }
    }

    /// Reads line `number`, which has to be one of `journal`, and what it says.
    pub(in crate::feed::erase) fn of(
        &self,
        journal: Uuid,
        number: u64,
    ) -> Result<(Line, Option<Content>), JournalError> {
        let line = self.line(number)?.ok_or(JournalError::Damaged {
            line: number,
            what: "it is missing",
        })?;
        if line.journal != journal {
            return Err(JournalError::Another(number));
        }
        let content = self.content(&line)?;
        Ok((line, content))
    }

    /// Takes the files `undone` of [`Files::against`] away.
    ///
    /// Each is named for its act, so one that is called late takes no other line.
    pub(in crate::feed::erase) fn forget(&self, undone: &[String]) -> Result<(), JournalError> {
        for name in undone {
            let path = self.dir.join(name);
            or_gone(fs::remove_file(&path)).map_err(at(&path))?;
        }
        Ok(())
    }

    /// Takes away what each line says that is older than the site keeps it, as of `now`,
    /// and opens the others, so that damage is known while a whole copy is still there.
    pub(in crate::feed::erase) fn lapse(
        &self,
        now: jiff::Timestamp,
    ) -> Result<Lapsed, JournalError> {
        let mut found = Lapsed::default();
        let mut expected = 0_u64;
        for number in self.numbers()? {
            if number > expected {
                found.damaged.push(expected);
            }
            expected = number.saturating_add(1);
            match self.aged(number, now) {
                Ok(true) => found.lines = found.lines.saturating_add(1),
                Ok(false) => {}
                Err(JournalError::Damaged { line, .. }) => found.damaged.push(line),
                Err(error) => return Err(error),
            }
        }
        Ok(found)
    }

    /// Empties line `number` when its time is over as of `now`, and says whether it did.
    fn aged(&self, number: u64, now: jiff::Timestamp) -> Result<bool, JournalError> {
        let damaged = |what| JournalError::Damaged { line: number, what };
        let line = self.line(number)?.ok_or(damaged("it is missing"))?;
        if line.sealed.is_none() {
            return Ok(false);
        }
        let written: jiff::Timestamp = line
            .at
            .parse()
            .map_err(|_quotes_it| damaged("its instant does not read"))?;
        let age = now.as_second().saturating_sub(written.as_second());
        if age <= i64::try_from(self.keep.as_secs()).unwrap_or(i64::MAX) {
            self.content(&line)?;
            return Ok(false);
        }
        self.replace(&Line {
            sealed: None,
            ..line
        })?;
        Ok(true)
    }
}
