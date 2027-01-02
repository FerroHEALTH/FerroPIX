// SPDX-FileCopyrightText: Cadasto B.V.
// SPDX-License-Identifier: BUSL-1.1

//! The rows a feed writes inside its transaction: the record locked or
//! inserted, its version, the identifiers the version carries, the
//! advisory locks, and the steward action of each system action
//! (`docs/architecture.md` §4.3). No specification governs the writes: our
//! own design.

use std::borrow::Cow;
use std::sync::LazyLock;

use fhir_types::r4::patient::Patient;
use jiff::tz::Offset;
use sqlx::PgConnection;
use uuid::Uuid;

use crate::config::section::domain::DomainKind;
use crate::feed::change::Stated;
use crate::feed::unclear::{Holder, Question};
use crate::feed::version::packed;
use crate::feed::{Context, Fed, FeedError};
use crate::store::identifier::{Ending, Rule, Validity, early, retired};
use crate::store::record::{self, Domain, DomainId, PersonId, RecordId};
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
    pub(super) fn over_from(&self) -> jiff::Timestamp {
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
    /// Those of an `authoritative` domain their Source [`retired`].
    Over,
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
            true if retired(identifier, now, zone) => Valid::Over,
            true if early(identifier, now, zone) => Valid::Later,
            _ => Valid::Now,
        };
        if when != valid {
            continue;
        }
        let value = match Rule::of(system).normalise(value) {
            Ok(value) => value,
            // One that is over and is no value of its domain names none that is held.
            Err(_unread) if matches!(valid, Valid::Over) => continue,
            Err(source) => {
                return Err(FeedError::Identifier {
                    system: system.to_owned(),
                    source,
                });
            }
        };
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
    carried.dedup_by(|a, b| {
        let same = a.is(b);
        if same
            && valid == Valid::Now
            && let Some(stays) = &mut b.validity
        {
            // Nobody knows from when the patient has it when one of the two states no start.
            let other = a.validity.as_ref().and_then(|one| one.begins_from);
            stays.begins_from = stays.begins_from.min(other);
        }
        same
    });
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
    /// another holder or its last day was taken back, the last there is for a period without an
    /// end, and `None` for no period.
    pub ending: Option<i64>,
    /// When it began, as [`record::began`] reads it.
    pub began: jiff::Timestamp,
    /// What the questions on whose it is say ([`crate::feed::waiting`]).
    pub question: Question,
    /// Whether it is the patient's the message is about.
    pub holder: Holder,
}

/// The [`Locked::ending`] of a record whose identifier had another holder, of one that was
/// removed once, and of one whose last day was taken back once it was over.
const REISSUED: i64 = i64::MIN;
const RETURNED: i64 = i64::MIN + 1;
const LIFTED: i64 = i64::MIN + 2;

/// The columns of a held record a lock reads: its id, its head, whether it is active and
/// removed, its person, when it began, its [`Locked::ending`], whether a question
/// stands on it, whether an answer keeps a death and whether its patient died (`None` when its
/// version was written while the lock waited).
type LockedRow = (
    Uuid,
    i32,
    bool,
    bool,
    Option<Uuid>,
    i64,
    Option<i64>,
    bool,
    bool,
    Option<bool>,
);

impl Locked {
    /// Returns the held record of `row`, locked with nothing asked of its holder.
    fn held(row: LockedRow) -> Result<Self, StoreError> {
        let (id, head, active, removed, person, began, ending, standing, kept, dead) = row;
        Ok(Self {
            id: RecordId::from_uuid(id),
            created: false,
            head,
            active,
            removed,
            person: person.map(PersonId::from_uuid),
            ending,
            began: record::began(began)?,
            question: Question::of(standing, kept).on_dead(dead != Some(false)),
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
        (kept, dead): (bool, bool),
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
            question: Question::of(false, kept).on_dead(dead),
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

    /// Whether a last day of the identifier that was over was taken back by a message that does
    /// not say that it is the later one (#1437).
    pub(super) fn lifted(&self) -> bool {
        self.ending == Some(LIFTED)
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
            ".lifted THEN (-9223372036854775806)::bigint WHEN ",
            $r,
            ".own_period IS NOT NULL THEN coalesce((extract(epoch FROM ",
            $r,
            ".own_doubt_at) * 1000000)::bigint, 9223372036854775807) END"
        )
    };
}

/// Whether the patient of the version `$v` died, in SQL.
macro_rules! dead {
    ($v:literal) => {
        concat!(
            "(",
            $v,
            ".demographics ? 'deceasedDateTime' OR coalesce(",
            $v,
            ".demographics ->> 'deceasedBoolean' = 'true', false))"
        )
    };
}
pub(super) use dead;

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
        ", r.standing, r.death_kept, (SELECT ",
        dead!("v"),
        " FROM pix.source_record_version v
                 WHERE v.record_id = r.id AND v.version = r.head_version)
         FROM pix.source_record r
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

/// [`lock_seeing_domains`]'s statement, written once and borrowed: sqlx copies any other text.
static LOCK_SEEING_DOMAINS: LazyLock<String> = LazyLock::new(|| {
    format!(
        "SELECT f.fingerprint, r.id, r.head_version, r.active, r.removed, r.person_id, r.ending,
                    CASE WHEN $3 THEN v.demographics::text END, CASE WHEN $3 THEN v.stated END,
                    r.began, r.standing, r.death_kept, {} AS dead
             FROM (SELECT {} AS fingerprint) AS f
             LEFT JOIN LATERAL (
                 SELECT s.id, s.head_version, s.active, s.removed_at IS NOT NULL AS removed,
                        (SELECT l.person_id FROM pix.link l
                         WHERE l.record_id = s.id AND upper_inf(l.valid)) AS person_id,
                        extract(epoch FROM s.created_at)::bigint AS began,
                        s.standing, s.death_kept,
                        {} AS ending
                 FROM pix.source_record s
                 WHERE s.domain_id = $1 AND s.identifier_hmac = $2 AND s.former = 0
                 FOR UPDATE OF s
             ) AS r ON true
             LEFT JOIN LATERAL (
                 SELECT p.demographics, p.stated FROM pix.source_record_version p
                 WHERE p.record_id = r.id AND p.version = r.head_version
             ) AS v ON true",
        dead!("v"),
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
        Option<bool>,
        Option<bool>,
        Option<bool>,
    );
    let sql = Cow::Borrowed(LOCK_SEEING_DOMAINS.as_str());
    let row: Row = sqlx::query_as(sqlx::AssertSqlSafe(sql))
        .bind(domain.uuid())
        .bind(hmac.as_slice())
        .bind(completing)
        .fetch_one(&mut *connection)
        .await?;
    let (fingerprint, id, head, active, removed, person, ending, text, stated, ..) = row;
    let (.., began, standing, kept, dead) = row;
    let locked = match (id, head, active, removed, began) {
        (Some(id), Some(head), Some(active), Some(removed), Some(began)) => {
            let (asked, kept) = (standing == Some(true), kept == Some(true));
            let row = (
                id, head, active, removed, person, began, ending, asked, kept, dead,
            );
            Some(Locked::held(row)?)
        }
        _ => None,
    };
    let head = text.map(|text| Head::read(text, stated.as_deref()));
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
        question: Question::default(),
        holder: Holder::Settled,
    })
}

/// Writes the end `ending` that a message of the time `at` states of the identifier `record` is
/// fed under, `None` for one its Source states no period of. It `lifts` one that was over when it
/// takes that back and does not say that it is the later message.
pub(super) async fn end_own(
    connection: &mut PgConnection,
    record: RecordId,
    (ending, at, lifts): (Option<&Ending>, Option<jiff::Timestamp>, bool),
) -> Result<(), StoreError> {
    let moment = |at: Option<jiff::Timestamp>| at.map(jiff::Timestamp::as_microsecond);
    sqlx::query(
        "UPDATE pix.source_record
         SET dated = dated OR $2::text IS NOT NULL, own_period = $2,
             own_from_at = timestamptz 'epoch' + $7::bigint * interval '1 microsecond',
             own_doubt_at = timestamptz 'epoch' + $3::bigint * interval '1 microsecond',
             own_over_at = timestamptz 'epoch' + $4::bigint * interval '1 microsecond',
              own_stated_at = timestamptz 'epoch' + $5::bigint * interval '1 microsecond',
             lifted = lifted OR $6
         WHERE id = $1",
    )
    .bind(record.uuid())
    .bind(ending.map(|ending| ending.period.as_str()))
    .bind(moment(ending.and_then(|ending| ending.doubt_from)))
    .bind(moment(ending.and_then(|ending| ending.over_from)))
    .bind(moment(at))
    .bind(lifts)
    .bind(moment(ending.and_then(|ending| ending.begins_from)))
    .execute(&mut *connection)
    .await?;
    Ok(())
}

/// Writes that the message `at` was the last to state a period of the identifier `record` is fed
/// under, and leaves the one held.
pub(super) async fn stated_own(
    connection: &mut PgConnection,
    record: RecordId,
    at: Option<jiff::Timestamp>,
) -> Result<(), StoreError> {
    sqlx::query(
        "UPDATE pix.source_record
         SET own_stated_at = timestamptz 'epoch' + $2::bigint * interval '1 microsecond'
         WHERE id = $1",
    )
    .bind(record.uuid())
    .bind(at.map(jiff::Timestamp::as_microsecond))
    .execute(&mut *connection)
    .await?;
    Ok(())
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
