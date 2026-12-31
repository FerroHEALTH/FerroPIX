// SPDX-FileCopyrightText: Cadasto B.V.
// SPDX-License-Identifier: BUSL-1.1

//! The cross-reference store: schema `pix` in PostgreSQL 18 or newer.
//!
//! [`schema`] holds the embedded migration set, [`gate`] the boot gate that
//! refuses a role able to read a schema beside `pix`, [`seal`] the sealing of
//! identifier values, [`key`] the check that the configured key is the one the
//! store was written under, [`seed`] the `[[domain]]` seed, [`record`] the
//! source records found by their identifier, [`identifier`] the rule each
//! domain's values are normalised by, [`held`] the identifiers a person holds
//! where a domain gives it one, [`label`] its confidentiality, [`xref`] the cross-reference a PIX query
//! reads, [`estimate`] the field frequencies `matching estimate` reads,
//! [`reseal`] the key rotation and [`indicator`] the readiness
//! indicator.
//! [`Store::start`] runs them in the order a job needs.
//!
//! PIXm fixes what the store must answer and what the feed does to it (PIXm
//! 3.1.0 §2:3.83.4.1.3, §2:3.104.4.1.3, §2:3.104.4.2.3, §2:3.104.4.3.3); no
//! specification governs how it is stored: our own design
//! (`docs/architecture.md` §4).

pub mod blocking;
pub mod channel_header;
pub mod demographics;
pub mod ending;
pub mod estimate;
pub mod evidence;
pub mod features;
pub mod gate;
pub mod held;
pub mod identifier;
pub mod indicator;
pub mod key;
pub mod label;
pub mod outbox;
pub mod pseudonym;
pub mod record;
pub mod reseal;
pub mod schema;
pub mod seal;
pub mod seed;
pub mod server_version;
pub mod shared_number;
pub mod subscriber;
pub mod subscription;
pub mod unconfirmed;
pub mod xref;

use std::error::Error;
use std::fmt;
use std::str::FromStr as _;

use sqlx::PgPool;
use sqlx::postgres::{PgConnectOptions, PgPoolOptions};

use crate::config::section::db::DbSettings;
use crate::config::section::domain::DomainSeed;
use crate::feed::erase::journal::Journal;
use crate::matching::features::FeaturesError;
use crate::store::seal::{KeyId, SealError, Sealer};

/// The `application_name` every connection reports, so an operator finds the
/// server's sessions in `pg_stat_activity`.
const APPLICATION_NAME: &str = "ferropix";

/// How long a pooled connection sits unused before its next checkout pings it.
///
/// A loaded server sends no ping, and a quiet one pays one round trip for a
/// connection idle that long, so a session the database cut while nobody
/// used it is replaced before a request gets it. No specification governs
/// connection handling: our own design.
pub const IDLE_PROBE: std::time::Duration = std::time::Duration::from_secs(1);

/// A pool of connections to the store, with the keys of its sealing.
#[derive(Debug, Clone)]
pub struct Store {
    /// The connection pool.
    pool: PgPool,
    /// The keys the configured sealing key yields.
    sealer: std::sync::Arc<Sealer>,
    /// What a change to a person is announced with, while PMIR is on.
    feed: Option<std::sync::Arc<subscription::FeedSettings>>,
    /// What a cross-reference change is notified with, while HL7 v2
    /// consumers are configured.
    consumers: Option<std::sync::Arc<outbox::Notifying>>,
    /// The journal of erasures, while one is kept, with what finds an erased number.
    journal: Option<Journal>,
    /// The id of each identifier domain a PIX query read, by system.
    domain_ids: std::sync::Arc<xref::DomainIds>,
    /// The identifier domains a feed reads, checked by each feed.
    domains: std::sync::Arc<record::DomainCache>,
}

/// The job a store is started for, which decides the steps it runs.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Job {
    /// `serve`: the boot gate, then the migrations and the features' refill
    /// unless `[db] migrate = false`, which checks the features instead, the
    /// key check and the seed.
    Serve,
    /// `db migrate`: the migrations, the features' refill, the key check and
    /// the seed, as the role the migrations run under, which the boot gate
    /// does not hold to `pix`.
    Migrate,
}

impl Store {
    /// Connects to the store `db` names and runs the steps `job` needs.
    ///
    /// # Errors
    /// Returns [`StoreError::Url`] for a URL the driver refuses,
    /// [`StoreError::Connect`] when no connection opens, every refusal of
    /// [`server_version::check`], [`gate::check`], [`schema::apply`],
    /// [`schema::check`], [`features::refill`], [`features::check`],
    /// [`key::verify`], [`channel_header::seal_plain`] and
    /// [`seed::apply`], and [`StoreError::Seal`] when the keys cannot be
    /// derived.
    pub async fn start(
        db: &DbSettings,
        domains: &[DomainSeed],
        job: Job,
    ) -> Result<Self, StoreError> {
        let store = Self::connect(db).await?;
        server_version::check(&store).await?;
        if job == Job::Serve {
            gate::check(&store).await?;
        }
        if job == Job::Migrate || db.migrate {
            schema::apply(&store).await?;
            features::refill(store.pool(), features::BATCH).await?;
        } else {
            schema::check(&store).await?;
            features::check(store.pool()).await?;
        }
        key::verify(&store).await?;
        channel_header::seal_plain(&store).await?;
        seed::apply(&store, domains).await?;
        Ok(store)
    }

    /// Connects to the store `db` names, and runs nothing.
    ///
    /// # Errors
    /// Returns [`StoreError::Url`] for a URL the driver refuses,
    /// [`StoreError::Connect`] when no connection opens and
    /// [`StoreError::Seal`] when the keys cannot be derived.
    pub async fn connect(db: &DbSettings) -> Result<Self, StoreError> {
        db.warn_unverified();
        let (options, pool) = Self::options(db)?;
        let pool = pool
            .connect_with(options)
            .await
            .map_err(|source| StoreError::Connect(DbFailure(source)))?;
        Self::over(pool, db)
    }

    /// Returns a store over `db` whose connections open on first use, and
    /// runs nothing: a statement fails as a refused connection does.
    ///
    /// It serves a router whose routes may never reach the database, such as
    /// the guard's tests; `serve` uses [`Store::start`].
    ///
    /// # Errors
    /// Returns [`StoreError::Url`] for a URL the driver refuses and
    /// [`StoreError::Seal`] when the keys cannot be derived.
    pub fn lazy(db: &DbSettings) -> Result<Self, StoreError> {
        let (options, pool) = Self::options(db)?;
        Self::over(pool.connect_lazy_with(options), db)
    }

    /// Returns the connection options `db` names and the pool it sizes.
    fn options(db: &DbSettings) -> Result<(PgConnectOptions, PgPoolOptions), StoreError> {
        let options = PgConnectOptions::from_str(db.url.expose())
            .map_err(|source| StoreError::Url(DbFailure(source)))?
            .application_name(APPLICATION_NAME);
        Ok((options, pool_options(db)))
    }

    /// Returns the store over `pool`, sealing under the keys `db`'s data key
    /// yields.
    fn over(pool: PgPool, db: &DbSettings) -> Result<Self, StoreError> {
        let sealer = Sealer::new(&db.data_key)?;
        Ok(Self {
            pool,
            sealer: std::sync::Arc::new(sealer),
            feed: None,
            consumers: None,
            journal: None,
            domain_ids: std::sync::Arc::default(),
            domains: std::sync::Arc::default(),
        })
    }

    /// Returns the connection pool.
    #[must_use]
    pub fn pool(&self) -> &PgPool {
        &self.pool
    }

    /// Opens a read-only transaction that sees one snapshot of the store, its
    /// isolation set by the statement that begins it, so a read pays no
    /// round trip for a `SET TRANSACTION` of its own (PostgreSQL 19, `BEGIN`).
    /// No specification governs a read's transaction: our own design.
    ///
    /// # Errors
    /// Returns the driver's error when no connection is acquired or the
    /// transaction cannot begin.
    pub async fn snapshot(
        &self,
    ) -> Result<sqlx::Transaction<'static, sqlx::Postgres>, sqlx::Error> {
        self.pool
            .begin_with("BEGIN ISOLATION LEVEL REPEATABLE READ, READ ONLY")
            .await
    }

    /// Returns the id of each identifier domain a PIX query read, by system.
    #[must_use]
    pub fn domain_ids(&self) -> &xref::DomainIds {
        &self.domain_ids
    }

    /// Returns the identifier domains a feed reads, as this server keeps them.
    #[must_use]
    pub fn domains(&self) -> &record::DomainCache {
        &self.domains
    }

    /// Returns this store announcing every change to a person as an ITI-93
    /// message to each matching subscription, under `settings`.
    #[must_use]
    pub fn with_feed(mut self, settings: subscription::FeedSettings) -> Self {
        self.feed = Some(std::sync::Arc::new(settings));
        self
    }

    /// Returns what the store announces changes with, `None` while PMIR is
    /// off.
    #[must_use]
    pub fn feed(&self) -> Option<&subscription::FeedSettings> {
        self.feed.as_deref()
    }

    /// Returns this store notifying every cross-reference change as an
    /// ITI-10 message to each consumer it concerns, under `consumers`.
    #[must_use]
    pub fn with_consumers(mut self, consumers: outbox::Notifying) -> Self {
        self.consumers = Some(std::sync::Arc::new(consumers));
        self
    }

    /// Returns this store erasing records with their lines in `journal`, and refusing each
    /// number that was erased.
    #[must_use]
    pub fn with_journal(mut self, journal: Journal) -> Self {
        self.journal = Some(journal);
        self
    }

    /// Returns the journal of erasures, `None` while none is kept.
    pub(crate) fn journal(&self) -> Option<&Journal> {
        self.journal.as_ref()
    }

    /// Returns what the store notifies changes with, `None` while no HL7 v2
    /// consumer is configured.
    #[must_use]
    pub fn consumers(&self) -> Option<&outbox::Notifying> {
        self.consumers.as_deref()
    }

    /// Wakes the outbox sender once a transaction that announced a change
    /// has committed, so its messages leave without waiting for the
    /// sender's next look.
    pub fn announced(&self) {
        if let Some(feed) = &self.feed {
            feed.wake.now();
        }
        if let Some(consumers) = &self.consumers {
            consumers.wake.now();
        }
    }

    /// Returns the keys of the configured sealing key.
    #[must_use]
    pub fn sealer(&self) -> &Sealer {
        &self.sealer
    }

    /// Closes every connection of the pool.
    pub async fn close(&self) {
        self.pool.close().await;
    }
}

/// A store that cannot be started or a statement on it that failed.
///
/// No variant carries an identifier value or a demographic: a database
/// refusal keeps its SQLSTATE, its constraint and its message, and drops the
/// detail PostgreSQL fills with the row.
#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum StoreError {
    /// The driver refuses `db.url`.
    #[error("db.url is refused by the PostgreSQL driver")]
    Url(#[source] DbFailure),
    /// No connection to the store opens.
    #[error("cannot connect to the store")]
    Connect(#[source] DbFailure),
    /// The migration set cannot be applied.
    #[error("the migrations cannot be applied")]
    Migrate(#[source] sqlx::migrate::MigrateError),
    /// A server that does not migrate meets a store some migrations of its
    /// set have not been applied to.
    #[error("{missing} of the store's migrations are not applied; run ferropix db migrate")]
    MigrationsPending {
        /// The migrations of the set the store has not applied.
        missing: usize,
    },
    /// A statement on the store failed.
    #[error("a statement on the store failed")]
    Query(#[source] DbFailure),
    /// The store runs a PostgreSQL older than FerroPIX supports.
    #[error(
        "the store runs PostgreSQL server_version_num {found}, and FerroPIX needs {required} or newer"
    )]
    UnsupportedServer {
        /// The `server_version_num` the store reported.
        found: i32,
        /// [`server_version::MINIMUM`].
        required: i32,
    },
    /// The connected role is a superuser, which reads every schema.
    #[error(
        "the role {role} is a superuser, which reads every schema; connect as a role that owns pix alone"
    )]
    Superuser {
        /// The connected role.
        role: String,
    },
    /// The connected role holds `pg_read_all_data`, which reads every schema.
    #[error("the role {role} holds pg_read_all_data, which reads every schema")]
    ReadsAllData {
        /// The connected role.
        role: String,
    },
    /// The connected role can read a relation outside schema `pix`.
    #[error("the role {role} can read the {kind} {relation} outside schema pix")]
    ReadsOtherSchema {
        /// The connected role.
        role: String,
        /// What the relation is: a table, a view, a sequence.
        kind: String,
        /// The schema-qualified relation.
        relation: String,
    },
    /// The store's identifiers are written under a key other than the
    /// configured one.
    #[error(
        "the store's identifiers are written under key {stored}, and db.data_key_file holds key {configured}"
    )]
    KeyMismatch {
        /// The key the store names.
        stored: KeyId,
        /// The key the configuration holds.
        configured: KeyId,
    },
    /// A `db reseal` to another key has not finished.
    #[error("a db reseal from key {stored} to key {pending} has not finished; run it again")]
    ResealPending {
        /// The key the rows not yet resealed are written under.
        stored: KeyId,
        /// The key the reseal moves them to.
        pending: KeyId,
    },
    /// A stored domain names a kind the schema does not admit.
    #[error("the stored domain {system} names a kind the schema does not admit")]
    UnknownDomainKind {
        /// The domain's system.
        system: String,
    },
    /// A stored domain names an identifier type the schema does not admit.
    #[error("the stored domain {system} names an identifier type the schema does not admit")]
    UnknownIdentifierType {
        /// The domain's system.
        system: String,
    },
    /// A stored domain names a time zone that is no IANA name.
    #[error("the stored domain {system} names a time zone that is no IANA name")]
    UnknownTimeZone {
        /// The domain's system.
        system: String,
    },
    /// `db reseal` was given an old key the store is not written under.
    #[error("the store is written under key {stored}, and the old key is key {old}")]
    OldKeyUnknown {
        /// The key the store names.
        stored: KeyId,
        /// The old key `db reseal` was given.
        old: KeyId,
    },
    /// `db reseal` was given the configured key as the old one.
    #[error("the old key is the configured key; there is nothing to reseal")]
    SameKey,
    /// A sealed identifier cannot be sealed or opened.
    #[error("an identifier cannot be sealed or opened")]
    Seal(#[from] SealError),
    /// A record holds the most versions a version number counts.
    #[error("the record holds the most versions a version number counts")]
    VersionOverflow,
    /// A record head's scoring features cannot be written, are stale or do
    /// not read.
    #[error("a record head's scoring features cannot be used")]
    Features(#[from] FeaturesError),
    /// A head's stored demographics are no `Patient`.
    #[error("a record head's demographics cannot be read")]
    Demographics(#[from] demographics::DemographicsError),
    /// A score's stored evidence cannot be written or read.
    #[error("a score's stored evidence cannot be used")]
    Evidence(#[from] evidence::EvidenceError),
}

impl StoreError {
    /// Returns the database failure under this error, when it is one.
    #[must_use]
    pub fn database(&self) -> Option<&DbFailure> {
        match self {
            Self::Url(failure) | Self::Connect(failure) | Self::Query(failure) => Some(failure),
            _ => None,
        }
    }
}

impl From<sqlx::Error> for StoreError {
    fn from(source: sqlx::Error) -> Self {
        Self::Query(DbFailure(source))
    }
}

/// A failure the PostgreSQL driver reported, rendered without the data it
/// may carry.
///
/// PostgreSQL puts the values of the offending row in an error's detail
/// (`Key (…)=(…)`, `Failing row contains (…)`), which the driver's own
/// `Debug` shows. This type renders the SQLSTATE, the constraint, the table
/// and the message, and never the detail, through `Display` and `Debug`
/// alike, and stops the source chain at a database error for the same
/// reason. No specification governs this: our own design.
pub struct DbFailure(sqlx::Error);

impl DbFailure {
    /// Returns the SQLSTATE of a database refusal.
    #[must_use]
    pub fn code(&self) -> Option<String> {
        self.0
            .as_database_error()
            .and_then(|error| error.code().map(std::borrow::Cow::into_owned))
    }

    /// Returns the constraint a database refusal names.
    #[must_use]
    pub fn constraint(&self) -> Option<&str> {
        self.0
            .as_database_error()
            .and_then(|error| error.constraint())
    }
}

impl fmt::Display for DbFailure {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let Some(error) = self.0.as_database_error() else {
            return fmt::Display::fmt(&self.0, f);
        };
        write!(f, "the database refused the statement")?;
        if let Some(code) = error.code() {
            write!(f, " (SQLSTATE {code})")?;
        }
        if let Some(constraint) = error.constraint() {
            write!(f, " on the constraint {constraint}")?;
        } else if let Some(table) = error.table() {
            write!(f, " on the table {table}")?;
        }
        write!(f, ": {}", error.message())
    }
}

impl fmt::Debug for DbFailure {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "DbFailure({self})")
    }
}

impl Error for DbFailure {
    fn source(&self) -> Option<&(dyn Error + 'static)> {
        if self.0.as_database_error().is_some() {
            return None;
        }
        Some(&self.0)
    }
}

/// The pool `db` sizes, pinging only a connection idle for [`IDLE_PROBE`].
fn pool_options(db: &DbSettings) -> PgPoolOptions {
    PgPoolOptions::new()
        .max_connections(db.pool_size)
        // NOTE: sqlx 0.9 `PoolOptions::test_before_acquire` pings every checkout, one round
        // trip per request; only a connection idle past IDLE_PROBE is pinged here.
        .test_before_acquire(false)
        .before_acquire(|connection, meta| {
            Box::pin(async move {
                if meta.idle_for < IDLE_PROBE {
                    return Ok(true);
                }
                Ok(sqlx::Connection::ping(connection).await.is_ok())
            })
        })
}
