// SPDX-FileCopyrightText: Cadasto B.V.
// SPDX-License-Identifier: BUSL-1.1

//! The version a feed writes of a record, with the identifiers it carries, and what the one
//! statement reads beside it (`docs/architecture.md` §4.3). No specification governs the
//! writes: our own design.

use sqlx::postgres::PgRow;
use sqlx::{PgConnection, Row as _};

use crate::config::section::domain::DomainKind;
use crate::feed::Context;
use crate::feed::change::Stated;
use crate::feed::link::candidates::Binds;
use crate::feed::whose::compared;
use crate::feed::write::{Carried, Locked};
use crate::matching::blocking::Phonetic;
use crate::matching::features::{Changed, FEATURES_VERSION};
use crate::matching::subject::Subject;
use crate::store::identifier::Validity;
use crate::store::record::{Blocks, Demographics, RecordId};
use crate::store::seal::Sealer;
use crate::store::{StoreError, blocking};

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
                NULL::smallint AS features_version,
                CASE WHEN NOT $7
                     THEN (SELECT b.carried FROM pix.record_block b
                           WHERE b.record_id = $1 AND b.carried IS DISTINCT FROM $19)
                END AS carried,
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
/// A record [`write::lock_or_insert`] created already holds `blocks` and names
/// version 1 as its head. Each identifier is sealed in a sensitive domain
/// and plain in another.
///
/// [`write::lock_or_insert`]: crate::feed::write::lock_or_insert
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
    let before: Option<&[u8]> = first.try_get("carried")?;
    let renumbered = before.is_some_and(|before| !before.is_empty());
    let changed = match (holder, first.try_get::<Option<&[u8]>, _>("features")?) {
        (Some(fed), Some(before)) => compared(connection, record, before, (fed, message)).await?,
        _ => Changed::default(),
    };
    mark(connection, record.id, version, carried).await?;
    // A created record has no head before it, so its demographics are new.
    Ok(Written {
        unchanged: unchanged.unwrap_or(false),
        partial: partial.is_some(),
        renumbered,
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

/// Writes on `number` of the version `version` of `record` the period
/// `validity` it is valid for, once.
///
/// Its first moment, its end and the first moment at which it may be over are noted for an
/// `authoritative` domain alone, whose identifiers are taken out when they are over
/// ([`crate::feed::ended`]).
async fn limit(
    connection: &mut PgConnection,
    (record, version): (RecordId, i32),
    number: &Carried,
    validity: &Validity,
) -> Result<(), StoreError> {
    let noted = |moment: Option<jiff::Timestamp>| {
        moment
            .filter(|_moment| number.kind == DomainKind::Authoritative)
            .map(jiff::Timestamp::as_microsecond)
    };
    sqlx::query(
        "WITH dated AS (
             UPDATE pix.source_record SET dated = true WHERE id = $1 AND dated IS NOT TRUE
         )
         INSERT INTO pix.identifier_period
             (carried_id, record_id, version, period, over_at, due_at, doubt_at, from_at)
         SELECT c.id, c.record_id, c.version, $5, e.over_at, e.over_at,
                timestamptz 'epoch' + $7::bigint * interval '1 microsecond',
                timestamptz 'epoch' + $8::bigint * interval '1 microsecond'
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
    .bind(noted(validity.over_from))
    .bind(noted(validity.doubt_from))
    .bind(noted(validity.begins_from))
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
    /// Whether that head carried identifiers, and others than the version does.
    pub renumbered: bool,
    /// What it changed of who the patient is ([`crate::matching::features::changed`]),
    /// nothing when that was not asked.
    pub changed: Changed,
    /// The rows of the other records read.
    pub rows: std::vec::IntoIter<PgRow>,
}
