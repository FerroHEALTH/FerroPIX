// SPDX-FileCopyrightText: Cadasto B.V.
// SPDX-License-Identifier: BUSL-1.1

//! The rows a feed writes inside its transaction: the record locked or
//! inserted, its version, the identifiers the version carries, the
//! advisory locks, and the steward action of each system action
//! (`docs/architecture.md` §4.3). No specification governs the writes: our
//! own design.

use std::sync::LazyLock;

use fhir_types::r4::patient::Patient;
use jiff::tz::Offset;
use sqlx::postgres::PgRow;
use sqlx::{PgConnection, Row as _};
use uuid::Uuid;

use crate::config::section::domain::DomainKind;
use crate::feed::change::Stated;
use crate::feed::link::candidates::Binds;
use crate::feed::unclear::Unclear;
use crate::feed::whose::compared;
use crate::feed::{Context, Fed, FeedError};
use crate::matching::blocking::Phonetic;
use crate::matching::features::{Another, Changed, FEATURES_VERSION};
use crate::matching::subject::Subject;
use crate::store::blocking;
use crate::store::identifier::{Ending, Rule, Validity, early, retired};
use crate::store::record::{self, Blocks, Demographics, Domain, DomainId, PersonId, RecordId};
use crate::store::seal::{IdentifierValue, Sealer};
use crate::store::{Store, StoreError};

/// The merges that gave a record an identifier its Source did not list
/// ([`crate::feed::gained`]).
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Given {
    /// The merges, none of them undone.
    pub merges: Vec<Uuid>,
    /// When the last of them was, as far as the messages say.
    pub at: Option<jiff::Timestamp>,
}

/// One identifier a version carries, in a domain the store knows.
#[derive(Debug, Clone)]
pub(super) struct Carried {
    /// The domain.
    pub domain: DomainId,
    /// What the domain's identifiers are.
    pub kind: DomainKind,
    /// Whether the domain seals its values.
    pub sensitive: bool,
    /// The value, as the domain's rule normalised it.
    pub value: IdentifierValue,
    /// The HMAC of the domain id and the value.
    pub hmac: [u8; 32],
    /// The merges that gave it, `None` for one the Source stated.
    pub given: Option<Given>,
    /// The period its Source states it is valid for, boxed since few state one.
    pub validity: Option<Box<Validity>>,
}

impl Carried {
    /// Whether `other` is the same identifier.
    pub(super) fn is(&self, other: &Self) -> bool {
        self.domain == other.domain && self.hmac == other.hmac
    }

    /// When it is over, the latest for one that states no end.
    fn over_from(&self) -> jiff::Timestamp {
        self.validity
            .as_ref()
            .and_then(|validity| validity.over_from)
            .unwrap_or(jiff::Timestamp::MAX)
    }
}

/// Which identifiers of a message [`carried`] reads.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Valid {
    /// Those valid now.
    Now,
    /// Those of an `authoritative` domain whose period begins later.
    Later,
}

/// Returns the identifiers `patient` carries in the domains of `domains`
/// that are `valid`, their dates days in the zone of their domain or in `zone`, the
/// one the message names, each normalised by its domain's
/// rule, ordered and without repeats, of which the one valid longest stays.
///
/// An identifier of a domain the store does not know names nothing the
/// cross-reference holds and is left out, and so is one of an
/// `authoritative` domain its Source [`retired`]. One whose period begins
/// [`early`] links the record to nobody and is no identifier of the person now:
/// it waits beside the record ([`crate::feed::ahead`]).
pub(super) fn carried(
    patient: &Patient,
    domains: &[Domain],
    keys: &Sealer,
    (valid, zone): (Valid, Option<Offset>),
) -> Result<Vec<Carried>, FeedError> {
    let mut carried: Vec<Carried> = Vec::new();
    let now = jiff::Timestamp::now();
    for identifier in &patient.identifier {
        let system = identifier.system.as_ref().and_then(|s| s.value.as_deref());
        let value = identifier.value.as_ref().and_then(|v| v.value.as_deref());
        let (Some(system), Some(value)) = (system, value) else {
            continue;
        };
        // NOTE: no specification governs this: our own design; an unknown or
        // retired domain is no assigning authority the cross-reference keeps.
        let Some(domain) = record::in_use(domains, system) else {
            continue;
        };
        let zone = domain.zone(zone);
        let zone = zone.as_ref();
        let authoritative = domain.kind == DomainKind::Authoritative;
        let when = match authoritative {
            true if retired(identifier, now, zone) => continue,
            true if early(identifier, now, zone) => Valid::Later,
            _ => Valid::Now,
        };
        if when != valid {
            continue;
        }
        let value = Rule::of(system)
            .normalise(value)
            .map_err(|source| FeedError::Identifier {
                system: system.to_owned(),
                source,
            })?;
        let hmac = keys.hmac(domain.id.uuid(), &value);
        carried.push(Carried {
            domain: domain.id,
            kind: domain.kind,
            sensitive: domain.sensitive,
            value,
            hmac,
            given: None,
            validity: Validity::of(identifier, zone).map(Box::new),
        });
    }
    // Of two that last as long the one with a period stays: it says more.
    carried.sort_by_key(|c| {
        let lasts = std::cmp::Reverse(c.over_from());
        (c.domain, c.hmac, lasts, c.validity.is_none())
    });
    carried.dedup_by(|a, b| a.is(b));
    Ok(carried)
}

/// Returns the advisory lock key of `person`: the last eight bytes of its
/// uuid, the random part of a version 7 uuid.
pub(super) fn person_key(person: PersonId) -> i64 {
    let [_, _, _, _, _, _, _, _, tail @ ..] = *person.uuid().as_bytes();
    i64::from_be_bytes(tail)
}

/// Takes the transaction's advisory lock on each of `keys` in one statement.
///
/// The locks are taken in ascending order, so two transactions that need the
/// same keys never deadlock.
pub(super) async fn advisory(
    connection: &mut PgConnection,
    mut keys: Vec<i64>,
) -> Result<(), StoreError> {
    keys.sort_unstable();
    keys.dedup();
    if keys.is_empty() {
        return Ok(());
    }
    // NOTE: no specification governs this: our own design; the keys arrive sorted, and a
    // volatile output column is computed after ORDER BY, so the locks are taken in key order.
    sqlx::query("SELECT pg_advisory_xact_lock(key) FROM unnest($1::bigint[]) AS key ORDER BY key")
        .bind(&keys)
        .execute(&mut *connection)
        .await?;
    Ok(())
}

/// The statement that opens a transaction with its advisory lock on each of
/// `keys`, in one round trip (#1078).
///
/// The locks are statements of their own, in ascending order and each once,
/// so they are taken one after the other in the order [`advisory`] takes
/// them. A key is a number, so the text holds nothing a caller wrote; it is
/// cut from an HMAC under the store's key and names no identifier.
pub(super) fn begin_holding(mut keys: Vec<i64>) -> String {
    use std::fmt::Write as _;
    keys.sort_unstable();
    keys.dedup();
    let mut statement = String::from("BEGIN");
    for key in keys {
        // NOTE: PostgreSQL 19 §4.1.2.7: a quoted constant with a cast takes every bigint, where
        // the least one written bare is the negation of a numeric.
        let _infallible = write!(statement, "; SELECT pg_advisory_xact_lock('{key}'::bigint)");
    }
    statement
}

/// Locks each of the records `ids` in id order for the transaction, so no
/// feed gives one of them a version or removes it before the commit.
pub(super) async fn hold_records(
    connection: &mut PgConnection,
    ids: &[Uuid],
) -> Result<(), StoreError> {
    // NOTE: PostgreSQL explicit-locking §13.3.2: NO KEY UPDATE conflicts with the FOR UPDATE of a
    // feed and not with the KEY SHARE a foreign key to the record takes.
    sqlx::query(
        "SELECT id FROM pix.source_record WHERE id = ANY($1) ORDER BY id FOR NO KEY UPDATE",
    )
    .bind(ids)
    .execute(&mut *connection)
    .await?;
    Ok(())
}

/// Takes the transaction's advisory lock on each of `keys` as [`advisory`]
/// does, and returns the store's [`record::DOMAINS_FINGERPRINT`] in the same
/// statement, so a feed checks the domains it keeps for no round trip of
/// its own (#1078).
pub(super) async fn advisory_seeing_domains(
    connection: &mut PgConnection,
    mut keys: Vec<i64>,
) -> Result<String, StoreError> {
    keys.sort_unstable();
    keys.dedup();
    // NOTE: no specification governs this: our own design; the locks are taken in key order
    // as `advisory` takes them, and the count makes the statement run the lock subquery.
    let (_taken, fingerprint): (i64, String) = sqlx::query_as(sqlx::AssertSqlSafe(format!(
        "SELECT (SELECT count(*) FROM (SELECT pg_advisory_xact_lock(key) \
                 FROM unnest($1::bigint[]) AS key ORDER BY key) AS taken), \
                {}",
        record::DOMAINS_FINGERPRINT
    )))
    .bind(&keys)
    .fetch_one(&mut *connection)
    .await?;
    Ok(fingerprint)
}

/// A record locked for the transaction.
#[derive(Debug, Clone, Copy)]
pub(super) struct Locked {
    /// The record.
    pub id: RecordId,
    /// Whether this transaction inserted it.
    pub created: bool,
    /// Its head version before this transaction, `0` when inserted.
    pub head: i32,
    /// Whether it is active: not subsumed by the Source.
    pub active: bool,
    /// Whether it was removed.
    pub removed: bool,
    /// The person its open link names, read as it was locked.
    pub person: Option<PersonId>,
    /// The first moment from which it is not sure whose the identifier it is fed under is,
    /// in microseconds: when it may be over, the first there is when it had
    /// another holder, the last there is for a period without an end, and `None` for no
    /// period.
    pub ending: Option<i64>,
    /// When it began, as [`record::began`] reads it.
    pub began: jiff::Timestamp,
    /// Whether it is the patient's the message is about.
    pub holder: Holder,
}

/// Whether a locked record is known to be of the patient a message is about.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Holder {
    /// It is, or it is a master identity of another manager.
    Settled,
    /// Its head is still to be asked ([`Changed::another`]).
    Asked,
    /// Its head is still to be asked, and the number is one a system gives itself.
    Local,
}

impl Holder {
    /// Returns why a message that is of `another` patient is refused, `None` when it is taken.
    ///
    /// A system registers somebody under its own number before it knows who it is, so there a
    /// name for a patient without one is taken with any birth date.
    pub(super) fn refuses(self, another: Another) -> Option<Unclear> {
        match self {
            Self::Settled => None,
            Self::Asked => (another != Another::No).then_some(Unclear::Another),
            Self::Local => (another == Another::Yes).then_some(Unclear::Person),
        }
    }
}

/// The [`Locked::ending`] of a record whose identifier had another holder, and of one that
/// was removed once.
const REISSUED: i64 = i64::MIN;
const RETURNED: i64 = i64::MIN + 1;

/// The columns of a held record a lock reads: its id, its head, whether it is active and
/// removed, its person, when it began and its [`Locked::ending`].
type LockedRow = (Uuid, i32, bool, bool, Option<Uuid>, i64, Option<i64>);

impl Locked {
    /// Returns the held record of `row`, locked with nothing asked of its holder.
    fn held(row: LockedRow) -> Result<Self, StoreError> {
        let (id, head, active, removed, person, began, ending) = row;
        Ok(Self {
            id: RecordId::from_uuid(id),
            created: false,
            head,
            active,
            removed,
            person: person.map(PersonId::from_uuid),
            ending,
            began: record::began(began)?,
            holder: Holder::Settled,
        })
    }

    /// Returns the record `id` of a former holder, its head `head`, its person
    /// `person` and when it `began`, locked with the present one.
    pub(super) fn former(
        id: Uuid,
        head: i32,
        person: Option<Uuid>,
        began: jiff::Timestamp,
    ) -> Self {
        Self {
            id: RecordId::from_uuid(id),
            created: false,
            head,
            active: true,
            removed: false,
            person: person.map(PersonId::from_uuid),
            ending: Some(REISSUED),
            began,
            holder: Holder::Asked,
        }
    }

    /// Returns the record, asked as `holder` whether it is of another patient than the message,
    /// which one that was removed never is.
    pub(super) fn asked(self, holder: Holder) -> Self {
        Self {
            holder: if self.removed {
                Holder::Settled
            } else {
                holder
            },
            ..self
        }
    }

    /// Whether the identifier had another holder.
    pub(super) fn reissued(&self) -> bool {
        self.ending == Some(REISSUED)
    }

    /// Whether the record was removed once.
    pub(super) fn returned(&self) -> bool {
        self.ending == Some(RETURNED)
    }

    /// Whether the identifier may be another patient's at `now`, or was one's before.
    pub(super) fn unsure(&self, now: jiff::Timestamp) -> bool {
        let over = !self.removed
            && !self.returned()
            && self.ending.is_some_and(|from| from <= now.as_microsecond());
        over || self.reissued()
    }
}

/// The expression of [`Locked::ending`] of the record `$r`.
macro_rules! ending {
    ($r:literal) => {
        concat!(
            "CASE WHEN ",
            $r,
            ".reissued THEN (-9223372036854775808)::bigint WHEN ",
            $r,
            ".reissued IS FALSE THEN (-9223372036854775807)::bigint WHEN ",
            $r,
            ".own_period IS NOT NULL THEN coalesce((extract(epoch FROM ",
            $r,
            ".own_doubt_at) * 1000000)::bigint, 9223372036854775807) END"
        )
    };
}

/// Locks the record `hmac` names in `domain` with `SELECT … FOR UPDATE`,
/// reading the person its open link names in the same statement.
pub(super) async fn lock(
    connection: &mut PgConnection,
    domain: DomainId,
    hmac: &[u8; 32],
) -> Result<Option<Locked>, StoreError> {
    let row: Option<LockedRow> = sqlx::query_as(concat!(
        "SELECT r.id, r.head_version, r.active, r.removed_at IS NOT NULL,
                (SELECT l.person_id FROM pix.link l
                 WHERE l.record_id = r.id AND upper_inf(l.valid)),
                extract(epoch FROM r.created_at)::bigint, ",
        ending!("r"),
        " FROM pix.source_record r
         WHERE r.domain_id = $1 AND r.identifier_hmac = $2 AND r.former = 0
         FOR UPDATE OF r",
    ))
    .bind(domain.uuid())
    .bind(hmac.as_slice())
    .fetch_optional(&mut *connection)
    .await?;
    row.map(Locked::held).transpose()
}

/// What the current version of a record holds, read to complete a message that
/// states only what changed.
pub(super) struct Head {
    /// Its demographics, as JSON text.
    pub demographics: String,
    /// What it keeps of its message, `None` when it states the whole record.
    pub stated: Option<Stated>,
}

impl Head {
    /// Reads the two columns.
    fn read(demographics: String, stated: Option<&[u8]>) -> Self {
        Self {
            demographics,
            stated: stated.and_then(Stated::unpack),
        }
    }
}

/// [`lock_seeing_domains`]'s statement, written once.
static LOCK_SEEING_DOMAINS: LazyLock<String> = LazyLock::new(|| {
    format!(
        "SELECT f.fingerprint, r.id, r.head_version, r.active, r.removed, r.person_id, r.ending,
                    v.demographics::text, v.stated, r.began
             FROM (SELECT {} AS fingerprint) AS f
             LEFT JOIN LATERAL (
                 SELECT s.id, s.head_version, s.active, s.removed_at IS NOT NULL AS removed,
                        (SELECT l.person_id FROM pix.link l
                         WHERE l.record_id = s.id AND upper_inf(l.valid)) AS person_id,
                        extract(epoch FROM s.created_at)::bigint AS began,
                        {} AS ending
                 FROM pix.source_record s
                 WHERE s.domain_id = $1 AND s.identifier_hmac = $2 AND s.former = 0
                 FOR UPDATE OF s
             ) AS r ON true
             LEFT JOIN LATERAL (
                 SELECT p.demographics, p.stated FROM pix.source_record_version p
                 WHERE $3 AND p.record_id = r.id AND p.version = r.head_version
             ) AS v ON true",
        record::DOMAINS_FINGERPRINT,
        ending!("s")
    )
});

/// Locks the record `hmac` names in `domain` as [`lock`] does, and reads its
/// [`Head`] when `completing`.
///
/// The same statement returns the store's [`record::DOMAINS_FINGERPRINT`],
/// whether or not the store holds the record.
async fn lock_seeing_domains(
    connection: &mut PgConnection,
    domain: DomainId,
    hmac: &[u8; 32],
    completing: bool,
) -> Result<(Option<Locked>, Option<Head>, String), StoreError> {
    type Row = (
        String,
        Option<Uuid>,
        Option<i32>,
        Option<bool>,
        Option<bool>,
        Option<Uuid>,
        Option<i64>,
        Option<String>,
        Option<Vec<u8>>,
        Option<i64>,
    );
    let (fingerprint, id, head, active, removed, person, ending, demographics, stated, began): Row =
        sqlx::query_as(sqlx::AssertSqlSafe(LOCK_SEEING_DOMAINS.as_str()))
            .bind(domain.uuid())
            .bind(hmac.as_slice())
            .bind(completing)
            .fetch_one(&mut *connection)
            .await?;
    let locked = match (id, head, active, removed, began) {
        (Some(id), Some(head), Some(active), Some(removed), Some(began)) => {
            let row = (id, head, active, removed, person, began, ending);
            Some(Locked::held(row)?)
        }
        _ => None,
    };
    let head = demographics.map(|text| Head::read(text, stated.as_deref()));
    Ok((locked, head, fingerprint))
}

/// Locks the record `hmac` names in `domain`, with its [`Head`] when
/// `completing`, both `None` for one the store does not hold.
///
/// The identity was read under the domains of `fingerprint`; it returns `None`
/// when the store's domains have moved since.
pub(super) async fn lock_under(
    connection: &mut PgConnection,
    (domain, fingerprint): (&Domain, &str),
    hmac: &[u8; 32],
    completing: bool,
) -> Result<Option<(Option<Locked>, Option<Head>)>, StoreError> {
    let (locked, head, seen) = lock_seeing_domains(connection, domain.id, hmac, completing).await?;
    Ok((seen == fingerprint).then_some((locked, head)))
}

/// Reads the [`Head`] of the locked record `locked`.
pub(super) async fn head(
    connection: &mut PgConnection,
    locked: &Locked,
) -> Result<Option<Head>, StoreError> {
    let row: Option<(String, Option<Vec<u8>>)> = sqlx::query_as(
        "SELECT demographics::text, stated FROM pix.source_record_version
         WHERE record_id = $1 AND version = $2",
    )
    .bind(locked.id.uuid())
    .bind(locked.head)
    .fetch_optional(&mut *connection)
    .await?;
    Ok(row.map(|(text, stated)| Head::read(text, stated.as_deref())))
}

/// Reads what the versions of `record` keep of their messages, those after the
/// last version that states the whole record.
pub(super) async fn history(
    connection: &mut PgConnection,
    record: RecordId,
) -> Result<Vec<Stated>, StoreError> {
    let kept: Vec<Vec<u8>> = sqlx::query_scalar(
        "SELECT v.stated FROM pix.source_record_version v
         WHERE v.record_id = $1 AND v.stated IS NOT NULL
           AND v.version > coalesce((SELECT max(w.version) FROM pix.source_record_version w
                                     WHERE w.record_id = $1 AND w.stated IS NULL), 0)
         ORDER BY v.version",
    )
    .bind(record.uuid())
    .fetch_all(&mut *connection)
    .await?;
    Ok(kept
        .iter()
        .filter_map(|kept| Stated::unpack(kept))
        .collect())
}

/// Locks the record of `value` in `domain`, or inserts it with the blocking
/// keys and the identifiers of `fed`, the first version it is about to take.
///
/// An inserted record waits for its first version, which the deferred
/// head-version constraint requires before the commit.
pub(super) async fn lock_or_insert(
    connection: &mut PgConnection,
    store: &Store,
    domain: &Domain,
    value: &IdentifierValue,
    fed: &Fed<'_>,
) -> Result<Locked, FeedError> {
    let domain_id = domain.id.uuid();
    let hmac = store.sealer().hmac(domain_id, value);
    if let Some(locked) = lock(connection, domain.id, &hmac).await? {
        return Ok(locked);
    }
    insert(connection, store, domain, value, fed).await
}

/// Refuses the number `value` of `domain`, which `store` has no record of, when it was
/// erased (#1352, GDPR Art. 17(1)).
pub(super) async fn admit(
    connection: &mut PgConnection,
    store: &Store,
    domain: &Domain,
    value: &IdentifierValue,
) -> Result<(), FeedError> {
    match store.journal() {
        Some(journal) => {
            journal
                .traces()
                .admit(connection, &domain.system, value)
                .await
        }
        None => Ok(()),
    }
}

/// Inserts the record of `value` in `domain` with the blocking keys and the
/// identifiers of `fed`, unless the number was erased.
pub(super) async fn insert(
    connection: &mut PgConnection,
    store: &Store,
    domain: &Domain,
    value: &IdentifierValue,
    fed: &Fed<'_>,
) -> Result<Locked, FeedError> {
    admit(&mut *connection, store, domain, value).await?;
    let packed = packed(fed.carried);
    let id = record::insert(
        connection,
        store.sealer(),
        domain,
        value,
        &fed.blocks,
        packed.as_deref(),
    )
    .await?;
    Ok(Locked {
        id,
        created: true,
        head: 0,
        active: true,
        removed: false,
        person: None,
        ending: None,
        began: jiff::Timestamp::now(),
        holder: Holder::Settled,
    })
}

/// The statements of [`add_version`] before its last `SELECT`: the version,
/// the head's block row, the head, the identifiers it carries and the
/// steward action.
macro_rules! version_written {
    () => {
        "WITH before AS (
             SELECT p.demographics = $3::jsonb AS same,
                    CASE WHEN p.stated IS NOT NULL THEN p.version::bigint END AS partial
             FROM pix.source_record_version p
             WHERE p.record_id = $1 AND p.version = $6
         ), written AS (
             INSERT INTO pix.source_record_version
                 (record_id, version, demographics, channel, request_id, stated)
             VALUES ($1, $2, $3::jsonb, $4, $5, $22)
         ), block AS (
             UPDATE pix.record_block
             SET block_phonetic = $8, block_month = $20, block_initial = $21, block_postal = $9,
                 features = $10, features_version = $11, removed = false, carried = $19
             WHERE NOT $7 AND record_id = $1
               AND (block_phonetic, block_month, block_initial, block_postal, features,
                    features_version, removed, carried)
                   IS DISTINCT FROM ($8, $20::smallint, $21, $9, $10, $11, false, $19)
         ), head AS (
             UPDATE pix.source_record SET head_version = $2, removed_at = NULL
             WHERE NOT $7 AND id = $1
         ), carried AS (
             INSERT INTO pix.carried_identifier
                 (record_id, version, domain_id, identifier_hmac, identifier_sealed,
                  identifier_value, key_id)
             SELECT $1, $2, c.domain_id, c.hmac, c.sealed, c.plain, $16
             FROM unnest($12::uuid[], $13::bytea[], $14::bytea[], $15::text[])
                  WITH ORDINALITY AS c (domain_id, hmac, sealed, plain, ord)
             ORDER BY c.ord
         ), action AS (
             INSERT INTO pix.steward_action (kind, actor, record_id, request_id)
             SELECT $17, $18, $1, $5 WHERE $17 IS NOT NULL
         )
         SELECT -1 AS tier, NULL::uuid AS id,
                CASE WHEN $23::boolean IS NULL THEN (SELECT partial FROM before) END AS head,
                NULL::uuid AS person_id,
                CASE WHEN $24 AND NOT coalesce($23::boolean, (SELECT same FROM before))
                     THEN (SELECT b.features FROM pix.record_block b
                           WHERE b.record_id = $1 AND b.features_version = $11)
                END AS features,
                NULL::smallint AS features_version, NULL::bytea AS carried,
                coalesce($23::boolean, (SELECT same FROM before)) AS unchanged"
    };
}

/// [`add_version`]'s statement that reads nothing beside the version.
const ADD_VERSION: &str = version_written!();

/// [`add_version`]'s statement that also reads the other records, in the
/// rows after its first, as [`blocking::FEED_OTHERS`] reads them with its
/// values bound from `$25`. The read sees the store as the statement
/// starts, so its rows are the ones a read after the version would give
/// for every record but the version's own, which it leaves out (#1078).
const ADD_VERSION_READING: &str = concat!(
    version_written!(),
    " UNION ALL SELECT o.*, NULL FROM (",
    blocking::feed_others!(
        "$25", "$26", "$27", "$28", "$29", "$30", "$31", "$32", "$33", "$34", "$35"
    ),
    ") o ORDER BY tier, id"
);

/// Inserts the next version of `record` with the identifiers `carried`
/// it holds, makes it the head with its blocking keys, scoring features
/// `blocks` and identifiers on its block row, a removed record coming back
/// with it, and inserts the steward action of kind `action` when one is
/// given, all in one statement, which reads the other records `reading`
/// binds too.
///
/// A record [`lock_or_insert`] created already holds `blocks` and names
/// version 1 as its head. Each identifier is sealed in a sensitive domain
/// and plain in another.
pub(super) async fn add_version(
    connection: &mut PgConnection,
    keys: &Sealer,
    written: Version<'_>,
    context: &Context,
    reading: Option<&Binds<'_>>,
) -> Result<Written, StoreError> {
    let Version {
        record,
        demographics,
        blocks,
        carried,
        action,
        stated,
        unchanged,
        holder,
        message,
    } = written;
    let version = record
        .head
        .checked_add(1)
        .ok_or(StoreError::VersionOverflow)?;
    let mut domains = Vec::with_capacity(carried.len());
    let mut hmacs = Vec::with_capacity(carried.len());
    let mut sealed = Vec::with_capacity(carried.len());
    let mut plain = Vec::with_capacity(carried.len());
    for identifier in carried {
        let domain = identifier.domain.uuid();
        domains.push(domain);
        hmacs.push(identifier.hmac.as_slice());
        if identifier.sensitive {
            sealed.push(Some(keys.seal(domain, &identifier.value)?));
            plain.push(None);
        } else {
            sealed.push(None);
            plain.push(Some(identifier.value.expose()));
        }
    }
    let statement = if reading.is_some() {
        ADD_VERSION_READING
    } else {
        ADD_VERSION
    };
    // NOTE: no specification governs this: our own design; each data-modifying CTE runs
    // to its end whether read or not, and the foreign keys are checked when the statement ends.
    let query = sqlx::query(statement)
        .bind(record.id.uuid())
        .bind(version)
        .bind(demographics.expose())
        .bind(context.channel.as_str())
        .bind(context.request_id.as_deref())
        .bind(record.head)
        .bind(record.created)
        .bind(blocks.phonetic.as_ref().map(Phonetic::block))
        .bind(blocks.postal.as_deref())
        .bind(blocks.features.as_slice())
        .bind(FEATURES_VERSION)
        .bind(domains)
        .bind(hmacs)
        .bind(sealed)
        .bind(plain)
        .bind(keys.key_id().as_bytes().as_slice())
        .bind(action)
        .bind(&context.actor)
        .bind(packed(carried))
        .bind(blocks.phonetic.as_ref().and_then(Phonetic::month))
        .bind(blocks.phonetic.as_ref().and_then(Phonetic::initial))
        .bind(stated.map(|stated| stated.pack()))
        .bind(unchanged)
        .bind(holder.is_some());
    let mut rows = match reading {
        Some(binds) => binds.bind(query),
        None => query,
    }
    .fetch_all(&mut *connection)
    .await?
    .into_iter();
    let first = rows.next().ok_or(sqlx::Error::RowNotFound)?;
    let unchanged: Option<bool> = first.try_get("unchanged")?;
    let partial: Option<i64> = first.try_get("head")?;
    let changed = match (holder, first.try_get::<Option<&[u8]>, _>("features")?) {
        (Some(fed), Some(before)) => compared(connection, record, before, (fed, message)).await?,
        _ => Changed::default(),
    };
    mark(connection, record.id, version, carried).await?;
    // A created record has no head before it, so its demographics are new.
    Ok(Written {
        unchanged: unchanged.unwrap_or(false),
        partial: partial.is_some(),
        changed,
        rows,
    })
}

/// Writes on the version `version` of `record` which merges gave it each of
/// `carried`, and the period each is valid for: a statement for each one a merge
/// gave or a period is stated of, and none for a version that holds none, as
/// nearly every version does.
pub(super) async fn mark(
    connection: &mut PgConnection,
    record: RecordId,
    version: i32,
    carried: &[Carried],
) -> Result<(), StoreError> {
    for number in carried {
        if let Some(validity) = &number.validity {
            limit(&mut *connection, (record, version), number, validity).await?;
        }
        let Some(given) = &number.given else {
            continue;
        };
        sqlx::query(
            "INSERT INTO pix.identifier_given (carried_id, record_id, version, given_by, given_at)
             SELECT c.id, c.record_id, c.version, $5::uuid[], $6::bigint
             FROM pix.carried_identifier c
             WHERE c.record_id = $1 AND c.version = $2 AND c.domain_id = $3
               AND c.identifier_hmac = $4
             ON CONFLICT (carried_id)
             DO UPDATE SET given_by = excluded.given_by, given_at = excluded.given_at",
        )
        .bind(record.uuid())
        .bind(version)
        .bind(number.domain.uuid())
        .bind(number.hmac.as_slice())
        .bind(&given.merges)
        .bind(given.at.map(jiff::Timestamp::as_microsecond))
        .execute(&mut *connection)
        .await?;
    }
    Ok(())
}

/// Writes the end `ending` that a message of the time `at` states of the identifier `record` is
/// fed under, `None` for one its Source states no period of.
pub(super) async fn end_own(
    connection: &mut PgConnection,
    record: RecordId,
    (ending, at): (Option<&Ending>, Option<jiff::Timestamp>),
) -> Result<(), StoreError> {
    let moment = |at: Option<jiff::Timestamp>| at.map(jiff::Timestamp::as_microsecond);
    sqlx::query(
        "UPDATE pix.source_record
         SET dated = dated OR $2::text IS NOT NULL, own_period = $2,
             own_doubt_at = timestamptz 'epoch' + $3::bigint * interval '1 microsecond',
             own_over_at = timestamptz 'epoch' + $4::bigint * interval '1 microsecond',
              own_stated_at = timestamptz 'epoch' + $5::bigint * interval '1 microsecond'
         WHERE id = $1",
    )
    .bind(record.uuid())
    .bind(ending.map(|ending| ending.period.as_str()))
    .bind(moment(ending.and_then(|ending| ending.doubt_from)))
    .bind(moment(ending.and_then(|ending| ending.over_from)))
    .bind(moment(at))
    .execute(&mut *connection)
    .await?;
    Ok(())
}

/// Writes on `number` of the version `version` of `record` the period
/// `validity` it is valid for, once.
///
/// Its end is noted for an `authoritative` domain alone, whose identifiers are
/// taken out when they are over ([`crate::feed::ended`]).
async fn limit(
    connection: &mut PgConnection,
    (record, version): (RecordId, i32),
    number: &Carried,
    validity: &Validity,
) -> Result<(), StoreError> {
    let over = validity
        .over_from
        .filter(|_over| number.kind == DomainKind::Authoritative);
    sqlx::query(
        "WITH dated AS (
             UPDATE pix.source_record SET dated = true WHERE id = $1 AND dated IS NOT TRUE
         )
         INSERT INTO pix.identifier_period
             (carried_id, record_id, version, period, over_at, due_at)
         SELECT c.id, c.record_id, c.version, $5, e.over_at, e.over_at
         FROM pix.carried_identifier c
         CROSS JOIN (
             SELECT timestamptz 'epoch' + $6::bigint * interval '1 microsecond' AS over_at
         ) e
         WHERE c.record_id = $1 AND c.version = $2 AND c.domain_id = $3
           AND c.identifier_hmac = $4
         ON CONFLICT (carried_id) DO NOTHING",
    )
    .bind(record.uuid())
    .bind(version)
    .bind(number.domain.uuid())
    .bind(number.hmac.as_slice())
    .bind(&validity.period)
    .bind(over.map(jiff::Timestamp::as_microsecond))
    .execute(&mut *connection)
    .await?;
    Ok(())
}

/// The keys of `carried`, ordered by domain and HMAC, as a head's block row
/// keeps them.
pub(super) fn packed(carried: &[Carried]) -> Option<Vec<u8>> {
    blocking::packed_keys(
        carried
            .iter()
            .map(|identifier| (identifier.domain.uuid(), &identifier.hmac)),
    )
}

/// The version [`add_version`] writes.
#[derive(Debug, Clone, Copy)]
pub(super) struct Version<'a> {
    /// The record locked for it.
    pub record: &'a Locked,
    /// Its demographics, without an identifier.
    pub demographics: &'a Demographics,
    /// Its blocking keys and scoring features.
    pub blocks: &'a Blocks,
    /// The identifiers it carries.
    pub carried: &'a [Carried],
    /// The kind of the system action that records it, when one does.
    pub action: Option<&'static str>,
    /// What it took from its message, `None` when that stated the whole record.
    pub stated: Option<Stated>,
    /// Whether it states the demographics of the head before it, `None` when
    /// the statement is to compare them.
    pub unchanged: Option<bool>,
    /// The patient it states, when it is to be compared with the head before it.
    pub holder: Option<&'a Subject>,
    /// The patient its message states, when newer messages stated some of it.
    pub message: Option<&'a Subject>,
}

/// What [`add_version`] wrote and read.
pub(super) struct Written {
    /// Whether it states the demographics of the head before it, the equivalence
    /// a steward's decision is held to (`docs/architecture.md` §5.3).
    pub unchanged: bool,
    /// Whether that head keeps what it took from its message, as each version
    /// does that holds an identifier a merge gave. Read with the demographics,
    /// so `false` when the caller told whether those are unchanged.
    pub partial: bool,
    /// What it changed of who the patient is ([`crate::matching::features::changed`]),
    /// nothing when that was not asked.
    pub changed: Changed,
    /// The rows of the other records read.
    pub rows: std::vec::IntoIter<PgRow>,
}

/// What a steward action row names.
#[derive(Debug, Clone, Copy, Default)]
pub(super) struct Subjects {
    /// The person the action concerns, the first record's for a decision that
    /// keeps two apart.
    pub person: Option<PersonId>,
    /// The other person of such a decision.
    pub second_person: Option<PersonId>,
    /// The record the action concerns.
    pub record: Option<RecordId>,
    /// The candidate the action recorded.
    pub candidate: Option<Uuid>,
    /// The merge the action made.
    pub merge: Option<Uuid>,
    /// The pseudonymisation domain of the pseudonym the action concerns.
    pub pseudonym_domain: Option<Uuid>,
}

/// Inserts the steward action row of kind `kind`, with the `reason` a
/// steward gave or `None` for a system action, and returns its id.
pub(super) async fn recorded(
    connection: &mut PgConnection,
    kind: &str,
    context: &Context,
    subjects: Subjects,
    reason: Option<&str>,
) -> Result<Uuid, StoreError> {
    let id = sqlx::query_scalar(
        "INSERT INTO pix.steward_action
             (kind, actor, person_id, record_id, candidate_id, merge_id, request_id, reason,
              second_person_id, pseudonym_domain_id)
         VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10)
         RETURNING id",
    )
    .bind(kind)
    .bind(&context.actor)
    .bind(subjects.person.map(PersonId::uuid))
    .bind(subjects.record.map(RecordId::uuid))
    .bind(subjects.candidate)
    .bind(subjects.merge)
    .bind(context.request_id.as_deref())
    .bind(reason)
    .bind(subjects.second_person.map(PersonId::uuid))
    .bind(subjects.pseudonym_domain)
    .fetch_one(&mut *connection)
    .await?;
    Ok(id)
}

#[cfg(test)]
mod tests {
    use super::begin_holding;

    #[test]
    fn a_transaction_opens_with_its_locks_in_ascending_order_and_each_once() {
        assert_eq!(
            "BEGIN; SELECT pg_advisory_xact_lock('-9223372036854775808'::bigint)\
             ; SELECT pg_advisory_xact_lock('-7'::bigint)\
             ; SELECT pg_advisory_xact_lock('3'::bigint)",
            begin_holding(vec![3, -7, i64::MIN, 3])
        );
    }

    #[test]
    fn a_transaction_with_no_lock_opens_alone() {
        assert_eq!("BEGIN", begin_holding(Vec::new()));
    }
}
