// SPDX-FileCopyrightText: Cadasto B.V.
// SPDX-License-Identifier: BUSL-1.1

//! Source records, found by their identifier in one domain.
//!
//! A source record is what one domain said about one patient: its
//! identifier in that domain and, version by version, the demographics the
//! feed carried, the elements of the PDQm Patient profile the Manager
//! accepts (PIXm 3.1.0 §2:3.104.4.1.2.1). The identifier is written as its
//! HMAC, and sealed in a sensitive domain, so the lookup PIXm needs (the
//! identifiers that match a source identifier, PIXm 3.1.0 §2:3.83.4.1.3) is
//! one probe of the `(domain_id, identifier_hmac)` index. No specification
//! governs the storage: our own design (`docs/architecture.md` §4.2).

use std::collections::BTreeSet;
use std::fmt;

use ferropix_operator_api::patient::IdentifierType;
use jiff::tz::{Offset, TimeZone};
use serde_json::value::RawValue;
use sqlx::postgres::PgRow;
use sqlx::{FromRow as _, PgConnection};
use uuid::Uuid;

use crate::config::section::domain::DomainKind;
use crate::matching::blocking::{self, Phonetic};
use crate::matching::features::{self, FEATURES_VERSION};
use crate::matching::subject::Subject;
use crate::store::StoreError;
use crate::store::blocking::unpacked_keys;
use crate::store::identifier::{self, Zone};
use crate::store::seal::{IdentifierValue, Sealer};
use crate::store::shared_number::Numbers;

/// The id of an identifier domain in the store.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct DomainId(Uuid);

impl DomainId {
    /// Returns the uuid.
    #[must_use]
    pub fn uuid(self) -> Uuid {
        self.0
    }

    /// Returns the id of the domain the store calls `uuid`.
    #[must_use]
    pub const fn from_uuid(uuid: Uuid) -> Self {
        Self(uuid)
    }
}

/// The id of a source record in the store.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct RecordId(Uuid);

impl RecordId {
    /// Returns the uuid.
    #[must_use]
    pub fn uuid(self) -> Uuid {
        self.0
    }

    /// Returns the id of the record the store calls `uuid`.
    #[must_use]
    pub const fn from_uuid(uuid: Uuid) -> Self {
        Self(uuid)
    }
}

/// The id of a person, the cross-reference: the FHIR `Patient.id` the face
/// serves (`docs/architecture.md` §6).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct PersonId(Uuid);

impl PersonId {
    /// Returns the uuid.
    #[must_use]
    pub fn uuid(self) -> Uuid {
        self.0
    }

    /// Returns the id of the person the store calls `uuid`.
    #[must_use]
    pub const fn from_uuid(uuid: Uuid) -> Self {
        Self(uuid)
    }
}

/// An identifier domain as the record functions need it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Domain {
    /// The domain's id.
    pub id: DomainId,
    /// The domain's system.
    pub system: String,
    /// What the domain's identifiers are.
    pub kind: DomainKind,
    /// Whether its identifier values are sealed at rest.
    pub sensitive: bool,
    /// Whether the domain is retired, so it answers as unknown.
    pub retired: bool,
    /// Whether the domain gives a person one identifier: an `authoritative`
    /// domain whose identifier type does.
    pub single: bool,
    /// The time zone its numbers' dates are days in, `None` when nobody named it.
    pub time_zone: Option<TimeZone>,
}

impl Domain {
    /// Returns the zone in which a date a message states of a number of this domain
    /// is a day: the domain's own, and else at the offset `sent` its message names.
    ///
    /// The domain leads, since an offset is that of the moment the message was sent
    /// and the clocks may change before the date. No specification governs this: our
    /// own design.
    #[must_use]
    pub fn zone(&self, sent: Option<Offset>) -> Option<Zone> {
        let named = self.time_zone.clone().map(Zone::Named);
        named.or_else(|| sent.map(Zone::Sent))
    }
}

/// Returns the domain of `domains` whose system is `system`, `None` for one the
/// store does not hold and for a retired one, which answers as unknown.
#[must_use]
pub fn in_use<'d>(domains: &'d [Domain], system: &str) -> Option<&'d Domain> {
    domains
        .iter()
        .find(|domain| domain.system == system && !domain.retired)
}

/// The channel a version arrived on.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Channel {
    /// The FHIR face: ITI-104.
    Fhir,
    /// The HL7 v2 face: ITI-8.
    V2,
    /// The PMIR feed: ITI-93.
    Pmir,
}

impl Channel {
    /// Returns the stored spelling.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Fhir => "fhir",
            Self::V2 => "v2",
            Self::Pmir => "pmir",
        }
    }
}

/// The demographics one version of a record carries: the JSON text of an
/// object, stored as `jsonb`.
///
/// Its `Debug` shows only the length of the text, so no name, birth date or
/// address reaches a log line.
#[derive(Clone)]
pub struct Demographics(Box<RawValue>);

impl Demographics {
    /// Reads the JSON text `json`, which the store holds to be an object.
    ///
    /// # Errors
    /// Returns the parser's error, which names a line and a column and
    /// quotes nothing, when `json` is not JSON.
    pub fn from_json(json: String) -> Result<Self, serde_json::Error> {
        RawValue::from_string(json).map(Self)
    }

    /// Returns the JSON text, for the one place it is used.
    ///
    /// Never log or format the result.
    #[must_use]
    pub fn expose(&self) -> &str {
        self.0.get()
    }
}

impl fmt::Debug for Demographics {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Demographics(*** {} bytes)", self.0.get().len())
    }
}

/// Reads the domain whose system is `system`.
///
/// # Errors
/// Returns [`StoreError::Query`] when the statement fails, and
/// [`StoreError::UnknownDomainKind`] for a kind the schema does not admit.
pub async fn domain<'c, E>(executor: E, system: &str) -> Result<Option<Domain>, StoreError>
where
    E: sqlx::PgExecutor<'c>,
{
    let row: Option<DomainRow> = sqlx::query_as(
        "SELECT id, system, kind, sensitive, retired_at IS NOT NULL, identifier_type, time_zone
         FROM pix.identifier_domain WHERE system = $1",
    )
    .bind(system)
    .fetch_optional(executor)
    .await?;
    row.map(read_domain).transpose()
}

/// Reads every domain the store holds, retired ones included, by system.
///
/// # Errors
/// Returns [`StoreError::Query`] when the statement fails, and
/// [`StoreError::UnknownDomainKind`] for a kind the schema does not admit.
pub async fn domains<'c, E>(executor: E) -> Result<Vec<Domain>, StoreError>
where
    E: sqlx::PgExecutor<'c>,
{
    let rows: Vec<DomainRow> = sqlx::query_as(
        "SELECT id, system, kind, sensitive, retired_at IS NOT NULL, identifier_type, time_zone
         FROM pix.identifier_domain ORDER BY system",
    )
    .fetch_all(executor)
    .await?;
    rows.into_iter().map(read_domain).collect()
}

/// A domain row: id, system, kind, sensitive, retired, identifier type, time zone.
type DomainRow = (Uuid, String, String, bool, bool, String, Option<String>);

/// The fingerprint of every domain row the store holds, and of the numbers
/// many persons hold.
///
/// It is an MD5 over each row's id, system, kind, sensitive flag,
/// retirement, identifier type and time zone, in system order, then the count and the
/// latest of `pix.shared_number`. A statement that reads
/// it beside its own work tells whether the domains a server keeps are still
/// the store's.
pub const DOMAINS_FINGERPRINT: &str = "((SELECT md5(coalesce(string_agg(concat_ws('|', id, system, kind, \
     sensitive, retired_at IS NOT NULL, identifier_type, time_zone), ',' ORDER BY system), '')) FROM pix.identifier_domain) \
     || (SELECT concat('|', count(*), '|', max(seq)) FROM pix.shared_number))";

/// Every domain the store holds, as [`domains`] reads them, with the
/// [`DOMAINS_FINGERPRINT`] they were read under.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Domains {
    /// The fingerprint of the rows read.
    pub fingerprint: String,
    /// The domains, by system.
    pub list: Vec<Domain>,
    /// The ids of the `local` domains, which the scorer compares a record's
    /// identifiers in.
    pub local: BTreeSet<Uuid>,
    /// Which numbers say who a record is about.
    pub numbers: Numbers,
}

/// The domains a server keeps between feeds (#1078).
///
/// A feed checks them against the store's [`DOMAINS_FINGERPRINT`] in a
/// statement it sends anyway, and reads them again when the store's moved, so
/// a domain another server added, retired or changed is seen by the feed after
/// its change as when each feed read them. No specification governs the cache:
/// our own design.
#[derive(Debug, Default)]
pub struct DomainCache(std::sync::RwLock<Option<std::sync::Arc<Domains>>>);

impl DomainCache {
    /// Returns the domains kept, `None` before the first read.
    #[must_use]
    pub fn cached(&self) -> Option<std::sync::Arc<Domains>> {
        self.0
            .read()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone()
    }

    /// Reads the domains in `connection` and keeps them.
    ///
    /// # Errors
    /// Returns what [`domains_seen`] returns.
    pub async fn read(
        &self,
        connection: &mut PgConnection,
    ) -> Result<std::sync::Arc<Domains>, StoreError> {
        let domains = std::sync::Arc::new(domains_seen(connection).await?);
        *self
            .0
            .write()
            .unwrap_or_else(std::sync::PoisonError::into_inner) =
            Some(std::sync::Arc::clone(&domains));
        Ok(domains)
    }
}

/// Reads every domain the store holds with their fingerprint, in one
/// statement.
///
/// # Errors
/// Returns [`StoreError::Query`] when the statement fails, and
/// [`StoreError::UnknownDomainKind`] for a kind the schema does not admit.
pub async fn domains_seen(connection: &mut PgConnection) -> Result<Domains, StoreError> {
    type Row = (
        String,
        Option<Uuid>,
        Option<String>,
        Option<String>,
        Option<bool>,
        Option<bool>,
        Option<String>,
        Option<Vec<u8>>,
        Option<String>,
    );
    let mut first: Option<(String, Option<Vec<u8>>)> = None;
    let mut list: Result<Vec<Domain>, StoreError> = Ok(Vec::new());
    // Each row is read as it comes, so none is kept beside the domain it names.
    sqlx::query(sqlx::AssertSqlSafe(format!(
        "SELECT f.fingerprint, d.id, d.system, d.kind, d.sensitive, d.retired_at IS NOT NULL,
                d.identifier_type, f.shared, d.time_zone
         FROM (SELECT {DOMAINS_FINGERPRINT} AS fingerprint,
                      (SELECT string_agg(uuid_send(domain_id) || identifier_hmac, ''::bytea)
                       FROM pix.shared_number) AS shared) AS f
         LEFT JOIN pix.identifier_domain d ON true
         ORDER BY d.system"
    )))
    .try_map(|row: PgRow| {
        let (fingerprint, id, system, kind, sensitive, retired, identifier_type, shared, time_zone) =
            Row::from_row(&row)?;
        first.get_or_insert((fingerprint, shared));
        // NOTE: no specification governs this: our own design; the one row of a store
        // with no domain holds the fingerprint alone, and names no domain.
        if let (Some(id), Some(system), Some(kind), Some(sensitive), Some(retired), Some(of)) =
            (id, system, kind, sensitive, retired, identifier_type)
            && let Ok(domains) = &mut list
        {
            match read_domain((id, system, kind, sensitive, retired, of, time_zone)) {
                Ok(domain) => domains.push(domain),
                Err(error) => list = Err(error),
            }
        }
        Ok(())
    })
    .fetch_all(&mut *connection)
    .await?;
    let list = list?;
    let (fingerprint, shared) = first.ok_or(sqlx::Error::RowNotFound)?;
    let shared = unpacked_keys(shared.as_deref()).collect::<Result<_, _>>()?;
    let local = local_domains(&list);
    let numbers = Numbers::new(single_domains(&list), shared);
    Ok(Domains {
        fingerprint,
        list,
        local,
        numbers,
    })
}

/// Returns the ids of the `local` domains of `list`.
#[must_use]
pub fn local_domains(list: &[Domain]) -> BTreeSet<Uuid> {
    list.iter()
        .filter(|domain| domain.kind == DomainKind::Local)
        .map(|domain| domain.id.uuid())
        .collect()
}

/// Returns the ids of the domains of `list` that give a person one
/// identifier, a retired one aside, whose identifiers name nobody any more.
#[must_use]
pub fn single_domains(list: &[Domain]) -> BTreeSet<Uuid> {
    list.iter()
        .filter(|domain| domain.single && !domain.retired)
        .map(|domain| domain.id.uuid())
        .collect()
}

/// Reads one domain row.
fn read_domain(
    (id, system, kind, sensitive, retired, identifier_type, time_zone): DomainRow,
) -> Result<Domain, StoreError> {
    let kind = match kind.as_str() {
        "local" => DomainKind::Local,
        "authoritative" => DomainKind::Authoritative,
        "master" => DomainKind::Master,
        _ => return Err(StoreError::UnknownDomainKind { system }),
    };
    let Some(identifier_type) = IdentifierType::from_code(&identifier_type) else {
        return Err(StoreError::UnknownIdentifierType { system });
    };
    let time_zone = match time_zone.as_deref().map(identifier::time_zone) {
        Some(None) => return Err(StoreError::UnknownTimeZone { system }),
        named => named.flatten(),
    };
    Ok(Domain {
        id: DomainId(id),
        system,
        kind,
        sensitive,
        retired,
        single: kind == DomainKind::Authoritative && identifier_type.one_per_person(),
        time_zone,
    })
}

/// The text blocking keys and the scoring features of a version, kept
/// beside its record while it is the head (`docs/architecture.md` §5.2).
///
/// `Debug` shows which keys are present, never a value.
#[derive(Clone, PartialEq, Eq)]
pub struct Blocks {
    /// The phonetic key: `(birth year, Soundex of the family name)`, narrowed
    /// by the birth month or the given-name initial.
    pub phonetic: Option<Phonetic>,
    /// `(postal code, birth date)`.
    pub postal: Option<String>,
    /// The scoring features, written under [`FEATURES_VERSION`].
    pub features: Vec<u8>,
}

impl Blocks {
    /// Returns the keys and the features of `subject`.
    ///
    /// # Errors
    /// Returns [`StoreError::Features`] when the features cannot be written.
    pub fn of(subject: &Subject) -> Result<Self, StoreError> {
        Ok(Self {
            phonetic: blocking::phonetic_key(subject),
            postal: blocking::postal_key(subject),
            features: features::encode(subject)?,
        })
    }
}

impl fmt::Debug for Blocks {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Blocks")
            .field("phonetic", &self.phonetic.is_some())
            .field("postal", &self.postal.is_some())
            .finish_non_exhaustive()
    }
}

/// Returns the time a record began, when its Source first told of the patient, which a
/// statement reads as `seconds` of the Unix epoch.
///
/// # Errors
/// Returns [`StoreError::Query`] for a time no timestamp holds.
pub fn began(seconds: i64) -> Result<jiff::Timestamp, StoreError> {
    jiff::Timestamp::from_second(seconds)
        .map_err(|range| StoreError::from(sqlx::Error::Decode(Box::new(range))))
}

/// Returns the advisory lock key of the identifier whose HMAC is `hmac`:
/// its first eight bytes, which the HMAC's domain id already scopes.
///
/// Every writer that moves a record's head holds this lock on the record's
/// own identifier first.
#[must_use]
pub fn identity_key(hmac: &[u8; 32]) -> i64 {
    let [b0, b1, b2, b3, b4, b5, b6, b7, ..] = *hmac;
    i64::from_be_bytes([b0, b1, b2, b3, b4, b5, b6, b7])
}

/// Inserts the record of `value` in `domain`, with `blocks`, the blocking
/// keys of the first version it is about to take, and `carried`, the keys of
/// the identifiers that version carries as [`crate::store::blocking::packed_keys`] packs
/// them, beside it in one statement.
///
/// The identifier is written as its HMAC beside its sealed form in a
/// sensitive domain and its plain form in another, under the key `keys`
/// holds. The record waits for its first version, which the deferred
/// head-version constraint requires before the commit.
pub(crate) async fn insert(
    connection: &mut PgConnection,
    keys: &Sealer,
    domain: &Domain,
    value: &IdentifierValue,
    blocks: &Blocks,
    carried: Option<&[u8]>,
) -> Result<RecordId, StoreError> {
    let domain_id = domain.id.uuid();
    let hmac = keys.hmac(domain_id, value);
    let (sealed, plain) = if domain.sensitive {
        (Some(keys.seal(domain_id, value)?), None)
    } else {
        (None, Some(value.expose()))
    };
    let id: Uuid = sqlx::query_scalar(
        "WITH record AS (
             INSERT INTO pix.source_record
                 (domain_id, identifier_hmac, identifier_sealed, identifier_value, key_id)
             VALUES ($1, $2, $3, $4, $5)
             RETURNING id
         ),
         block AS (
             INSERT INTO pix.record_block
                 (record_id, domain_id, block_phonetic, block_month, block_initial, block_postal,
                  features, features_version, active, removed, person_id, carried)
             SELECT id, $1, $6, $11, $12, $7, $8, $9, true, false, NULL, $10 FROM record
         )
         SELECT id FROM record",
    )
    .bind(domain_id)
    .bind(hmac.as_slice())
    .bind(sealed)
    .bind(plain)
    .bind(keys.key_id().as_bytes().as_slice())
    .bind(blocks.phonetic.as_ref().map(Phonetic::block))
    .bind(blocks.postal.as_deref())
    .bind(blocks.features.as_slice())
    .bind(FEATURES_VERSION)
    .bind(carried)
    .bind(blocks.phonetic.as_ref().and_then(Phonetic::month))
    .bind(blocks.phonetic.as_ref().and_then(Phonetic::initial))
    .fetch_one(&mut *connection)
    .await?;
    Ok(RecordId(id))
}

/// Inserts a record for `value` in `domain` with its first version, inside
/// the caller's transaction, with `blocks` the keys and the features of the
/// version beside it.
///
/// The identifier is written as its HMAC beside its sealed form in a
/// sensitive domain and its plain form in another, under the key `keys`
/// holds.
///
/// # Errors
/// Returns [`StoreError::Seal`] when the value cannot be sealed, and
/// [`StoreError::Query`] when a statement fails, a record of the same
/// identifier in the domain included (the constraint
/// `source_record_identifier_key`).
#[expect(
    clippy::too_many_arguments,
    reason = "the record's identifier, its first version and that version's head keys are each the caller's"
)]
pub async fn create(
    connection: &mut PgConnection,
    keys: &Sealer,
    domain: &Domain,
    value: &IdentifierValue,
    demographics: &Demographics,
    blocks: &Blocks,
    channel: Channel,
    request_id: Option<&str>,
) -> Result<RecordId, StoreError> {
    let RecordId(id) = insert(connection, keys, domain, value, blocks, None).await?;
    sqlx::query(
        "INSERT INTO pix.source_record_version (record_id, version, demographics, channel, request_id)
         VALUES ($1, 1, $2, $3, $4)",
    )
    .bind(id)
    .bind(sqlx::types::Json(&demographics.0))
    .bind(channel.as_str())
    .bind(request_id)
    .execute(&mut *connection)
    .await?;
    Ok(RecordId(id))
}

/// Finds the record of `value` in `domain`, removed or not.
///
/// # Errors
/// Returns [`StoreError::Query`] when the statement fails.
pub async fn find<'c, E>(
    executor: E,
    keys: &Sealer,
    domain: &Domain,
    value: &IdentifierValue,
) -> Result<Option<RecordId>, StoreError>
where
    E: sqlx::PgExecutor<'c>,
{
    let hmac = keys.hmac(domain.id.uuid(), value);
    let id: Option<Uuid> = sqlx::query_scalar(
        "SELECT id FROM pix.source_record WHERE domain_id = $1 AND identifier_hmac = $2
           AND former = 0",
    )
    .bind(domain.id.uuid())
    .bind(hmac.as_slice())
    .fetch_optional(executor)
    .await?;
    Ok(id.map(RecordId))
}

/// Reads the identifier value of `record`, opening it when it is sealed.
///
/// # Errors
/// Returns [`StoreError::Query`] when the statement fails or no such record
/// exists, and [`StoreError::Seal`] when the sealed value does not open under
/// the key `keys` holds.
pub async fn identifier<'c, E>(
    executor: E,
    keys: &Sealer,
    record: RecordId,
) -> Result<IdentifierValue, StoreError>
where
    E: sqlx::PgExecutor<'c>,
{
    let (domain_id, sealed, plain): (Uuid, Option<Vec<u8>>, Option<String>) = sqlx::query_as(
        "SELECT domain_id, identifier_sealed, identifier_value
         FROM pix.source_record WHERE id = $1",
    )
    .bind(record.uuid())
    .fetch_one(executor)
    .await?;
    match (sealed, plain) {
        (Some(sealed), _) => Ok(keys.open(domain_id, &sealed)?),
        (None, Some(plain)) => IdentifierValue::new(plain)
            .ok_or(StoreError::Seal(crate::store::seal::SealError::Malformed)),
        (None, None) => Err(StoreError::Seal(crate::store::seal::SealError::Malformed)),
    }
}

#[cfg(test)]
mod tests {
    use super::Demographics;

    #[test]
    fn the_debug_of_demographics_shows_no_value() {
        let family = ferropix_testkit::synthetic::FAMILY_NAMES[0];
        let given = ferropix_testkit::synthetic::GIVEN_NAMES[0];
        let json = format!(r#"{{"name":[{{"family":"{family}","given":["{given}"]}}]}}"#);
        let length = json.len();
        let rendered = format!("{:?}", Demographics::from_json(json).unwrap());
        assert_eq!(format!("Demographics(*** {length} bytes)"), rendered);
        assert!(Demographics::from_json(String::from(r#"{"name":"#)).is_err());
    }
}
