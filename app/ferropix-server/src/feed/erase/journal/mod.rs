// SPDX-FileCopyrightText: Cadasto B.V.
// SPDX-License-Identifier: BUSL-1.1

//! The files of the journal of erasures.
//!
//! Line `n` is one file. Its open part says which journal it is of, its number, when
//! it was written, and a name that is an HMAC of the act, so whoever has the files
//! alone learns how many erasures there were and when. What was erased is sealed under
//! the key of the site, padded so that its size does not tell how much it is.
//!
//! A line is written under a name of its own before the erasure commits, and takes its
//! number once it has. An administrator is answered after that. So a numbered line is
//! an erasure that was done, and one that never got its number was answered to nobody
//! as done. A line past its time keeps its number and loses what it says (GDPR
//! Art. 5(1)(e)).
//!
//! Line 0 is written when the journal begins and erases nothing. A store that keeps a
//! journal asks for it, so an empty directory is never taken for its journal. No
//! specification governs the format: our own design (#1353).

use std::collections::{BTreeMap, BTreeSet};
use std::io;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use serde::{Deserialize, Serialize};
use tokio::sync::Mutex;
use uuid::Uuid;

use crate::config::section::erasure::ErasureSettings;
use crate::feed::erase::trace::{Left, Traces};
use crate::store::seal::{SealError, Sealer};

pub(super) mod compared;
mod files;

/// How long the journal may take before it counts as one that cannot be used.
const PATIENCE: Duration = Duration::from_secs(10);

/// Why the journal cannot be used, or the store not be served beside it.
///
/// No message holds an id, a number of a patient or a case number.
#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum JournalError {
    /// The journal's directory or a file in it cannot be read or written.
    #[error("the journal of erasures cannot be used at {path}")]
    Io {
        /// The directory or the file.
        path: PathBuf,
        /// Why.
        #[source]
        source: io::Error,
    },
    /// The volume does not answer.
    #[error("the journal of erasures does not answer within {} seconds", PATIENCE.as_secs())]
    Hangs,
    /// The task that works on the files failed.
    #[error("the work on the journal of erasures failed")]
    Task(#[source] tokio::task::JoinError),
    /// A line cannot be sealed.
    #[error("a line of the journal of erasures cannot be sealed")]
    Seal(#[source] SealError),
    /// A line is not what its name or its seal says.
    #[error(
        "line {line} of the journal of erasures is damaged, or [erasure] key_file is not the key it was written under: {what}; put a whole copy of the directory back, and move a file away that never was a line of this journal"
    )]
    Damaged {
        /// The number of the line.
        line: u64,
        /// What does not hold.
        what: &'static str,
    },
    /// The store keeps a journal, and the configuration names none.
    #[error(
        "the store keeps a journal of erasures and [erasure] names none: name it again; a copy of the store for a test never names the journal of the original, and ends the keeping with `ferropix erasure new-journal`"
    )]
    NotNamed,
    /// The store holds patients and keeps no journal yet.
    #[error(
        "the store keeps no journal of erasures yet: run `ferropix erasure new-journal` to begin one, unless this store was restored and the journal lies elsewhere"
    )]
    NotBegun,
    /// The journal holds erasures the store does not: it was restored from a backup.
    #[error(
        "this store was restored: it lacks the erasures of the journal after line {store}, up to line {journal}; run `ferropix erasure replay` and read what it owes"
    )]
    Restored {
        /// The last line the store holds.
        store: u64,
        /// The last line of the journal.
        journal: u64,
    },
    /// The journal lacks an erasure the store holds, or line 0, which says that it began.
    #[error(
        "the directory does not hold the whole journal of erasures of this store: line {0} is not there; mount its volume or put the whole directory back, and only when it is lost run `ferropix erasure new-journal`"
    )]
    Behind(u64),
    /// The directory holds the journal of another store or of another history.
    #[error(
        "line {0} of the journal of erasures is not the one this store wrote: the directory is another store's, or holds another history of it"
    )]
    Another(u64),
    /// The directory holds a journal that a store which keeps none did not begin.
    #[error(
        "the journal of erasures in the directory was begun by another store: name a directory of this store's own in [erasure], and begin a journal there"
    )]
    Foreign,
    /// The store refuses numbers by traces of another key.
    #[error(
        "the store refuses erased numbers by traces that [erasure] number_key_file did not make: name the key they were made with; only when it is lost run `ferropix erasure new-journal`, after which those numbers are taken again"
    )]
    NumberKey,
    /// A new journal was asked for in a directory that holds one.
    #[error(
        "the directory holds a journal of erasures: if it is whole, run `ferropix erasure replay`; if it is not, move it away and keep it"
    )]
    NotEmpty,
    /// The store refused a statement.
    #[error("the store refused")]
    Store(#[from] crate::store::StoreError),
}

/// The act of a line, as `pix.erasure` holds it, which names no patient.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Act {
    /// Its id.
    pub id: Uuid,
    /// When, in microseconds since 1970.
    pub at: i64,
    /// The administrator.
    pub actor: String,
    /// The system of the Source's domain.
    pub system: String,
    /// The point of GDPR Art. 17(1).
    pub ground: String,
    /// The case number.
    pub case_number: String,
    /// How many records went.
    pub records: i32,
    /// How many persons went.
    pub persons: i32,
    /// How many waiting messages were withdrawn.
    pub messages: i32,
}

/// What the line of an erasure says: all a replay needs, and no number, name or date of a
/// patient.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Content {
    /// The number of the line.
    pub number: u64,
    /// The act.
    pub act: Act,
    /// Each record that went, with a mark of each of its versions in their order. A
    /// version of a restored store that has no mark here came after the restore.
    pub records: BTreeMap<Uuid, Vec<String>>,
    /// The mark of each pseudonym that went, whose records were dealt with.
    pub pseudonyms: BTreeSet<String>,
    /// The traces of the numbers of the records, so that a restored store refuses them
    /// too.
    pub numbers: Left,
}

/// What a line says when an erased number is taken again ([`crate::feed::erase::accept`]).
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Acceptance {
    /// The number of the line.
    pub number: u64,
    /// The id of the act.
    pub id: Uuid,
    /// When, in microseconds since 1970.
    pub at: i64,
    /// Who accepted it.
    pub actor: String,
    /// Whom it is accepted for.
    pub whom: String,
    /// The system of the domain of the number.
    pub system: String,
    /// The id of the key the trace is made with, as base64.
    pub key: String,
    /// The trace of the number, as base64.
    pub trace: String,
}

/// What a line says.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub(super) enum Says {
    /// Records were erased.
    Erasure(Content),
    /// An erased number is taken again.
    Acceptance(Acceptance),
}

impl Says {
    /// The number of the line, the id of its act and its instant.
    const fn act(&self) -> (u64, Uuid, i64) {
        match self {
            Self::Erasure(content) => (content.number, content.act.id, content.act.at),
            Self::Acceptance(taken) => (taken.number, taken.id, taken.at),
        }
    }
}

/// A line as its file holds it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Line {
    /// The layout of the line.
    format: String,
    /// The journal it is of.
    pub journal: Uuid,
    /// Its number, from 1 without a gap; line 0 says that the journal began.
    pub number: u64,
    /// When it was written, for people to read and for its age: no order hangs on it.
    pub at: String,
    /// What names the act without telling it.
    pub name: String,
    /// What it [`Says`], sealed; `None` once its time is over.
    sealed: Option<String>,
}

/// Where the store stands: the row of `pix.erasure_journal`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Head {
    /// The journal the store keeps.
    pub journal: Option<Uuid>,
    /// The last line it holds.
    pub number: u64,
    /// The name of that line.
    pub name: Option<String>,
    /// The id it begins its next journal under.
    pub next_journal: Uuid,
}

/// The newest line of a journal, for a person to hold against the newest erasure the
/// audit repository knows.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Newest {
    /// Its number; 0 while nothing was erased since the journal began.
    pub number: u64,
    /// When it was written.
    pub at: String,
}

/// The journal of a site.
#[derive(Clone)]
pub struct Journal {
    /// Its files.
    files: Arc<Files>,
    /// Held by the one thread that works on them.
    turn: Arc<Mutex<()>>,
    /// What makes the traces of the numbers it erases.
    traces: Traces,
}

impl std::fmt::Debug for Journal {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_tuple("Journal").field(&self.files.dir).finish()
    }
}

/// The directory of a journal and the keys of its lines.
pub(super) struct Files {
    /// The directory.
    dir: PathBuf,
    /// The keys.
    sealer: Sealer,
    /// How long a line keeps what it says.
    keep: Duration,
}

/// The failure of `path`.
fn at(path: &Path) -> impl FnOnce(io::Error) -> JournalError {
    let path = path.to_owned();
    move |source| JournalError::Io { path, source }
}

/// Returns `done`, a file that is gone counted as done.
fn or_gone(done: io::Result<()>) -> io::Result<()> {
    match done {
        Err(gone) if gone.kind() == io::ErrorKind::NotFound => Ok(()),
        done => done,
    }
}

impl Journal {
    /// Opens the journal `settings` name.
    ///
    /// The directory is never made here: a volume that is not mounted must not pass
    /// for an empty journal.
    ///
    /// # Errors
    /// Returns [`JournalError::Io`] when the directory does not read, and
    /// [`JournalError::Seal`] when the keys cannot be derived.
    pub fn open(settings: &ErasureSettings) -> Result<Self, JournalError> {
        let files = Files {
            dir: settings.journal.clone(),
            sealer: Sealer::new(&settings.key).map_err(JournalError::Seal)?,
            keep: settings.keep,
        };
        files.names()?;
        Ok(Self {
            files: Arc::new(files),
            turn: Arc::default(),
            traces: Traces::new(&settings.number_key).map_err(JournalError::Seal)?,
        })
    }

    /// What makes the traces of the numbers it erases, for the store that refuses them.
    #[must_use]
    pub fn traces(&self) -> &Traces {
        &self.traces
    }

    /// How long a line keeps what it says, and a trace after its number was last sent.
    pub(super) fn keep(&self) -> Duration {
        self.files.keep
    }

    /// Runs `work` on the files, off the runtime, for as long as [`PATIENCE`] allows.
    ///
    /// A volume that hangs keeps the thread for good, so it holds the turn: every later
    /// call waits for that one thread and takes none of its own.
    pub(super) async fn work<T: Send + 'static>(
        &self,
        work: impl FnOnce(&Files) -> Result<T, JournalError> + Send + 'static,
    ) -> Result<T, JournalError> {
        let files = Arc::clone(&self.files);
        let turn = Arc::clone(&self.turn);
        let done = async move {
            let turn = turn.lock_owned().await;
            tokio::task::spawn_blocking(move || {
                let _turn = turn;
                work(&files)
            })
            .await
        };
        tokio::time::timeout(PATIENCE, done)
            .await
            .map_err(|_elapsed| JournalError::Hangs)?
            .map_err(JournalError::Task)?
    }

    /// Returns the marks of `versions`, those of the record `record`, in their order.
    pub(super) fn versions(&self, record: Uuid, versions: Vec<String>) -> Vec<String> {
        let mark = |version| self.files.mark(record, version);
        versions.into_iter().map(mark).collect()
    }

    /// Returns the marks of `pseudonyms` in `journal`.
    pub(super) fn pseudonyms(
        &self,
        journal: Uuid,
        pseudonyms: impl IntoIterator<Item = String>,
    ) -> BTreeSet<String> {
        let mark = |pseudonym| self.files.mark(journal, pseudonym);
        pseudonyms.into_iter().map(mark).collect()
    }
}

#[cfg(test)]
mod tests {
    use std::collections::{BTreeMap, BTreeSet};
    use std::path::Path;
    use std::time::Duration;

    use uuid::Uuid;

    use super::compared::Lapsed;
    use super::files::STEP;
    use super::{Act, Content, Files, Head, Journal, JournalError, PATIENCE, Says};
    use crate::config::section::db::SealingKey;
    use crate::config::section::erasure::ErasureSettings;
    use crate::feed::erase::trace::Left;

    /// The journal the cases keep.
    const JOURNAL: Uuid = Uuid::from_u128(7);

    /// The journal in `dir` under the key of `byte`.
    fn opened(dir: &Path, byte: u8) -> Journal {
        use base64::Engine as _;
        let key = base64::engine::general_purpose::STANDARD.encode([byte; 32]);
        let settings = ErasureSettings {
            journal: dir.to_owned(),
            number_key: SealingKey::from_base64(&key).expect("a key"),
            key: SealingKey::from_base64(&key).expect("a key"),
            keep: Duration::from_hours(24),
        };
        Journal::open(&settings).expect("the journal opens")
    }

    /// The files of the journal in `dir` under the key of `byte`, begun by the first.
    fn files(dir: &Path, byte: u8) -> std::sync::Arc<Files> {
        let files = opened(dir, byte).files;
        if files.line(0).expect("it reads").is_none() {
            files.begin(JOURNAL).expect("the journal begins");
        }
        files
    }

    /// Holds `files` against a store of `number` lines, and returns how many files of
    /// erasures that were not done went.
    fn looked(files: &Files, number: u64) -> usize {
        let compared = files.against(&head(number)).expect("the store is whole");
        assert_eq!(number, compared.newest.number);
        files.forget(&compared.undone).expect("they go");
        compared.undone.len()
    }

    /// What line `number` says, of an act with the id `number`.
    fn content(number: u64) -> Content {
        Content {
            number,
            act: Act {
                id: Uuid::from_u128(u128::from(number)),
                at: 1_000_000,
                actor: String::from("synthetic-administrator"),
                system: String::from("urn:oid:2.999.1.1"),
                ground: String::from("d"),
                case_number: String::from("case-1"),
                records: 1,
                persons: 1,
                messages: 0,
            },
            records: BTreeMap::from([(Uuid::from_u128(99), vec![String::from("mark")])]),
            pseudonyms: BTreeSet::new(),
            numbers: Left {
                key: String::from("key"),
                traces: BTreeSet::from([String::from("trace")]),
                pseudonyms: BTreeMap::new(),
            },
        }
    }

    /// The name of the act of the id `act`, under the key of 1.
    fn name(act: u128) -> String {
        let dir = tempfile::tempdir().expect("a directory");
        files(dir.path(), 1).name(JOURNAL, Uuid::from_u128(act))
    }

    /// Where a store stands that holds `number` lines.
    fn head(number: u64) -> Head {
        Head {
            journal: Some(JOURNAL),
            number,
            name: (number > 0).then(|| name(number.into())),
            next_journal: Uuid::from_u128(9),
        }
    }

    /// Writes line `number` whole.
    fn kept(files: &Files, number: u64) {
        let content = content(number);
        files
            .write_pending(JOURNAL, &Says::Erasure(content.clone()))
            .expect("it is written");
        files
            .confirm(number, &files.name(JOURNAL, content.act.id))
            .expect("it gets its number");
    }

    #[test]
    fn a_line_says_what_it_was_given_and_only_under_its_key() {
        let dir = tempfile::tempdir().expect("a directory");
        let journal = files(dir.path(), 1);
        kept(&journal, 1);
        let line = journal.line(1).expect("it reads").expect("it is there");
        let said = journal.content(&line).expect("it opens");
        assert!(
            said == Some(Says::Erasure(content(1))),
            "the line says what it was given"
        );
        let other = files(dir.path(), 2);
        assert!(matches!(
            other.content(&line),
            Err(JournalError::Damaged { line: 1, .. })
        ));
        assert!(matches!(
            other.against(&head(1)),
            Err(JournalError::Damaged { line: 1, .. })
        ));
    }

    #[test]
    fn the_files_alone_name_nothing_of_the_act() {
        let dir = tempfile::tempdir().expect("a directory");
        let journal = files(dir.path(), 1);
        kept(&journal, 1);
        for entry in std::fs::read_dir(dir.path()).expect("it reads") {
            let path = entry.expect("a file").path();
            let text = std::fs::read_to_string(&path).expect("it reads");
            let shown = format!("{}{text}", path.display());
            for told in [
                Uuid::from_u128(1).to_string(),
                Uuid::from_u128(99).to_string(),
                String::from("case-1"),
                String::from("administrator"),
            ] {
                assert!(!shown.contains(&told), "{told} is in the open");
            }
        }
    }

    #[test]
    fn the_size_of_a_line_does_not_tell_how_much_was_erased() {
        let dir = tempfile::tempdir().expect("a directory");
        let journal = files(dir.path(), 1);
        kept(&journal, 1);
        let mut more = content(2);
        for record in 0..20 {
            more.records
                .insert(Uuid::from_u128(record), vec![String::from("mark")]);
        }
        assert!(
            serde_json::to_vec(&more).expect("it encodes").len() < STEP,
            "both fit in one step"
        );
        journal
            .write_pending(JOURNAL, &Says::Erasure(more.clone()))
            .expect("it is written");
        journal.confirm(2, &name(2)).expect("it gets its number");
        let size = |number| {
            std::fs::metadata(journal.file(number))
                .expect("it is there")
                .len()
        };
        assert_eq!(size(1), size(2));
    }

    #[test]
    fn a_line_whose_commit_was_lost_goes_and_the_next_takes_its_number() {
        let dir = tempfile::tempdir().expect("a directory");
        let journal = files(dir.path(), 1);
        kept(&journal, 1);
        let lost = Content {
            act: Act {
                id: Uuid::from_u128(50),
                ..content(2).act
            },
            ..content(2)
        };
        journal
            .write_pending(JOURNAL, &Says::Erasure(lost))
            .expect("it is written");
        assert_eq!(1, looked(&journal, 1));
        assert_eq!(0, looked(&journal, 1), "it is told once");
        kept(&journal, 2);
        assert!(journal.against(&head(2)).is_ok(), "the next line stands");
    }

    #[test]
    fn a_line_that_was_committed_gets_its_number_at_the_next_look() {
        let dir = tempfile::tempdir().expect("a directory");
        let journal = files(dir.path(), 1);
        journal
            .write_pending(JOURNAL, &Says::Erasure(content(1)))
            .expect("it is written");
        assert_eq!(0, journal.newest().expect("it reads"));
        assert_eq!(0, looked(&journal, 1));
        assert_eq!(1, journal.newest().expect("it reads"));
    }

    #[test]
    fn a_store_and_a_journal_that_differ_are_told_apart() {
        let dir = tempfile::tempdir().expect("a directory");
        let journal = files(dir.path(), 1);
        let none = Head {
            journal: None,
            ..head(0)
        };
        assert!(matches!(
            journal.against(&none),
            Err(JournalError::NotBegun)
        ));
        kept(&journal, 1);
        kept(&journal, 2);
        assert!(journal.against(&head(2)).is_ok(), "both are whole");
        for (number, store) in [(1, head(1)), (0, head(0)), (0, none)] {
            assert!(
                matches!(
                    journal.against(&store),
                    Err(JournalError::Restored { store, journal: 2 }) if store == number
                ),
                "a store of {number} lines lacks the rest"
            );
        }
        assert!(matches!(
            journal.against(&head(3)),
            Err(JournalError::Behind(3))
        ));
        let forked = Head {
            name: Some(name(50)),
            ..head(2)
        };
        let stranger = Head {
            journal: Some(Uuid::from_u128(8)),
            ..head(0)
        };
        assert!(matches!(
            journal.against(&forked),
            Err(JournalError::Another(2))
        ));
        assert!(matches!(
            journal.against(&stranger),
            Err(JournalError::Another(1))
        ));
    }

    #[test]
    fn a_line_past_its_time_keeps_its_number_and_says_nothing() {
        let dir = tempfile::tempdir().expect("a directory");
        let journal = files(dir.path(), 1);
        kept(&journal, 1);
        let day = jiff::Timestamp::from_second(24 * 60 * 60 + 1).expect("an instant");
        let lapsed = |now| journal.lapse(now).expect("it reads").lines;
        assert_eq!(0, lapsed(day), "not yet");
        let later = jiff::Timestamp::from_second(24 * 60 * 60 + 2).expect("an instant");
        assert_eq!(1, lapsed(later));
        assert_eq!(0, lapsed(later), "once");
        let line = journal.line(1).expect("it reads").expect("it is there");
        assert!(journal.content(&line).expect("it reads").is_none());
        assert!(
            journal.against(&head(1)).is_ok(),
            "the store is still held against it"
        );
    }

    #[test]
    fn a_directory_that_is_not_there_is_no_empty_journal() {
        let dir = tempfile::tempdir().expect("a directory");
        let settings = ErasureSettings {
            journal: dir.path().join("not-mounted"),
            key: SealingKey::from_base64("AAECAwQFBgcICQoLDA0ODxAREhMUFRYXGBkaGxwdHh8=")
                .expect("a key"),
            number_key: SealingKey::from_base64("AAECAwQFBgcICQoLDA0ODxAREhMUFRYXGBkaGxwdHh8=")
                .expect("a key"),
            keep: Duration::from_hours(24),
        };
        assert!(matches!(
            Journal::open(&settings),
            Err(JournalError::Io { .. })
        ));
    }

    #[test]
    fn a_begun_journal_without_a_line_is_not_an_empty_directory() {
        let dir = tempfile::tempdir().expect("a directory");
        let empty = opened(dir.path(), 1).files;
        assert!(matches!(
            empty.against(&head(0)),
            Err(JournalError::Behind(0))
        ));
        let journal = files(dir.path(), 1);
        assert_eq!(0, looked(&journal, 0), "it is there");
        assert!(matches!(
            files(dir.path(), 2).against(&head(0)),
            Err(JournalError::Damaged { line: 0, .. })
        ));
        let stranger = Head {
            journal: Some(Uuid::from_u128(8)),
            ..head(0)
        };
        assert!(matches!(
            journal.against(&stranger),
            Err(JournalError::Another(0))
        ));
        std::fs::remove_file(journal.file(0)).expect("it goes");
        kept(&journal, 1);
        assert!(
            matches!(journal.against(&head(1)), Err(JournalError::Behind(0))),
            "it is asked for beside a line too"
        );
    }

    #[test]
    fn a_file_that_is_no_line_of_the_journal_restores_no_store() {
        let dir = tempfile::tempdir().expect("a directory");
        let journal = files(dir.path(), 1);
        kept(&journal, 1);
        std::fs::write(dir.path().join("7.line"), "").expect("it is written");
        assert_eq!(0, looked(&journal, 1), "its name is not a line's");
        std::fs::write(journal.file(99), "").expect("it is written");
        assert!(matches!(
            journal.against(&head(1)),
            Err(JournalError::Damaged { line: 99, .. })
        ));
        kept(&files(dir.path(), 2), 2);
        assert!(
            matches!(
                journal.against(&head(1)),
                Err(JournalError::Damaged { line: 2, .. })
            ),
            "a line under another key is none"
        );
        kept(&journal, 2);
        assert!(
            matches!(
                journal.against(&head(1)),
                Err(JournalError::Restored {
                    store: 1,
                    journal: 2
                })
            ),
            "the genuine one counts, and the stray one after it does not"
        );
    }

    #[test]
    fn a_damaged_line_after_a_whole_one_is_owed_too() {
        let dir = tempfile::tempdir().expect("a directory");
        let journal = files(dir.path(), 1);
        kept(&journal, 1);
        kept(&journal, 2);
        std::fs::write(journal.file(3), "").expect("it is damaged");
        assert!(matches!(
            journal.against(&head(1)),
            Err(JournalError::Restored {
                store: 1,
                journal: 3
            })
        ));
    }

    #[test]
    fn a_damaged_line_is_told_and_keeps_no_other_past_its_time() {
        let dir = tempfile::tempdir().expect("a directory");
        let journal = files(dir.path(), 1);
        for number in [1, 2, 3, 5] {
            kept(&journal, number);
        }
        std::fs::write(journal.file(2), "").expect("it is damaged");
        let found = |lines| Lapsed {
            lines,
            damaged: vec![2, 4],
        };
        let day = jiff::Timestamp::from_second(24 * 60 * 60).expect("an instant");
        assert_eq!(found(0), journal.lapse(day).expect("it reads"));
        let later = jiff::Timestamp::from_second(24 * 60 * 60 + 2).expect("an instant");
        assert_eq!(found(3), journal.lapse(later).expect("it reads"));
    }

    #[test]
    fn what_a_damaged_line_held_is_kept_beside_the_empty_one() {
        let dir = tempfile::tempdir().expect("a directory");
        let journal = files(dir.path(), 1);
        std::fs::write(journal.file(1), "damaged").expect("it is damaged");
        journal.put_aside(JOURNAL, 1).expect("it is put aside");
        let (_, said) = journal.of(JOURNAL, 1).expect("the empty line reads");
        assert!(said.is_none());
        let names = journal.names().expect("they read");
        let aside = names.iter().find(|name| name.ends_with(".damaged"));
        let aside = dir.path().join(aside.expect("it is kept"));
        assert_eq!("damaged", std::fs::read_to_string(aside).expect("it reads"));
    }

    #[tokio::test(start_paused = true)]
    async fn a_volume_that_hangs_takes_one_thread_and_no_more() {
        let dir = tempfile::tempdir().expect("a directory");
        let journal = opened(dir.path(), 1);
        let (began, mut threads) = tokio::sync::mpsc::unbounded_channel();
        let (answers, volume) = std::sync::mpsc::channel::<()>();
        let volume = std::sync::Arc::new(std::sync::Mutex::new(volume));
        let hung = || {
            let (began, volume) = (began.clone(), std::sync::Arc::clone(&volume));
            journal.work(move |_files| {
                began.send(()).expect("the case listens");
                let volume = volume.lock().expect("one reads at a time");
                // The volume answers when the case drops its end.
                let _answered = volume.recv();
                Ok(())
            })
        };
        let (first, second, third, ()) = tokio::join!(hung(), hung(), hung(), async {
            threads.recv().await.expect("a thread began");
            tokio::time::advance(PATIENCE + Duration::from_secs(1)).await;
        });
        for answer in [first, second, third] {
            assert!(matches!(answer, Err(JournalError::Hangs)));
        }
        assert!(threads.is_empty(), "no other thread began");
        drop(answers);
        journal
            .work(|_files| Ok(()))
            .await
            .expect("a volume that answers again is used again");
        assert!(threads.is_empty(), "a call that was given up never runs");
    }
}
