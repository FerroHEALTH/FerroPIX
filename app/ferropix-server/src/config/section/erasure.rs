// SPDX-FileCopyrightText: Cadasto B.V.
// SPDX-License-Identifier: BUSL-1.1

//! The `[erasure]` section: the journal of erasures outside the database.
//!
//! Nothing can be erased without it, since a restored backup would bring the
//! records back and nobody would see it (GDPR Art. 17 and 32(1)(c)). Its key is one
//! of its own, because `db reseal` cannot reach the lines, and the time its lines
//! are kept has no default, because it has to be above the age of the oldest
//! backup, which only the site knows. No specification governs it: our own design.

use std::path::PathBuf;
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
    /// How long a line keeps what it says, longer than the oldest backup is kept.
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
    /// How long a line keeps what it says.
    pub keep: Duration,
}

impl Erasure {
    /// Resolves the section, reading the key; `None` when none of its keys is set.
    ///
    /// # Errors
    /// Returns [`Error::Missing`] for a key that is not set beside another one,
    /// [`Error::Secret`] when the key file cannot be read, and [`Error::Value`] for a
    /// key file that does not hold the base64 of 32 bytes and for a time of 0.
    pub fn resolve(&self) -> Result<Option<ErasureSettings>, Error> {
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
        let file = self
            .key_file
            .as_deref()
            .ok_or_else(|| missing("erasure.key_file"))?;
        let keep = self
            .keep_numbers
            .ok_or_else(|| missing("erasure.keep_numbers"))?;
        if keep.is_zero() {
            return Err(Error::Value {
                key: String::from("erasure.keep_numbers"),
                rule: "it must be above 0",
            });
        }
        let key = read_secret_file("erasure.key", file)?;
        let key = SealingKey::from_base64(key.expose_secret()).map_err(|KeyFormatError| {
            Error::Value {
                key: String::from("erasure.key_file"),
                rule: "the file holds the base64 of exactly 32 bytes",
            }
        })?;
        Ok(Some(ErasureSettings {
            journal,
            key,
            keep: keep.get(),
        }))
    }
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use super::{Erasure, Span};
    use crate::config::error::Error;

    #[test]
    fn without_the_section_there_is_no_journal() {
        assert!(Erasure::default().resolve().expect("it resolves").is_none());
    }

    #[test]
    fn a_key_alone_is_refused_and_the_missing_one_is_named() {
        let whole = Erasure {
            journal: Some(PathBuf::from("/journal")),
            key_file: Some(PathBuf::from("/key")),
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
                    keep_numbers: None,
                    ..whole.clone()
                },
                "erasure.keep_numbers",
            ),
        ] {
            let refused = without.resolve();
            assert!(
                matches!(&refused, Err(Error::Missing { key }) if key == named),
                "{refused:?}"
            );
        }
        let zero = Erasure {
            keep_numbers: Some(Span::from_secs(0)),
            ..whole
        };
        assert!(matches!(zero.resolve(), Err(Error::Value { .. })));
    }
}
