// SPDX-FileCopyrightText: Cadasto B.V.
// SPDX-License-Identifier: BUSL-1.1

//! `ferropix erasure replay`: does the erasures again that a restored store lacks.
//!
//! The lines of the journal are done in the order of their numbers, each in its own
//! transaction with its audit record, so a replay that is cut off goes on where it
//! stopped. A line names records, so a merge that was made after the backup is not
//! needed, and the person keeps the records it does not name. Every subscriber and consumer
//! is told again (GDPR Art. 19): one that was off at the erasure lost its message with the
//! restore, and a second one does no harm.
//!
//! What the journal cannot decide is left to a person in every run, until they answer
//! with `--do` or `--leave`: a record that a source sent again after the restore, a
//! pseudonym nobody said was dealt with, a line past its time or damaged. No answer names a
//! patient.
//!
//! An erased number that was accepted for another person is not taken again while a record
//! has it. When a line erased that record, `--do` on the line of the acceptance erases it
//! now. When none did, it is the new person's own, and `--leave` says so. No specification governs a replay: our own design (#1353).

use std::collections::{BTreeMap, BTreeSet};

use ferropix_operator_api::pseudonym::MAX_REASON;
use sqlx::{Connection as _, PgConnection};
use uuid::Uuid;

use crate::audit::{self, Unrecorded, records};
use crate::feed::Context;
use crate::feed::erase::accept::Whom;
use crate::feed::erase::journal::{Acceptance, Content, Files, Journal, JournalError, Line, Says};
use crate::feed::erase::{self, EraseError, Told, accept, reach, standing, told, trace};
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
    /// A line that the command can do is given with `--leave`.
    #[error("line {0} is not `by hand`, and --leave is for those alone")]
    NotByHand(u64),
    /// An acceptance is given with `--leave`.
    #[error(
        "line {0} gives a number to another person and cannot be left while an erased record has it: answer it with --do"
    )]
    NotLeft(u64),
    /// An acceptance is given with `--do` while no line erased the record that has the number.
    #[error(
        "line {0} erases nothing: no line of the journal erased the record that has its number, so answer it with --leave when the record is the new person's"
    )]
    NotDone(u64),
    /// `--leave` has no reason, or a reason has no `--leave`.
    #[error("--leave goes with --reason, which says why in at most 500 characters")]
    Reason,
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

/// Why an acceptance waits while a record that was erased has the number.
const STANDS: &str = "the erased record has the number still, which another person has now";

/// Why an acceptance waits while a record that no line erased has the number.
const THEIRS: &str = "a record has the number that no line erased: answer this line with --leave when it is the new person's own";

/// Why an acceptance waits for a person.
const ANOTHER_KEY: &str = "the trace of its number is of another key, so nobody can say from here whether a record that was left standing has the number: look for it, and answer with --leave when none has";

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
    /// Why they stay.
    reason: Option<String>,
}

impl Order {
    /// Returns the order of `administrator`, which only looks unless `apply`, with the
    /// lines they answered to do `again` and to `leave`, for `reason`.
    ///
    /// # Errors
    /// Returns [`ReplayError::Administrator`] for a blank administrator,
    /// [`ReplayError::Both`] for a line with both answers, and [`ReplayError::Reason`]
    /// when lines are left without a reason or a reason leaves none.
    pub fn new(
        administrator: &str,
        apply: bool,
        again: BTreeSet<u64>,
        leave: BTreeSet<u64>,
        reason: Option<&str>,
    ) -> Result<Self, ReplayError> {
        let administrator = administrator.trim();
        if administrator.is_empty() {
            return Err(ReplayError::Administrator);
        }
        if let Some(line) = again.intersection(&leave).next() {
            return Err(ReplayError::Both(*line));
        }
        let reason = reason.map(str::trim);
        let says = |reason: &str| !reason.is_empty() && reason.chars().count() <= MAX_REASON;
        if leave.is_empty() != reason.is_none() || !reason.is_none_or(says) {
            return Err(ReplayError::Reason);
        }
        Ok(Self {
            administrator: administrator.to_owned(),
            apply,
            again,
            leave,
            reason: reason.map(str::to_owned),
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
        /// Whom it concerned.
        told: Told,
    },
    /// The store has none of its records.
    Absent,
    /// The number it names is taken again, once the record that a line erased was erased
    /// from the store too: how many records went, and whom it concerned.
    Accepted(Option<(usize, Told)>),
    /// The administrator left its records standing.
    Left,
    /// A person has to answer.
    ByHand(String),
    /// The record that the line of this number erased has the number that is given to another
    /// person.
    Standing(u64),
}

/// A line the store owes.
struct Owed {
    /// The line.
    line: Line,
    /// What it says, or why it says nothing.
    says: Result<Says, String>,
}

/// A replay under way.
struct Replay<'a> {
    /// The store.
    store: &'a Store,
    /// The journal.
    journal: &'a Journal,
    /// The id of it.
    kept: Uuid,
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
    standing::own(&mut transaction, journal, &head).await?;
    let next = head.number.saturating_add(1);
    let (until, newest) = match standing::whole(journal, &head).await {
        Ok(newest) => (head.number, Some(newest)),
        Err(JournalError::Restored { journal, .. }) => (journal, None),
        // The next line may be an erasure, and only a person can say that it is none.
        Err(JournalError::Damaged { line, .. }) if line == next => (line, None),
        Err(error) => return Err(error.into()),
    };
    let owed = head.number..until;
    // Under another key no line opens, and none of them may be put aside for that.
    let begun = journal.work(Files::begun).await?;
    let kept = begun.ok_or(JournalError::Behind(0))?.journal;
    if head.journal.is_some_and(|known| known != kept) {
        return Err(JournalError::Another(0).into());
    }
    drop(transaction);
    let answered = order.again.iter().chain(&order.leave);
    for line in answered {
        if *line <= owed.start || *line > owed.end {
            return Err(ReplayError::NotOwed(*line));
        }
    }
    if let Some(newest) = newest {
        say(format!(
            "the store holds every erasure of the journal up to line {}, written {}; nothing is owed",
            newest.number, newest.at
        ));
        return Ok(0);
    }
    let replay = Replay {
        store,
        journal,
        kept,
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
            let owed = self.read(number.saturating_add(1)).await?;
            let came = self.came(&mut transaction, &owed).await?;
            say(answer(&owed, &came, false));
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
            let one = self.read(number.saturating_add(1)).await?;
            let line = &one.line;
            let mut transaction = self.store.pool().begin().await?;
            // The lock keeps a second replay out, which would do this line beside it.
            let head = standing::read_for_change(&mut transaction).await?;
            if head.number != number {
                return Err(ReplayError::NotOwed(line.number));
            }
            let came = self.came(&mut transaction, &one).await?;
            if matches!(came, Came::ByHand(_) | Came::Standing(_)) {
                transaction.rollback().await?;
                say(answer(&one, &came, true));
                return Ok(owed.end.saturating_sub(number));
            }
            if let Ok(Says::Erasure(content)) = &one.says {
                let left_by = matches!(came, Came::Left).then_some(&*self.order.administrator);
                erase::recorded(&mut transaction, &content.act, left_by).await?;
                // Also of a record the store never had, or that stays: its source sends on.
                let system = &content.act.system;
                let traces = self.journal.traces();
                if !trace::keep(&mut transaction, system, &content.numbers, traces).await? {
                    say(format!(
                        "line {}: its numbers are of another key and are refused no more",
                        line.number
                    ));
                }
            }
            standing::moved(&mut transaction, line.journal, line.number, &line.name).await?;
            let call = records::Call::of_command(&self.order.administrator, self.public_base_url);
            let mut details = vec![("line", line.number.to_string())];
            if matches!(came, Came::Left) {
                details.push(("outcome", String::from("left")));
                details.extend(self.order.reason.clone().map(|why| ("reason", why)));
            } else if let Came::Accepted(erased) = &came {
                details.push(("outcome", String::from("accepted")));
                let records = erased.iter().map(|(records, _)| records.to_string());
                details.extend(records.map(|records| ("erased", records)));
            } else {
                details.push(("outcome", String::from("replayed")));
            }
            let mut exchanges = vec![records::erasure_journal(&call, &details)];
            if let Came::Erased { told, .. } | Came::Accepted(Some((_, told))) = &came {
                exchanges.extend(told.records(&call));
            }
            audit::enlist_for(
                &mut transaction,
                self.store,
                self.public_base_url,
                &exchanges,
            )
            .await
            .map_err(|source| ReplayError::Audit {
                line: line.number,
                source,
            })?;
            transaction.commit().await?;
            say(answer(&one, &came, true));
        }
        Ok(0)
    }

    /// Reads line `number`. One that is damaged and that the order leaves gets an empty
    /// line in its place, so that the lines after it can be done.
    async fn read(&self, number: u64) -> Result<Owed, ReplayError> {
        let kept = self.kept;
        let leaves = self.order.apply && self.order.leave.contains(&number);
        let read = self
            .journal
            .work(move |files| match files.of(kept, number) {
                Ok((line, content)) => Ok(Owed {
                    line,
                    says: content.ok_or_else(|| {
                        String::from("its time is over, so it does not say any more what it erased")
                    }),
                }),
                Err(damaged @ (JournalError::Damaged { .. } | JournalError::Another(_))) => {
                    let mut line = if leaves {
                        files.put_aside(kept, number)?
                    } else {
                        files.empty(kept, number, Uuid::nil())
                    };
                    line.at = String::from("not known");
                    Ok(Owed {
                        line,
                        says: Err(damaged.to_string()),
                    })
                }
                Err(error) => Err(error),
            });
        Ok(read.await?)
    }

    /// Does the line `owed` on `connection` and returns what came of it. A line that a
    /// person has to answer changes nothing.
    async fn came(&self, connection: &mut PgConnection, owed: &Owed) -> Result<Came, ReplayError> {
        let number = owed.line.number;
        let came = match &owed.says {
            Ok(Says::Erasure(content)) => {
                let again = self.order.again.contains(&number);
                self.tried(connection, content, again).await?
            }
            Ok(Says::Acceptance(taken)) => self.accepted(connection, taken).await?,
            Err(why) => Came::ByHand(why.clone()),
        };
        match came {
            came if !self.order.leave.contains(&number) => Ok(came),
            Came::Standing(_) => Err(ReplayError::NotLeft(number)),
            Came::ByHand(_) => {
                if let Ok(Says::Acceptance(taken)) = &owed.says {
                    accept::lifted(connection, &taken.trace)
                        .await
                        .map_err(|source| ReplayError::Erase {
                            line: number,
                            source,
                        })?;
                }
                Ok(Came::Left)
            }
            _ => Err(ReplayError::NotByHand(number)),
        }
    }

    /// Takes the number of `taken` again. While a record that was left standing has it, it
    /// is not given to another person: their messages would be written over the record.
    /// A trace of another key compares with nothing, so a person looks.
    async fn accepted(
        &self,
        connection: &mut PgConnection,
        taken: &Acceptance,
    ) -> Result<Came, ReplayError> {
        let refused = |source| ReplayError::Erase {
            line: taken.number,
            source,
        };
        if taken.whom == Whom::Another.as_str() && taken.key != self.journal.traces().key() {
            return Ok(Came::ByHand(String::from(ANOTHER_KEY)));
        }
        let traces = self.journal.traces();
        let standing = accept::stands(connection, self.store, traces, taken).await;
        let mut erased = None;
        if let Some(record) = standing.map_err(refused)? {
            let again = self.order.again.contains(&taken.number);
            let Some(content) = self.erasure_of(record, taken.number).await? else {
                if again {
                    return Err(ReplayError::NotDone(taken.number));
                }
                return Ok(Came::ByHand(String::from(THEIRS)));
            };
            if !again {
                return Ok(Came::Standing(content.number));
            }
            match self.tried(connection, &content, true).await? {
                Came::Erased { records, told } => erased = Some((records, told)),
                by_hand => return Ok(by_hand),
            }
        }
        let lifted = accept::lifted(connection, &taken.trace).await;
        lifted.map_err(refused)?;
        Ok(Came::Accepted(erased))
    }

    /// Returns what the line before line `before` says that erased `record`, if one did.
    async fn erasure_of(&self, record: Uuid, before: u64) -> Result<Option<Content>, ReplayError> {
        let kept = self.kept;
        let found = self.journal.work(move |files| {
            for number in 1..before {
                match files.of(kept, number) {
                    Ok((_, Some(Says::Erasure(content))))
                        if content.records.contains_key(&record) =>
                    {
                        return Ok(Some(content));
                    }
                    // A line that is damaged or past its time names nobody any more.
                    Ok(_) | Err(JournalError::Damaged { .. } | JournalError::Another(_)) => {}
                    Err(error) => return Err(error),
                }
            }
            Ok(None)
        });
        Ok(found.await?)
    }

    /// Erases what `content` says on `connection`, or says why a person has to answer, who
    /// did when `again`.
    async fn tried(
        &self,
        connection: &mut PgConnection,
        content: &Content,
        again: bool,
    ) -> Result<Came, ReplayError> {
        let mut savepoint = connection.begin().await?;
        match self.erased(&mut savepoint, content, again).await {
            Ok(came) => {
                savepoint.commit().await?;
                Ok(came)
            }
            Err(source @ EraseError::Feed(_)) => Err(ReplayError::Erase {
                line: content.number,
                source,
            }),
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
        content: &Content,
        again: bool,
    ) -> Result<Came, EraseError> {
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
            zone: None,
        };
        erase::tells_of(connection, content.act.id).await?;
        let (mut withdrawn, mut ended) = (Vec::new(), Vec::new());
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
            let (values, domains): (Vec<String>, BTreeSet<String>) = pseudonyms
                .into_iter()
                .map(|one| (one.value, one.name))
                .unzip();
            let settled = self
                .journal
                .pseudonyms(self.kept, values)
                .is_subset(&content.pseudonyms);
            if !again && !settled {
                return Err(EraseError::Pseudonyms(domains.into_iter().collect()));
            }
            let gone = erase::remove(connection, self.store, &reach, &by).await?;
            withdrawn.extend(gone.0);
            ended.extend(gone.1);
        }
        let act = content.act.id;
        let recipients = told::recipients(connection, self.store, act, &withdrawn, &ended).await?;
        Ok(Came::Erased {
            records: present.len(),
            told: Told { recipients, ended },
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

/// What is said of `records` that went, and of those `told` names.
fn erased(records: usize, told: &Told, apply: bool) -> String {
    let done = if apply { "erased" } else { "would be erased" };
    let mut said = format!("{done}: {records} record(s)");
    let recipients = &told.recipients;
    for (what, whom) in [
        ("; a message waits for: ", &recipients.waiting),
        ("; tell yourself: ", &recipients.untold),
    ] {
        if !whom.is_empty() {
            let whom: Vec<&str> = whom.iter().map(String::as_str).collect();
            said.push_str(what);
            said.push_str(&whom.join(", "));
        }
    }
    said
}

/// The line that says what came of `owed`, with the case number for the recipients the
/// administrator tells and for the ones they look up.
fn answer(owed: &Owed, came: &Came, apply: bool) -> String {
    let outcome = match came {
        Came::Erased { records, told } => erased(*records, told, apply),
        Came::Absent => String::from(
            "nothing to do: the store has none of its records, so nobody can be told from here",
        ),
        Came::Accepted(None) => String::from("the erased number it names is taken again"),
        Came::Accepted(Some((records, told))) => format!(
            "the erased number it names is taken again; {}",
            erased(*records, told, apply)
        ),
        Came::Left if matches!(owed.says, Ok(Says::Acceptance(_))) => {
            String::from("left: the number it names is taken again, and no record is erased")
        }
        Came::Left if apply => String::from("left: its records stay"),
        Came::Left => String::from("would be left: its records stay"),
        Came::ByHand(why) => format!("by hand: {why}"),
        Came::Standing(line) if apply => format!(
            "by hand: {STANDS}: answer this line with --do, which erases what line {line} erased"
        ),
        Came::Standing(line) => format!(
            "by hand: {STANDS}: answer line {line} with --do, or this line when that one was left"
        ),
    };
    let asked = match &owed.says {
        Ok(Says::Erasure(content)) => format!("case {}", content.act.case_number),
        Ok(Says::Acceptance(taken)) => format!("for {}", taken.whom),
        Err(_) => String::from("case not known"),
    };
    let Line { number, at, .. } = &owed.line;
    format!("{number}\t{at}\t{outcome} ({asked})")
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;

    use super::{Order, ReplayError};

    #[test]
    fn an_order_names_who_gives_it_and_answers_a_line_once() {
        let blank = Order::new("  ", true, BTreeSet::new(), BTreeSet::new(), None);
        assert!(matches!(blank, Err(ReplayError::Administrator)));
        let both = Order::new(
            "a",
            true,
            BTreeSet::from([2, 3]),
            BTreeSet::from([1, 3]),
            Some("a hold"),
        );
        assert!(matches!(both, Err(ReplayError::Both(3))));
    }

    #[test]
    fn a_line_is_left_for_a_reason() {
        let left = |lines: &[u64], reason| {
            let leave = lines.iter().copied().collect();
            Order::new("a", true, BTreeSet::new(), leave, reason)
        };
        assert!(left(&[1], Some("a legal claim")).is_ok());
        for (lines, reason) in [(&[1][..], None), (&[1], Some(" ")), (&[], Some("why"))] {
            assert!(
                matches!(left(lines, reason), Err(ReplayError::Reason)),
                "{lines:?} for {reason:?}"
            );
        }
    }
}
