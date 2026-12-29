// SPDX-FileCopyrightText: Cadasto B.V.
// SPDX-License-Identifier: BUSL-1.1

//! `ferropix erasure replay`: does the erasures again that a restored store lacks.
//!
//! The lines of the journal are done in the order of their numbers, each in its own
//! transaction with its audit record, so a replay that is cut off goes on where it
//! stopped. A line names records, so a merge that was made after the backup is not
//! needed, and the person keeps the records it does not name. Nobody who was told of the
//! erasure when it was done is told again.
//!
//! What the journal cannot decide is left to a person in every run, until they answer
//! with `--do` or `--leave`: a record that a source sent again after the restore, a
//! pseudonym nobody said was dealt with, a line past its time. No answer names a
//! patient. No specification governs a replay: our own design (#1353).

use std::collections::{BTreeMap, BTreeSet};

use sqlx::{Connection as _, PgConnection};
use uuid::Uuid;

use crate::audit::{self, Unrecorded, records};
use crate::feed::Context;
use crate::feed::erase::journal::{Content, Journal, JournalError, Line};
use crate::feed::erase::{self, EraseError, News, reach, standing};
use crate::store::record::{Channel, RecordId};
use crate::store::{Store, StoreError};

/// Why the replay stopped.
#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum ReplayError {
    /// No administrator is named.
    #[error("--administrator names nobody")]
    Administrator,
    /// A line is answered twice.
    #[error("line {0} is given with --do and with --leave")]
    Both(u64),
    /// A line is answered that is not owed.
    #[error("the store does not owe line {0}")]
    NotOwed(u64),
    /// The journal cannot be used.
    #[error("the journal of erasures cannot be replayed")]
    Journal(#[from] JournalError),
    /// The store refused.
    #[error("the store refused")]
    Store(#[from] StoreError),
    /// A line could not be done.
    #[error("line {line} could not be done")]
    Erase {
        /// The line.
        line: u64,
        /// Why.
        #[source]
        source: EraseError,
    },
    /// The audit record of a line could not be kept, so nothing of the line was.
    #[error("the audit record of line {line} could not be kept")]
    Audit {
        /// The line.
        line: u64,
        /// Why.
        #[source]
        source: Unrecorded,
    },
}

impl From<sqlx::Error> for ReplayError {
    fn from(error: sqlx::Error) -> Self {
        Self::Store(error.into())
    }
}

/// Who does the erasures again, and what they answered.
#[derive(Debug, Clone)]
pub struct Order {
    /// The administrator, as the command names them.
    administrator: String,
    /// Whether the erasures are kept.
    apply: bool,
    /// The lines to do although something was done since the restore.
    again: BTreeSet<u64>,
    /// The lines whose records stay.
    leave: BTreeSet<u64>,
}

impl Order {
    /// Returns the order of `administrator`, which only looks unless `apply`, with the
    /// lines they answered to do `again` and to `leave`.
    ///
    /// # Errors
    /// Returns [`ReplayError::Administrator`] for a blank administrator and
    /// [`ReplayError::Both`] for a line with both answers.
    pub fn new(
        administrator: &str,
        apply: bool,
        again: BTreeSet<u64>,
        leave: BTreeSet<u64>,
    ) -> Result<Self, ReplayError> {
        let administrator = administrator.trim();
        if administrator.is_empty() {
            return Err(ReplayError::Administrator);
        }
        if let Some(line) = again.intersection(&leave).next() {
            return Err(ReplayError::Both(*line));
        }
        Ok(Self {
            administrator: administrator.to_owned(),
            apply,
            again,
            leave,
        })
    }
}

/// What came of a line.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Came {
    /// The records the store had of it went.
    Erased {
        /// How many records.
        records: usize,
        /// The recipients whose waiting messages went with them.
        waiting: BTreeSet<String>,
    },
    /// The store has none of its records.
    Absent,
    /// The administrator left its records standing.
    Left,
    /// A person has to answer.
    ByHand(String),
}

/// A replay under way.
struct Replay<'a> {
    /// The store.
    store: &'a Store,
    /// The journal.
    journal: &'a Journal,
    /// The FHIR base of the server the command runs beside.
    public_base_url: &'a url::Url,
    /// The order.
    order: &'a Order,
}

/// Does what `store` owes `journal` as `order` says, recorded as the server reached at
/// `public_base_url`, and hands each answer to `say` as it is known. Returns how many
/// lines are owed still.
///
/// # Errors
/// Returns the [`ReplayError`] that stopped the command; what `say` was told before it
/// stands.
pub async fn run(
    store: &Store,
    journal: &Journal,
    public_base_url: &url::Url,
    order: &Order,
    say: &mut (dyn FnMut(String) + Send),
) -> Result<u64, ReplayError> {
    let mut transaction = store.pool().begin().await?;
    let head = standing::read(&mut transaction).await?;
    let owed = match standing::whole(journal, &head).await {
        Ok(()) => head.number..head.number,
        Err(JournalError::Restored { store, journal }) => store..journal,
        Err(error) => return Err(error.into()),
    };
    drop(transaction);
    let answered = order.again.iter().chain(&order.leave);
    for line in answered {
        if *line <= owed.start || *line > owed.end {
            return Err(ReplayError::NotOwed(*line));
        }
    }
    if owed.is_empty() {
        say(String::from(
            "the store holds every erasure of the journal; nothing is owed",
        ));
        return Ok(0);
    }
    let replay = Replay {
        store,
        journal,
        public_base_url,
        order,
    };
    say(String::from("line\twritten\toutcome"));
    if order.apply {
        replay.applied(owed, say).await
    } else {
        replay.looked(owed, say).await
    }
}

impl Replay<'_> {
    /// Says what each line after `owed.start` would do, and keeps nothing of it.
    async fn looked(
        &self,
        owed: std::ops::Range<u64>,
        say: &mut (dyn FnMut(String) + Send),
    ) -> Result<u64, ReplayError> {
        let mut transaction = self.store.pool().begin().await?;
        for number in owed.clone() {
            let (line, content) = self.read(number.saturating_add(1)).await?;
            let came = self.came(&mut transaction, &line, content.as_ref()).await?;
            say(answer(&line, content.as_ref(), &came, false));
        }
        transaction.rollback().await?;
        Ok(owed.end.saturating_sub(owed.start))
    }

    /// Does the lines after `owed.start` in their order, up to the first that a person
    /// has to answer.
    async fn applied(
        &self,
        owed: std::ops::Range<u64>,
        say: &mut (dyn FnMut(String) + Send),
    ) -> Result<u64, ReplayError> {
        for number in owed.clone() {
            let (line, content) = self.read(number.saturating_add(1)).await?;
            let mut transaction = self.store.pool().begin().await?;
            // The lock keeps a second replay out, which would do this line beside it.
            let head = standing::read_for_change(&mut transaction).await?;
            if head.number != number {
                return Err(ReplayError::NotOwed(line.number));
            }
            let came = self.came(&mut transaction, &line, content.as_ref()).await?;
            if matches!(came, Came::ByHand(_)) {
                transaction.rollback().await?;
                say(answer(&line, content.as_ref(), &came, true));
                return Ok(owed.end.saturating_sub(number));
            }
            if let Some(content) = &content {
                let left_by = matches!(came, Came::Left).then_some(&*self.order.administrator);
                erase::recorded(&mut transaction, &content.act, left_by).await?;
            }
            standing::moved(&mut transaction, line.journal, line.number, &line.name).await?;
            let call = records::Call::of_command(&self.order.administrator, self.public_base_url);
            let outcome = if matches!(came, Came::Left) {
                "left"
            } else {
                "replayed"
            };
            let details = [
                ("line", line.number.to_string()),
                ("outcome", outcome.to_owned()),
            ];
            let exchange = records::erasure_journal(&call, &details);
            audit::enlist_for(
                &mut transaction,
                self.store,
                self.public_base_url,
                &[exchange],
            )
            .await
            .map_err(|source| ReplayError::Audit {
                line: line.number,
                source,
            })?;
            transaction.commit().await?;
            say(answer(&line, content.as_ref(), &came, true));
        }
        Ok(0)
    }

    /// Reads line `number` and what it says.
    async fn read(&self, number: u64) -> Result<(Line, Option<Content>), ReplayError> {
        let read = self.journal.work(move |files| {
            let line = files.line(number)?.ok_or(JournalError::Damaged {
                line: number,
                what: "it is missing",
            })?;
            let content = files.content(&line)?;
            Ok((line, content))
        });
        Ok(read.await?)
    }

    /// Does `line`, which says `content`, on `connection` and returns what came of it.
    /// A line that a person has to answer changes nothing.
    async fn came(
        &self,
        connection: &mut PgConnection,
        line: &Line,
        content: Option<&Content>,
    ) -> Result<Came, ReplayError> {
        if self.order.leave.contains(&line.number) {
            return Ok(Came::Left);
        }
        let Some(content) = content else {
            return Ok(Came::ByHand(String::from(
                "its time is over, so it does not say any more what it erased",
            )));
        };
        let mut savepoint = connection.begin().await?;
        let failed = |source| ReplayError::Erase {
            line: line.number,
            source,
        };
        match self.erased(&mut savepoint, line.journal, content).await {
            Ok(came) => {
                savepoint.commit().await?;
                Ok(came)
            }
            Err(error @ EraseError::Feed(_)) => Err(failed(error)),
            Err(by_hand) => {
                savepoint.rollback().await?;
                Ok(Came::ByHand(by_hand.to_string()))
            }
        }
    }

    /// Erases the records of `content` that the store has.
    async fn erased(
        &self,
        connection: &mut PgConnection,
        journal: Uuid,
        content: &Content,
    ) -> Result<Came, EraseError> {
        let again = self.order.again.contains(&content.number);
        let listed: Vec<Uuid> = content.records.keys().copied().collect();
        let present: BTreeMap<Uuid, Option<Uuid>> = sqlx::query_as::<_, (Uuid, Option<Uuid>)>(
            "SELECT id, replaced_by FROM pix.source_record WHERE id = ANY($1) ORDER BY id",
        )
        .bind(&listed)
        .fetch_all(&mut *connection)
        .await?
        .into_iter()
        .collect();
        if present.is_empty() {
            return Ok(Came::Absent);
        }
        if !again && self.changed(connection, content, &present).await? {
            return Err(EraseError::Since);
        }
        let by = Context {
            actor: self.order.administrator.clone(),
            channel: Channel::Fhir,
            request_id: None,
        };
        let mut withdrawn = Vec::new();
        for (record, replaced_by) in &present {
            // A record that was replaced goes with the one that replaced it.
            if replaced_by.is_some_and(|one| present.contains_key(&one)) {
                continue;
            }
            let record = RecordId::from_uuid(*record);
            let reach = reach::locked(connection, &content.act.system, record).await?;
            let mut goes = reach.goes.records.keys();
            if goes.any(|one| !content.records.contains_key(&one.uuid())) {
                return Err(EraseError::Beside);
            }
            erase::allowed(connection, &reach, record).await?;
            let pseudonyms = erase::pseudonyms(connection, &reach.goes.persons).await?;
            let (values, domains): (Vec<String>, BTreeSet<String>) = pseudonyms.into_iter().unzip();
            let settled = self
                .journal
                .pseudonyms(journal, values)
                .is_subset(&content.pseudonyms);
            if !again && !settled {
                return Err(EraseError::Pseudonyms(domains.into_iter().collect()));
            }
            let messages = erase::remove(connection, self.store, &reach, &by, News::Known).await?;
            withdrawn.extend(messages);
        }
        let waiting: Vec<String> = sqlx::query_scalar(
            "SELECT DISTINCT destination FROM pix.outbox WHERE id = ANY($1) ORDER BY destination",
        )
        .bind(&withdrawn)
        .fetch_all(connection)
        .await?;
        Ok(Came::Erased {
            records: present.len(),
            waiting: waiting.into_iter().collect(),
        })
    }

    /// Whether one of `present` has a version that `content` does not know.
    async fn changed(
        &self,
        connection: &mut PgConnection,
        content: &Content,
        present: &BTreeMap<Uuid, Option<Uuid>>,
    ) -> Result<bool, EraseError> {
        let ids: Vec<Uuid> = present.keys().copied().collect();
        let versions = erase::versions(connection, &ids).await?;
        Ok(versions.into_iter().any(|(record, versions)| {
            let known = content.records.get(&record);
            let marks = self.journal.versions(record, versions);
            !known.is_some_and(|known| known.starts_with(&marks))
        }))
    }
}

/// The line that says what came of `line`.
fn answer(line: &Line, content: Option<&Content>, came: &Came, apply: bool) -> String {
    let outcome = match came {
        Came::Erased { records, waiting } => {
            let done = if apply { "erased" } else { "would be erased" };
            let mut said = format!("{done}: {records} record(s)");
            if !waiting.is_empty() {
                let waiting: Vec<&str> = waiting.iter().map(String::as_str).collect();
                said.push_str("; tell yourself, their messages waited: ");
                said.push_str(&waiting.join(", "));
            }
            said
        }
        Came::Absent => String::from("nothing to do: the store has none of its records"),
        Came::Left if apply => String::from("left: its records stay"),
        Came::Left => String::from("would be left: its records stay"),
        Came::ByHand(why) => {
            let number = content.map_or("not known", |content| content.act.case_number.as_str());
            format!("by hand: {why} (case {number})")
        }
    };
    format!("{}\t{}\t{outcome}", line.number, line.at)
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;

    use super::{Order, ReplayError};

    #[test]
    fn an_order_names_who_gives_it_and_answers_a_line_once() {
        let blank = Order::new("  ", true, BTreeSet::new(), BTreeSet::new());
        assert!(matches!(blank, Err(ReplayError::Administrator)));
        let both = Order::new("a", true, BTreeSet::from([2, 3]), BTreeSet::from([1, 3]));
        assert!(matches!(both, Err(ReplayError::Both(3))));
    }
}
