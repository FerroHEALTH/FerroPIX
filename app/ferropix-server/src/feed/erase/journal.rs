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
//! Art. 5(1)(e)). No specification governs the format: our own design (#1353).

use std::collections::{BTreeMap, BTreeSet};
use std::fs::{self, File, OpenOptions};
use std::io::{self, Write as _};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use secrecy::ExposeSecret as _;
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::config::section::erasure::ErasureSettings;
use crate::store::seal::{IdentifierValue, SealError, Sealer};

/// The layout every line names.
const FORMAT: &str = "ferropix.erasure.v1";

/// The step the sealed part is padded to, in bytes.
const STEP: usize = 4096;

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
        "line {line} of the journal of erasures is damaged, or [erasure] key_file is not the key it was written under: {what}; put a whole copy of the directory back"
    )]
    Damaged {
        /// The number of the line.
        line: u64,
        /// What does not hold.
        what: &'static str,
    },
    /// The store keeps a journal, and the configuration names none.
    #[error(
        "the store keeps a journal of erasures and [erasure] names none: name it again, or end it with `ferropix erasure new-journal`"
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
    /// The journal lacks an erasure the store holds.
    #[error(
        "the journal of erasures was lost or restored: it lacks line {0}, which the store holds; put the whole directory back, or run `ferropix erasure new-journal`"
    )]
    Behind(u64),
    /// The directory holds the journal of another store or of another history.
    #[error(
        "line {0} of the journal of erasures is not the one this store wrote: the directory is another store's, or holds another history of it"
    )]
    Another(u64),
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

/// What a line says, sealed: all a replay needs, and no number, name or date of a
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
}

/// A line as its file holds it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Line {
    /// [`FORMAT`].
    format: String,
    /// The journal it is of.
    pub journal: Uuid,
    /// Its number, from 1 without a gap.
    pub number: u64,
    /// When it was written, for people to read and for its age: no order hangs on it.
    pub at: String,
    /// What names the act without telling it.
    pub name: String,
    /// The [`Content`], sealed; `None` once its time is over.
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
}

/// The journal of a site.
#[derive(Clone)]
pub struct Journal(Arc<Files>);

impl std::fmt::Debug for Journal {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_tuple("Journal").field(&self.0.dir).finish()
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
        Ok(Self(Arc::new(files)))
    }

    /// Runs `work` on the files, off the runtime, for as long as [`PATIENCE`] allows.
    pub(super) async fn work<T: Send + 'static>(
        &self,
        work: impl FnOnce(&Files) -> Result<T, JournalError> + Send + 'static,
    ) -> Result<T, JournalError> {
        let files = Arc::clone(&self.0);
        let task = tokio::task::spawn_blocking(move || work(&files));
        tokio::time::timeout(PATIENCE, task)
            .await
            .map_err(|_elapsed| JournalError::Hangs)?
            .map_err(JournalError::Task)?
    }

    /// Returns the marks of `versions`, those of the record `record`, in their order.
    pub(super) fn versions(&self, record: Uuid, versions: Vec<String>) -> Vec<String> {
        let mark = |version| self.0.mark(record, version);
        versions.into_iter().map(mark).collect()
    }

    /// Returns the marks of `pseudonyms` in `journal`.
    pub(super) fn pseudonyms(
        &self,
        journal: Uuid,
        pseudonyms: impl IntoIterator<Item = String>,
    ) -> BTreeSet<String> {
        let mark = |pseudonym| self.0.mark(journal, pseudonym);
        pseudonyms.into_iter().map(mark).collect()
    }
}

impl Files {
    /// The mark of `text` under `scope`: 16 bytes of its HMAC, as hex, which tell nothing
    /// without the key.
    fn mark(&self, scope: Uuid, text: String) -> String {
        let hmac =
            IdentifierValue::new(text).map_or([0; 32], |text| self.sealer.hmac(scope, &text));
        let mark = hmac.first_chunk().copied().unwrap_or_default();
        format!("{:032x}", u128::from_be_bytes(mark))
    }

    /// The file of line `number`.
    fn file(&self, number: u64) -> PathBuf {
        // Twenty digits hold every number, so the names sort as the numbers do.
        self.dir.join(format!("{number:020}.line"))
    }

    /// The file of the line `number` of the act `name` before it has its number.
    fn pending(&self, number: u64, name: &str) -> PathBuf {
        self.dir.join(format!("{number:020}.{name}.pending"))
    }

    /// The names of the files that are there.
    fn names(&self) -> Result<BTreeSet<String>, JournalError> {
        let mut names = BTreeSet::new();
        for entry in fs::read_dir(&self.dir).map_err(at(&self.dir))? {
            let name = entry.map_err(at(&self.dir))?.file_name();
            names.extend(name.to_str().map(str::to_owned));
        }
        Ok(names)
    }

    /// The number of the newest line, 0 when there is none.
    pub(super) fn newest(&self) -> Result<u64, JournalError> {
        let numbers = self.names()?;
        let numbers = numbers.iter().filter_map(|name| {
            // NOTE: our own design, a file of another name is no line of the journal.
            name.strip_suffix(".line")?.parse().ok()
        });
        Ok(numbers.max().unwrap_or(0))
    }

    /// Writes `bytes` to `path` and the disk, readable for the server alone.
    fn write(&self, path: &Path, bytes: &[u8]) -> Result<(), JournalError> {
        let mut options = OpenOptions::new();
        options.write(true).create(true).truncate(true);
        #[cfg(unix)]
        std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
        let written = options.open(path).and_then(|mut file| {
            file.write_all(bytes)?;
            file.sync_all()
        });
        written.map_err(at(path))?;
        self.settled()
    }

    /// Waits until the names in the directory are on the disk.
    fn settled(&self) -> Result<(), JournalError> {
        File::open(&self.dir)
            .and_then(|dir| dir.sync_all())
            .map_err(at(&self.dir))
    }

    /// Writes the line of `content` in `journal`, without its number yet.
    pub(super) fn write_pending(
        &self,
        journal: Uuid,
        content: &Content,
    ) -> Result<(), JournalError> {
        let number = content.number;
        let damaged = |what| JournalError::Damaged { line: number, what };
        let mut plain =
            serde_json::to_vec(content).map_err(|_holds_ids| damaged("it cannot be written"))?;
        plain.resize(plain.len().next_multiple_of(STEP), b' ');
        let sealed = self
            .sealer
            .seal(journal, plain.as_slice())
            .map_err(JournalError::Seal)?;
        let written = jiff::Timestamp::from_microsecond(content.act.at)
            .map_err(|_out_of_range| damaged("its instant is out of range"))?;
        let line = Line {
            format: FORMAT.to_owned(),
            journal,
            number,
            at: written.to_string(),
            name: self.name(journal, content.act.id),
            sealed: Some(STANDARD.encode(sealed)),
        };
        self.write(&self.pending(number, &line.name), &encoded(&line)?)
    }

    /// The name of the act `act` in `journal`.
    pub(super) fn name(&self, journal: Uuid, act: Uuid) -> String {
        self.mark(journal, act.to_string())
    }

    /// Gives the line `name` the number `number`, when it waits for it.
    pub(super) fn confirm(&self, number: u64, name: &str) -> Result<(), JournalError> {
        let pending = self.pending(number, name);
        or_gone(fs::rename(&pending, self.file(number))).map_err(at(&pending))?;
        self.settled()
    }

    /// Reads line `number`; `None` when it is not there.
    pub(super) fn line(&self, number: u64) -> Result<Option<Line>, JournalError> {
        let path = self.file(number);
        let text = match fs::read(&path) {
            Err(gone) if gone.kind() == io::ErrorKind::NotFound => return Ok(None),
            read => read.map_err(at(&path))?,
        };
        let damaged = |what| JournalError::Damaged { line: number, what };
        let line: Line = serde_json::from_slice(&text)
            .map_err(|_quotes_it| damaged("it does not read as a line"))?;
        if line.format != FORMAT || line.number != number {
            return Err(damaged("it is not the line of its number"));
        }
        Ok(Some(line))
    }

    /// What `line` says; `None` once its time is over.
    pub(super) fn content(&self, line: &Line) -> Result<Option<Content>, JournalError> {
        let damaged = |what| JournalError::Damaged {
            line: line.number,
            what,
        };
        let Some(sealed) = &line.sealed else {
            return Ok(None);
        };
        let sealed = STANDARD
            .decode(sealed)
            .map_err(|_quotes_it| damaged("its sealed part does not read"))?;
        let plain = self
            .sealer
            .open_bytes(line.journal, &sealed)
            .map_err(|_unopened| damaged("its sealed part does not open"))?;
        let content: Content = serde_json::from_slice(plain.expose_secret())
            .map_err(|_quotes_it| damaged("its sealed part does not read"))?;
        if content.number != line.number || self.name(line.journal, content.act.id) != line.name {
            return Err(damaged("its sealed part is another line's"));
        }
        Ok(Some(content))
    }

    /// Holds the journal against `head`, the store's row, which the caller has locked.
    ///
    /// A line the store holds and that waits for its number gets it: the server ended
    /// between the two. A line the store does not hold and that never got its number
    /// goes, since its erasure was not done. Returns the lines that went that way.
    pub(super) fn against(&self, head: &Head) -> Result<Vec<u64>, JournalError> {
        let Some(journal) = head.journal else {
            return Err(match self.newest()? {
                0 => JournalError::NotBegun,
                newest => JournalError::Restored {
                    store: 0,
                    journal: newest,
                },
            });
        };
        if let Some(name) = &head.name {
            self.confirm(head.number, name)?;
            let line = self
                .line(head.number)?
                .ok_or(JournalError::Behind(head.number))?;
            if line.journal != journal || line.name != *name {
                return Err(JournalError::Another(head.number));
            }
            // Another key is found here, and not at the replay that needs the right one.
            self.content(&line)?;
        }
        let newest = self.newest()?;
        if newest > head.number {
            let next = head.number.saturating_add(1);
            if self.line(next)?.is_some_and(|line| line.journal != journal) {
                return Err(JournalError::Another(next));
            }
            return Err(JournalError::Restored {
                store: head.number,
                journal: newest,
            });
        }
        let mut undone = Vec::new();
        for name in self
            .names()?
            .iter()
            .filter(|name| name.ends_with(".pending"))
        {
            let path = self.dir.join(name);
            or_gone(fs::remove_file(&path)).map_err(at(&path))?;
            undone.extend(
                name.split('.')
                    .next()
                    .and_then(|number| number.parse::<u64>().ok()),
            );
        }
        Ok(undone)
    }

    /// Takes away what each line says that is older than the site keeps it, as of
    /// `now`, and returns how many.
    pub(super) fn lapse(&self, now: jiff::Timestamp) -> Result<usize, JournalError> {
        let mut lapsed = 0_usize;
        for number in 1..=self.newest()? {
            let Some(line) = self.line(number)? else {
                continue;
            };
            let written: jiff::Timestamp =
                line.at
                    .parse()
                    .map_err(|_quotes_it| JournalError::Damaged {
                        line: number,
                        what: "its instant does not read",
                    })?;
            let age = now.as_second().saturating_sub(written.as_second());
            let keep = i64::try_from(self.keep.as_secs()).unwrap_or(i64::MAX);
            if line.sealed.is_none() || age <= keep {
                continue;
            }
            let empty = Line {
                sealed: None,
                ..line
            };
            let draft = self
                .dir
                .join(format!("{number:020}.{}.lapsed", Uuid::now_v7()));
            self.write(&draft, &encoded(&empty)?)?;
            fs::rename(&draft, self.file(number)).map_err(at(&draft))?;
            self.settled()?;
            lapsed = lapsed.saturating_add(1);
        }
        Ok(lapsed)
    }
}

/// The bytes of the file of `line`.
fn encoded(line: &Line) -> Result<Vec<u8>, JournalError> {
    serde_json::to_vec(line).map_err(|_no_map_keys| JournalError::Damaged {
        line: line.number,
        what: "it cannot be written",
    })
}

#[cfg(test)]
mod tests {
    use std::collections::{BTreeMap, BTreeSet};
    use std::path::Path;
    use std::time::Duration;

    use uuid::Uuid;

    use super::{Act, Content, Files, Head, Journal, JournalError, STEP};
    use crate::config::section::db::SealingKey;
    use crate::config::section::erasure::ErasureSettings;

    /// The journal the cases keep.
    const JOURNAL: Uuid = Uuid::from_u128(7);

    /// The files of the journal in `dir` under the key of `byte`.
    fn files(dir: &Path, byte: u8) -> std::sync::Arc<Files> {
        use base64::Engine as _;
        let key = base64::engine::general_purpose::STANDARD.encode([byte; 32]);
        let settings = ErasureSettings {
            journal: dir.to_owned(),
            key: SealingKey::from_base64(&key).expect("a key"),
            keep: Duration::from_hours(24),
        };
        Journal::open(&settings).expect("the journal opens").0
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
        }
    }

    /// Writes line `number` whole.
    fn kept(files: &Files, number: u64) {
        let content = content(number);
        files
            .write_pending(JOURNAL, &content)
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
        assert!(said == Some(content(1)), "the line says what it was given");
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
            .write_pending(JOURNAL, &more)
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
            .write_pending(JOURNAL, &lost)
            .expect("it is written");
        assert_eq!(
            vec![2],
            journal.against(&head(1)).expect("the store is whole")
        );
        assert_eq!(
            Vec::<u64>::new(),
            journal.against(&head(1)).expect("the store is whole"),
            "it is told once"
        );
        kept(&journal, 2);
        assert!(journal.against(&head(2)).is_ok(), "the next line stands");
    }

    #[test]
    fn a_line_that_was_committed_gets_its_number_at_the_next_look() {
        let dir = tempfile::tempdir().expect("a directory");
        let journal = files(dir.path(), 1);
        journal
            .write_pending(JOURNAL, &content(1))
            .expect("it is written");
        assert_eq!(0, journal.newest().expect("it reads"));
        assert_eq!(
            Vec::<u64>::new(),
            journal.against(&head(1)).expect("the store is whole")
        );
        assert_eq!(1, journal.newest().expect("it reads"));
    }

    #[test]
    fn a_store_and_a_journal_that_differ_are_told_apart() {
        let dir = tempfile::tempdir().expect("a directory");
        let journal = files(dir.path(), 1);
        let none = Head {
            journal: None,
            number: 0,
            name: None,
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
        assert_eq!(0, journal.lapse(day).expect("it reads"), "not yet");
        let later = jiff::Timestamp::from_second(24 * 60 * 60 + 2).expect("an instant");
        assert_eq!(1, journal.lapse(later).expect("it reads"));
        assert_eq!(0, journal.lapse(later).expect("it reads"), "once");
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
            keep: Duration::from_hours(24),
        };
        assert!(matches!(
            Journal::open(&settings),
            Err(JournalError::Io { .. })
        ));
    }
}
