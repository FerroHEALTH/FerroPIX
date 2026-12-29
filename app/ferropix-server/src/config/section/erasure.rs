// SPDX-FileCopyrightText: Cadasto B.V.
// SPDX-License-Identifier: BUSL-1.1

//! The `[erasure]` section: the journal of erasures outside the database.
//!
//! Nothing can be erased without it, since a restored backup would bring the
//! records back and nobody would see it (GDPR Art. 17 and 32(1)(c)). Its key is one
//! of its own, because `db reseal` cannot reach the lines. So is the key of the traces
//! of the erased numbers, which cannot be written again under another one: the key of
//! the journal can be changed without it. The time its lines
//! are kept has no default, because it has to be above the age of the oldest
//! backup, which only the site knows. No specification governs it: our own design.

use std::path::{Path, PathBuf};
use std::time::Duration;

use ferrohealth_config::units::Duration as Span;
use ferrohealth_secret::file::read_secret_file;
use secrecy::ExposeSecret as _;
use serde::{Deserialize, Serialize};

use crate::config::error::Error;
use crate::config::section::db::{KeyFormatError, SealingKey};

/// The `[erasure]` section as written.
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(default, deny_unknown_fields)]
pub struct Erasure {
    /// The directory of the journal, on a volume the database does not share.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub journal: Option<PathBuf>,
    /// The file holding the base64 of the 32-byte key its lines are sealed under.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub key_file: Option<PathBuf>,
    /// The file holding the base64 of the 32-byte key of the traces of erased numbers.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub number_key_file: Option<PathBuf>,
    /// How long a line keeps what it says, and an erased number is refused after it was
    /// last sent; longer than the oldest backup is kept.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub keep_numbers: Option<Span>,
}

/// The `[erasure]` section, resolved.
#[derive(Debug, Clone)]
pub struct ErasureSettings {
    /// The directory of the journal.
    pub journal: PathBuf,
    /// The key its lines are sealed under.
    pub key: SealingKey,
    /// The key of the traces of erased numbers.
    pub number_key: SealingKey,
    /// How long a line keeps what it says, and a trace after its number was last sent.
    pub keep: Duration,
}

impl Erasure {
    /// Resolves the section, reading the key; `None` when none of its keys is set.
    ///
    /// # Errors
    /// Returns [`Error::Missing`] for a key that is not set beside another one,
    /// [`Error::Secret`] when the key file cannot be read, and [`Error::Value`] for a
    /// key file that does not hold the base64 of 32 bytes, for a time of 0 and for two
    /// keys that are the same, `data_key` of the database included.
    pub fn resolve(&self, data_key: &SealingKey) -> Result<Option<ErasureSettings>, Error> {
        let missing = |key: &str| Error::Missing {
            key: key.to_owned(),
        };
        if *self == Self::default() {
            return Ok(None);
        }
        let journal = self
            .journal
            .clone()
            .ok_or_else(|| missing("erasure.journal"))?;
        let key = self
            .key_file
            .as_deref()
            .ok_or_else(|| missing("erasure.key_file"))?;
        let number_key = self
            .number_key_file
            .as_deref()
            .ok_or_else(|| missing("erasure.number_key_file"))?;
        let keep = self
            .keep_numbers
            .ok_or_else(|| missing("erasure.keep_numbers"))?;
        if keep.is_zero() {
            return Err(Error::Value {
                key: String::from("erasure.keep_numbers"),
                rule: "it must be above 0",
            });
        }
        let key = read_key("erasure.key", key)?;
        let number_key = read_key("erasure.number_key", number_key)?;
        if key.bytes() == number_key.bytes() {
            return Err(Error::Value {
                key: String::from("erasure.number_key_file"),
                rule: "it must be another key than erasure.key_file",
            });
        }
        for (name, one) in [("key_file", &key), ("number_key_file", &number_key)] {
            if one.bytes() == data_key.bytes() {
                return Err(Error::Value {
                    key: format!("erasure.{name}"),
                    rule: "it must be another key than db.data_key_file",
                });
            }
        }
        Ok(Some(ErasureSettings {
            journal,
            key,
            number_key,
            keep: keep.get(),
        }))
    }
}

/// Reads the key of the setting `name` from `file`.
fn read_key(name: &'static str, file: &Path) -> Result<SealingKey, Error> {
    let key = read_secret_file(name, file)?;
    SealingKey::from_base64(key.expose_secret()).map_err(|KeyFormatError| Error::Value {
        key: format!("{name}_file"),
        rule: "the file holds the base64 of exactly 32 bytes",
    })
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use base64::Engine as _;
    use base64::engine::general_purpose::STANDARD;

    use super::{Erasure, Span};
    use crate::config::error::Error;
    use crate::config::section::db::SealingKey;

    /// The key of 32 times `byte`.
    fn key(byte: u8) -> SealingKey {
        SealingKey::from_base64(&STANDARD.encode([byte; 32])).expect("a key")
    }

    #[test]
    fn the_key_of_the_database_is_neither_of_its_keys() {
        let dir = tempfile::tempdir().expect("a directory");
        let file = |byte: u8| {
            let file = dir.path().join(byte.to_string());
            std::fs::write(&file, STANDARD.encode([byte; 32])).expect("the key is written");
            Some(file)
        };
        let erasure = Erasure {
            journal: Some(PathBuf::from("/journal")),
            key_file: file(1),
            number_key_file: file(2),
            keep_numbers: Some(Span::from_days(400)),
        };
        for (byte, named) in [(1, "erasure.key_file"), (2, "erasure.number_key_file")] {
            let refused = erasure.resolve(&key(byte));
            assert!(
                matches!(&refused, Err(Error::Value { key, .. }) if key == named),
                "{refused:?}"
            );
        }
        assert!(erasure.resolve(&key(3)).expect("it resolves").is_some());
    }

    #[test]
    fn without_the_section_there_is_no_journal() {
        assert!(
            Erasure::default()
                .resolve(&key(9))
                .expect("it resolves")
                .is_none()
        );
    }

    #[test]
    fn a_key_alone_is_refused_and_the_missing_one_is_named() {
        let whole = Erasure {
            journal: Some(PathBuf::from("/journal")),
            key_file: Some(PathBuf::from("/key")),
            number_key_file: Some(PathBuf::from("/number-key")),
            keep_numbers: Some(Span::from_days(400)),
        };
        for (without, named) in [
            (
                Erasure {
                    journal: None,
                    ..whole.clone()
                },
                "erasure.journal",
            ),
            (
                Erasure {
                    key_file: None,
                    ..whole.clone()
                },
                "erasure.key_file",
            ),
            (
                Erasure {
                    number_key_file: None,
                    ..whole.clone()
                },
                "erasure.number_key_file",
            ),
            (
                Erasure {
                    keep_numbers: None,
                    ..whole.clone()
                },
                "erasure.keep_numbers",
            ),
        ] {
            let refused = without.resolve(&key(9));
            assert!(
                matches!(&refused, Err(Error::Missing { key }) if key == named),
                "{refused:?}"
            );
        }
        let zero = Erasure {
            keep_numbers: Some(Span::from_secs(0)),
            ..whole
        };
        assert!(matches!(zero.resolve(&key(9)), Err(Error::Value { .. })));
    }
}
