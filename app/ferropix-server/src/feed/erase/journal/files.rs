// SPDX-FileCopyrightText: Cadasto B.V.
// SPDX-License-Identifier: BUSL-1.1

//! The files of a journal: their names, and how one is written and read.
//!
//! Line 0 says that the journal was begun and erases nothing, so a directory that is
//! not mounted never passes for a journal without erasures. No specification governs
//! the format: our own design (#1353).

use std::collections::BTreeSet;
use std::fs::{self, File, OpenOptions};
use std::io::{self, Write as _};
use std::path::{Path, PathBuf};

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use secrecy::ExposeSecret as _;
use uuid::Uuid;

use crate::feed::erase::journal::{Content, Files, JournalError, Line, at, or_gone};
use crate::store::seal::IdentifierValue;

/// The layout every line names.
const FORMAT: &str = "ferropix.erasure.v1";

/// The step the sealed part is padded to, in bytes.
pub(super) const STEP: usize = 4096;

impl Files {
    /// The mark of `text` under `scope`: 16 bytes of its HMAC, as hex, which tell nothing
    /// without the key.
    pub(super) fn mark(&self, scope: Uuid, text: String) -> String {
        let hmac =
            IdentifierValue::new(text).map_or([0; 32], |text| self.sealer.hmac(scope, &text));
        let mark = hmac.first_chunk().copied().unwrap_or_default();
        format!("{:032x}", u128::from_be_bytes(mark))
    }

    /// The file of line `number`.
    pub(super) fn file(&self, number: u64) -> PathBuf {
        // Twenty digits hold every number, so the names sort as the numbers do.
        self.dir.join(format!("{number:020}.line"))
    }

    /// The file of the line `number` of the act `name` before it has its number.
    fn pending(&self, number: u64, name: &str) -> PathBuf {
        self.dir.join(format!("{number:020}.{name}.pending"))
    }

    /// The names of the files that are there.
    pub(super) fn names(&self) -> Result<BTreeSet<String>, JournalError> {
        let mut names = BTreeSet::new();
        for entry in fs::read_dir(&self.dir).map_err(at(&self.dir))? {
            let name = entry.map_err(at(&self.dir))?.file_name();
            names.extend(name.to_str().map(str::to_owned));
        }
        Ok(names)
    }

    /// The numbers of the lines that are there, line 0 among them.
    ///
    /// A file of another name is no line, also when a person would read a number in it.
    pub(super) fn numbers(&self) -> Result<BTreeSet<u64>, JournalError> {
        let mut numbers = BTreeSet::new();
        for name in self.names()? {
            let number = name
                .strip_suffix(".line")
                .and_then(|text| text.parse().ok());
            numbers.extend(number.filter(|number| self.file(*number).ends_with(&name)));
        }
        Ok(numbers)
    }

    /// The number of the newest line, 0 when there is none that erases.
    pub(in crate::feed::erase) fn newest(&self) -> Result<u64, JournalError> {
        Ok(self.numbers()?.last().copied().unwrap_or(0))
    }

    /// Says that `journal` begins here, unless line 0 says of one that it did.
    pub(in crate::feed::erase) fn begin(&self, journal: Uuid) -> Result<(), JournalError> {
        if self.begun()?.is_none() {
            self.replace(&self.empty(journal, 0, journal))?;
        }
        Ok(())
    }

    /// Reads line 0, which only the key of the journal can have written; `None` when no
    /// journal was begun here.
    pub(in crate::feed::erase) fn begun(&self) -> Result<Option<Line>, JournalError> {
        let begun = self.line(0)?;
        if let Some(line) = &begun
            && line.name != self.name(line.journal, line.journal)
        {
            return Err(JournalError::Damaged {
                line: 0,
                what: "its name does not hold",
            });
        }
        Ok(begun)
    }

    /// Line `number` of `journal`, written now of the act `act`, which says nothing.
    pub(in crate::feed::erase) fn empty(&self, journal: Uuid, number: u64, act: Uuid) -> Line {
        Line {
            format: FORMAT.to_owned(),
            journal,
            number,
            at: jiff::Timestamp::now().to_string(),
            name: self.name(journal, act),
            sealed: None,
        }
    }

    /// Puts an empty line in the place of line `number` of `journal`, which does not read,
    /// and keeps what was there under another name.
    pub(in crate::feed::erase) fn put_aside(
        &self,
        journal: Uuid,
        number: u64,
    ) -> Result<Line, JournalError> {
        let path = self.file(number);
        let aside = format!("{number:020}.{}.damaged", Uuid::now_v7());
        or_gone(fs::rename(&path, self.dir.join(aside))).map_err(at(&path))?;
        let line = self.empty(journal, number, Uuid::now_v7());
        self.replace(&line)?;
        Ok(line)
    }

    /// Has the file of its number hold `line`, whole or not at all.
    pub(super) fn replace(&self, line: &Line) -> Result<(), JournalError> {
        let draft = format!("{:020}.{}.draft", line.number, Uuid::now_v7());
        let draft = self.dir.join(draft);
        self.write(&draft, &encoded(line)?)?;
        fs::rename(&draft, self.file(line.number)).map_err(at(&draft))?;
        self.settled()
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
    pub(in crate::feed::erase) fn write_pending(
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
    pub(in crate::feed::erase) fn name(&self, journal: Uuid, act: Uuid) -> String {
        self.mark(journal, act.to_string())
    }

    /// Gives the line `name` the number `number`, when it waits for it.
    pub(in crate::feed::erase) fn confirm(
        &self,
        number: u64,
        name: &str,
    ) -> Result<(), JournalError> {
        let pending = self.pending(number, name);
        or_gone(fs::rename(&pending, self.file(number))).map_err(at(&pending))?;
        self.settled()
    }

    /// Reads line `number`; `None` when it is not there.
    pub(in crate::feed::erase) fn line(&self, number: u64) -> Result<Option<Line>, JournalError> {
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
    pub(in crate::feed::erase) fn content(
        &self,
        line: &Line,
    ) -> Result<Option<Content>, JournalError> {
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
}

/// The bytes of the file of `line`.
fn encoded(line: &Line) -> Result<Vec<u8>, JournalError> {
    serde_json::to_vec(line).map_err(|_no_map_keys| JournalError::Damaged {
        line: line.number,
        what: "it cannot be written",
    })
}
