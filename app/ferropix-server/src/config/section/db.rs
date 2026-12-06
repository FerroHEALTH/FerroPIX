// SPDX-FileCopyrightText: Cadasto B.V.
// SPDX-License-Identifier: BUSL-1.1

//! The `[db]` section: the PostgreSQL connection, the pool, the migration
//! switch and the sealing key. No specification governs the store: our own
//! design.

use std::fmt;
use std::path::PathBuf;
use std::str::FromStr as _;
use std::sync::Arc;

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use secrecy::{ExposeSecret, SecretBox};

use serde::{Deserialize, Serialize};
use sqlx::postgres::PgConnectOptions;

use ferrohealth_config::libpq::{self, SslMode, Transport, TransportError, judge_transport};
use ferrohealth_secret::file::read_secret_file;
use ferrohealth_secret::secret_url::SecretUrl;

use crate::config::error::Error;
use crate::config::{Profile, secret};

/// The `[db]` section as written.
#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(default, deny_unknown_fields)]
pub struct Db {
    /// The PostgreSQL connection URL, which may carry a password; refused
    /// under production, where `url_file` names it.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub url: Option<SecretUrl>,
    /// The file holding the connection URL.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub url_file: Option<PathBuf>,
    /// The most connections the pool holds.
    pub pool_size: u32,
    /// Whether `serve` applies the pending migrations at start.
    pub migrate: bool,
    /// The file holding the key the identifier values are sealed under.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub data_key_file: Option<PathBuf>,
    /// Whether `profile = "production"` accepts a URL to a host on the
    /// network whose `sslmode` does not verify the server's certificate and
    /// host name; the start then warns, naming the mode.
    pub unverified_transport: bool,
}

impl Default for Db {
    fn default() -> Self {
        Self {
            url: None,
            url_file: None,
            pool_size: 10,
            migrate: true,
            data_key_file: None,
            unverified_transport: false,
        }
    }
}

/// The `[db]` section, resolved, with both secrets read.
#[derive(Debug, Clone)]
pub struct DbSettings {
    /// The PostgreSQL connection URL.
    pub url: SecretUrl,
    /// The most connections the pool holds.
    pub pool_size: u32,
    /// Whether `serve` applies the pending migrations at start.
    pub migrate: bool,
    /// The sealing key the identifier values are sealed under.
    pub data_key: SealingKey,
    /// The `sslmode` short of `verify-full` that `unverified_transport`
    /// accepted under production, which the start warns about.
    pub unverified: Option<&'static str>,
}

impl Db {
    /// Resolves the section under `profile`, reading both secret files.
    ///
    /// # Errors
    /// Returns every [`Error`] of [`secret()`] for the URL,
    /// [`Error::Missing`] for an unset URL or key file, [`Error::Value`] for a
    /// URL that is not `postgres://` or `postgresql://` or a pool of 0, and
    /// [`Error::Secret`] when the key file cannot be read or is empty,
    /// [`Error::Value`] for a key file that does not hold the base64 of 32
    /// bytes, and, under production, [`Error::Value`] for a URL the driver
    /// does not read and [`Error::UnverifiedDatabase`] for an `sslmode` that
    /// does not verify a host on the network, unless `unverified_transport`
    /// accepts it.
    pub fn resolve(&self, profile: Profile) -> Result<DbSettings, Error> {
        let url: SecretUrl = secret(
            "db.url",
            self.url.clone(),
            self.url_file.as_deref(),
            profile,
        )?
        .ok_or_else(|| Error::Missing {
            key: String::from("db.url"),
        })?;
        // NOTE: no specification governs this: our own design; the URL form of
        // a libpq connection string, which names its scheme.
        if !(url.expose().starts_with("postgres://") || url.expose().starts_with("postgresql://")) {
            return Err(Error::Value {
                key: String::from("db.url"),
                rule: "a postgres:// or postgresql:// URL",
            });
        }
        let unverified = match profile {
            Profile::Production => transport(&url, self.unverified_transport)?,
            Profile::Development => None,
        };
        if self.pool_size == 0 {
            return Err(Error::Value {
                key: String::from("db.pool_size"),
                rule: "it must be above 0",
            });
        }
        let key_file = self
            .data_key_file
            .as_deref()
            .ok_or_else(|| Error::Missing {
                key: String::from("db.data_key_file"),
            })?;
        let data_key = read_secret_file("db.data_key", key_file)?;
        let data_key =
            SealingKey::from_base64(data_key.expose_secret()).map_err(|KeyFormatError| {
                Error::Value {
                    key: String::from("db.data_key_file"),
                    rule: "the file holds the base64 of exactly 32 bytes",
                }
            })?;
        Ok(DbSettings {
            url,
            pool_size: self.pool_size,
            migrate: self.migrate,
            data_key,
            unverified,
        })
    }
}

impl DbSettings {
    /// Warns, naming the `sslmode`, when `unverified_transport` accepted a
    /// connection that does not verify the server.
    pub fn warn_unverified(&self) {
        if let Some(mode) = self.unverified {
            tracing::warn!(
                sslmode = mode,
                "db.unverified_transport accepts a database connection that does not verify the server's certificate and host name"
            );
        }
    }
}

/// Returns the `sslmode` of `url` that `accepted` lets through under
/// production, `None` when the connection verifies the server or reaches no
/// network, by the family's transport rule, which judges a `hostaddr` in
/// place of its `host`.
fn transport(url: &SecretUrl, accepted: bool) -> Result<Option<&'static str>, Error> {
    let unreadable = || Error::Value {
        key: String::from("db.url"),
        rule: "a URL the PostgreSQL driver reads",
    };
    // NOTE: the driver's parse error may quote the URL, password included, so only the key is named.
    PgConnectOptions::from_str(url.expose()).map_err(|_unread| unreadable())?;
    match judge_transport("db.url", url, libpq::Profile::Production, accepted) {
        Ok(Transport::Accepted { mode, .. }) => Ok(Some(spelled(mode))),
        Ok(_verified_or_local) => Ok(None),
        Err(source @ TransportError::Unverified { .. }) => {
            Err(Error::UnverifiedDatabase { source })
        }
        Err(_unreadable) => Err(unreadable()),
    }
}

/// The `sslmode` the driver connects with: the one the URL names, or
/// `prefer`, the driver's default for a URL that names none.
fn spelled(mode: Option<SslMode>) -> &'static str {
    mode.map_or("prefer", SslMode::as_str)
}

/// The length of the sealing key in bytes.
pub const KEY_LEN: usize = 32;

/// The sealing key is not the base64 of 32 bytes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
#[error("the sealing key is not the base64 of exactly 32 bytes")]
pub struct KeyFormatError;

/// The 32-byte sealing key, as the key file holds it: its base64, trimmed.
///
/// It renders as `***` through `Debug`, and its bytes are zeroed on drop.
#[derive(Clone)]
pub struct SealingKey(Arc<SecretBox<[u8; KEY_LEN]>>);

impl SealingKey {
    /// Reads a key from the base64 text of its 32 bytes.
    ///
    /// A key is made with `openssl rand -base64 32`.
    ///
    /// # Examples
    ///
    /// ```
    /// use ferropix_server::config::section::db::SealingKey;
    ///
    /// let key = SealingKey::from_base64("AAECAwQFBgcICQoLDA0ODxAREhMUFRYXGBkaGxwdHh8=")?;
    /// assert_eq!(format!("{key:?}"), "SealingKey(***)");
    /// assert!(SealingKey::from_base64("too short").is_err());
    /// # Ok::<(), ferropix_server::config::section::db::KeyFormatError>(())
    /// ```
    ///
    /// # Errors
    /// Returns [`KeyFormatError`] when `text` is not standard padded base64 or
    /// does not decode to exactly 32 bytes.
    pub fn from_base64(text: &str) -> Result<Self, KeyFormatError> {
        // NOTE: no specification governs this: our own design; the decoder's
        // error names the offending byte, which is key material, so it is dropped.
        let decoded = SecretBox::new(Box::new(
            STANDARD.decode(text.trim()).ok().ok_or(KeyFormatError)?,
        ));
        let bytes = <[u8; KEY_LEN]>::try_from(decoded.expose_secret().as_slice())
            .ok()
            .ok_or(KeyFormatError)?;
        Ok(Self(Arc::new(SecretBox::new(Box::new(bytes)))))
    }

    /// Returns the bytes, for the derivations of the store's sealing.
    pub(crate) fn bytes(&self) -> &[u8; KEY_LEN] {
        self.0.expose_secret()
    }
}

impl fmt::Debug for SealingKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("SealingKey(***)")
    }
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use super::Db;
    use crate::config::Profile;
    use crate::config::error::Error;
    use ferrohealth_config::libpq::{SslMode, TransportError};
    use ferrohealth_secret::secret_url::SecretUrl;

    /// A sealing key made for the tests: the base64 of 32 bytes of `A`.
    const TEST_KEY: &str = "QUFBQUFBQUFBQUFBQUFBQUFBQUFBQUFBQUFBQUFBQUE=";

    fn db(url: &str, key: &Path) -> Db {
        Db {
            url: Some(SecretUrl::new(url)),
            data_key_file: Some(key.to_path_buf()),
            ..Db::default()
        }
    }

    #[test]
    fn a_url_of_another_scheme_a_zero_pool_and_a_missing_key_file_are_refused() {
        let directory = tempfile::tempdir().expect("a temporary directory");
        let key = directory.path().join("key");
        std::fs::write(&key, TEST_KEY).expect("the fixture is written");
        db("postgres://db.invalid/pix", &key)
            .resolve(Profile::Development)
            .expect("a PostgreSQL URL resolves");
        let error = db("mysql://db.invalid/pix", &key)
            .resolve(Profile::Development)
            .expect_err("only PostgreSQL is a store");
        assert!(matches!(error, Error::Value { .. }), "{error:?}");
        let mut zero = db("postgres://db.invalid/pix", &key);
        zero.pool_size = 0;
        assert!(matches!(
            zero.resolve(Profile::Development),
            Err(Error::Value { .. })
        ));
        let mut keyless = db("postgres://db.invalid/pix", &key);
        keyless.data_key_file = None;
        assert!(matches!(
            keyless.resolve(Profile::Development),
            Err(Error::Missing { .. })
        ));
        let unset = Db {
            data_key_file: Some(key.clone()),
            ..Db::default()
        };
        assert!(matches!(
            unset.resolve(Profile::Development),
            Err(Error::Missing { .. })
        ));
    }

    #[test]
    fn a_bare_url_is_refused_under_production_and_its_file_is_taken() {
        let directory = tempfile::tempdir().expect("a temporary directory");
        let key = directory.path().join("key");
        std::fs::write(&key, TEST_KEY).expect("the fixture is written");
        let error = db("postgres://u:Qz7pw@db.invalid/pix", &key)
            .resolve(Profile::Production)
            .expect_err("production takes the URL from its file");
        assert!(
            matches!(&error, Error::InlineSecret { key } if key == "db.url"),
            "{error:?}"
        );
        assert!(!error.to_string().contains("Qz7pw"), "{error}");
        let url = directory.path().join("url");
        std::fs::write(
            &url,
            "postgres://u:Qz7pw@db.invalid/pix?sslmode=verify-full\n",
        )
        .expect("the fixture is written");
        let from_file = Db {
            url_file: Some(url),
            data_key_file: Some(key),
            ..Db::default()
        }
        .resolve(Profile::Production)
        .expect("the URL file resolves");
        assert_eq!(
            "postgres://***@db.invalid/pix?***",
            from_file.url.to_string()
        );
        assert!(!format!("{from_file:?}").contains("Qz7pw"));
        assert!(!format!("{from_file:?}").contains(TEST_KEY));
    }

    /// Asserts that `error` is FerroPIX's refusal over the shared rule's
    /// refusal of `db.url` with `mode`, and that no rendering shows the
    /// password.
    fn assert_refused(error: &Error, mode: Option<SslMode>, url: &str) {
        let Error::UnverifiedDatabase { source } = error else {
            panic!("{url}: {error:?}");
        };
        assert_eq!(
            &TransportError::Unverified {
                key: String::from("db.url"),
                mode,
            },
            source,
            "{url}"
        );
        let line = ferrohealth_server::run::chain(error);
        assert!(
            line.starts_with(
                "profile = \"production\" refuses the database transport; db.unverified_transport = true accepts it with a warning at the start: "
            ),
            "{line}"
        );
        assert!(line.ends_with(&source.to_string()), "{line}");
        assert!(!line.contains("Qz7pw"), "{line}");
        assert!(!format!("{error:?}").contains("Qz7pw"), "{error:?}");
    }

    /// The section reading `url` from its file under `directory`, with the
    /// sealing key at `key`.
    fn db_file(directory: &Path, url: &str, key: &Path) -> Db {
        let file = directory.join("url");
        std::fs::write(&file, url).expect("the fixture is written");
        Db {
            url_file: Some(file),
            data_key_file: Some(key.to_path_buf()),
            ..Db::default()
        }
    }

    #[test]
    fn production_refuses_every_sslmode_that_does_not_verify_a_host_on_the_network() {
        let directory = tempfile::tempdir().expect("a temporary directory");
        let key = directory.path().join("key");
        std::fs::write(&key, TEST_KEY).expect("the fixture is written");
        for (query, named) in [
            ("?sslmode=disable", Some(SslMode::Disable)),
            ("?sslmode=allow", Some(SslMode::Allow)),
            ("?sslmode=prefer", Some(SslMode::Prefer)),
            ("", None),
            ("?sslmode=require", Some(SslMode::Require)),
            ("?sslmode=verify-ca", Some(SslMode::VerifyCa)),
        ] {
            let url = format!("postgres://pix:Qz7pw@db.example.org/pix{query}");
            let section = db_file(directory.path(), &url, &key);
            let error = section
                .resolve(Profile::Production)
                .expect_err("the mode is refused");
            assert_refused(&error, named, &url);
            let developed = section
                .resolve(Profile::Development)
                .expect("development takes any mode");
            assert_eq!(None, developed.unverified);
        }
    }

    #[test]
    fn production_accepts_verify_full_a_loopback_host_and_a_unix_socket() {
        let directory = tempfile::tempdir().expect("a temporary directory");
        let key = directory.path().join("key");
        std::fs::write(&key, TEST_KEY).expect("the fixture is written");
        for url in [
            "postgres://pix@db.example.org/pix?sslmode=verify-full",
            "postgres://pix@db.example.org/pix?sslmode=verify-full&sslrootcert=/run/secrets/db-root.pem",
            "postgres://pix@127.0.0.1:5432/pix?sslmode=disable",
            "postgres://pix@[::1]:5432/pix",
            "postgres://pix@localhost/pix?sslmode=require",
            "postgres://pix@%2Frun%2Fpostgresql/pix",
            "postgres://pix@db.example.org/pix?host=/run/postgresql",
        ] {
            let settings = db_file(directory.path(), url, &key)
                .resolve(Profile::Production)
                .unwrap_or_else(|error| panic!("{url} is accepted: {error:?}"));
            assert_eq!(None, settings.unverified, "{url}");
        }
    }

    #[test]
    fn production_judges_a_hostaddr_in_place_of_a_loopback_host() {
        let directory = tempfile::tempdir().expect("a temporary directory");
        let key = directory.path().join("key");
        std::fs::write(&key, TEST_KEY).expect("the fixture is written");
        for (url, named) in [
            (
                "postgres://pix:Qz7pw@localhost/pix?hostaddr=192.0.2.10&sslmode=require",
                Some(SslMode::Require),
            ),
            (
                "postgres://pix:Qz7pw@127.0.0.1/pix?hostaddr=192.0.2.10",
                None,
            ),
        ] {
            let error = db_file(directory.path(), url, &key)
                .resolve(Profile::Production)
                .expect_err("the connection crosses the network to the hostaddr");
            assert_refused(&error, named, url);
        }
        let settings = db_file(
            directory.path(),
            "postgres://pix@db.example.org/pix?hostaddr=127.0.0.1&sslmode=disable",
            &key,
        )
        .resolve(Profile::Production)
        .expect("a loopback hostaddr crosses no network");
        assert_eq!(None, settings.unverified);
    }

    #[test]
    fn unverified_transport_accepts_a_weaker_mode_and_the_start_warns_naming_it() {
        let directory = tempfile::tempdir().expect("a temporary directory");
        let key = directory.path().join("key");
        std::fs::write(&key, TEST_KEY).expect("the fixture is written");
        let mut section = db_file(
            directory.path(),
            "postgres://pix@postgres:5432/pix?sslmode=require",
            &key,
        );
        section.unverified_transport = true;
        let settings = section
            .resolve(Profile::Production)
            .expect("the switch accepts the mode");
        assert_eq!(Some("require"), settings.unverified);
        let written = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
        let sink = std::sync::Arc::clone(&written);
        let subscriber = tracing_subscriber::fmt()
            .with_ansi(false)
            .with_writer(move || Sink(std::sync::Arc::clone(&sink)))
            .finish();
        tracing::subscriber::with_default(subscriber, || settings.warn_unverified());
        let log = String::from_utf8(written.lock().expect("the log").clone()).expect("UTF-8");
        assert!(log.contains("WARN"), "{log}");
        assert!(log.contains("sslmode=\"require\""), "{log}");
        let verified = db_file(
            directory.path(),
            "postgres://pix@db.example.org/pix?sslmode=verify-full",
            &key,
        );
        let verified = Db {
            unverified_transport: true,
            ..verified
        }
        .resolve(Profile::Production)
        .expect("verify-full resolves");
        assert_eq!(None, verified.unverified, "nothing to warn about");
    }

    /// A log writer into a shared buffer.
    struct Sink(std::sync::Arc<std::sync::Mutex<Vec<u8>>>);

    impl std::io::Write for Sink {
        fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
            self.0.lock().expect("the log").extend_from_slice(bytes);
            Ok(bytes.len())
        }

        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }

    #[test]
    fn a_key_file_that_is_not_the_base64_of_32_bytes_is_refused() {
        let directory = tempfile::tempdir().expect("a temporary directory");
        let key = directory.path().join("key");
        for text in [
            "a-key-that-is-no-base64",
            "QUFBQQ==",
            "QUFBQUFBQUFBQUFBQUFBQUFBQUFBQUFBQUFBQUFBQUFB",
        ] {
            std::fs::write(&key, text).expect("the fixture is written");
            let error = db("postgres://db.invalid/pix", &key)
                .resolve(Profile::Development)
                .expect_err("the key is refused");
            assert!(
                matches!(&error, Error::Value { key, .. } if key == "db.data_key_file"),
                "{error:?}"
            );
            assert!(!error.to_string().contains(text), "{error}");
        }
    }
}
