// SPDX-FileCopyrightText: Cadasto B.V.
// SPDX-License-Identifier: BUSL-1.1

//! The identifiers whose period ends or begins while the store holds them (#1346).
//!
//! FHIR R4 `Identifier.period` is the "time period during which identifier
//! is/was valid for use", and CX-7 and CX-8 of HL7 v2.5.1 §2.A.14.7 and §2.A.14.8 the
//! first and the last date on which one is valid. After its last moment an identifier
//! of an `authoritative` domain is what a retired one is in a message: it links to
//! nobody, conflicts with nothing and is answered to nobody. Before its first one it
//! waits beside its record (`pix.identifier_ahead`).
//!
//! The answers compare the end and the start themselves ([`crate::store::xref`]). [`step`]
//! then writes the record without it, or with one that begins, in a version that is
//! the one before it with that one change, received when that was: its Source sent
//! nothing. The version before keeps what it held. The record stays in its person, and
//! nobody is joined by the clock: a match by a number that begins waits for the next
//! message. The identifier a record is fed under leaves the version too, and the record
//! keeps it as its own, which finds nobody (#1374). No specification governs the pass: our
//! own design.

use std::time::Duration;

use jiff::Timestamp;
use sqlx::PgConnection;
use uuid::Uuid;

use crate::feed::FeedError;
use crate::feed::announce::{self, Change};
use crate::feed::{ahead, write};
use crate::store::identifier::Validity;
use crate::store::record::{PersonId, RecordId};
use crate::store::xref::begun;
use crate::store::{Store, StoreError};

/// The records one step takes.
const STEP: i64 = 64;

/// How long a record that failed waits for its next try, so that it holds up no other.
const RETRY: &str = "15 minutes";

/// The head version of `$1` and its person, when that version carries an identifier that
/// is over, or one begins that it does not carry, or carries for less long, or that its message
/// stated alone: a renewed number takes over from its period before.
const HOLDING: &str = concat!(
    "SELECT r.head_version,
            (SELECT l.person_id FROM pix.link l WHERE l.record_id = r.id AND upper_inf(l.valid))
     FROM pix.source_record r
     WHERE r.id = $1 AND r.active AND r.removed_at IS NULL AND (EXISTS (
         SELECT 1 FROM pix.identifier_period p
         JOIN pix.carried_identifier c ON c.id = p.carried_id
         WHERE p.record_id = r.id AND p.version = r.head_version AND p.over_at <= now()
     ) OR EXISTS (
         SELECT 1 FROM pix.identifier_ahead a
         WHERE ",
    begun!("r.id", "r.head_version"),
    " AND NOT EXISTS (
             SELECT 1 FROM pix.carried_identifier c
             LEFT JOIN pix.identifier_period p ON p.carried_id = c.id
             WHERE c.record_id = r.id AND c.version = r.head_version
               AND c.domain_id = a.domain_id AND c.identifier_hmac = a.identifier_hmac
               AND NOT a.alone AND (p.over_at IS NULL OR p.over_at >= a.over_at)
         )
     ))"
);

/// Writes the version after `$2` of the record `$1`: the same one, without the
/// identifiers that are over and with those that began.
const CHANGED: &str = concat!(
    "WITH written AS (
         INSERT INTO pix.source_record_version
             (record_id, version, demographics, received_at, channel, request_id, stated)
         SELECT v.record_id, v.version + 1, v.demographics, v.received_at, v.channel,
                v.request_id, v.stated
         FROM pix.source_record_version v WHERE v.record_id = $1 AND v.version = $2
         RETURNING record_id, version
     ), kept AS (
         SELECT DISTINCT ON (h.domain_id, h.identifier_hmac) h.*,
                CASE WHEN bool_and(h.from_at IS NOT NULL) OVER same
                     THEN min(h.from_at) OVER same END AS begins
         FROM (
             SELECT c.id, c.domain_id, c.identifier_hmac, c.identifier_sealed,
                    c.identifier_value, c.key_id, p.period, p.over_at, p.doubt_at,
                    p.from_at, false AS alone
             FROM pix.carried_identifier c
             LEFT JOIN pix.identifier_period p ON p.carried_id = c.id
             WHERE c.record_id = $1 AND c.version = $2
               AND (p.over_at IS NULL OR p.over_at > now())
             UNION ALL
             SELECT NULL, a.domain_id, a.identifier_hmac, a.identifier_sealed,
                    a.identifier_value, a.key_id, a.period, a.over_at, a.doubt_at,
                    a.from_at, a.alone
             FROM pix.source_record r JOIN pix.identifier_ahead a ON ",
    begun!("r.id", "r.head_version"),
    "
             WHERE r.id = $1
         ) h
         WINDOW same AS (PARTITION BY h.domain_id, h.identifier_hmac)
         ORDER BY h.domain_id, h.identifier_hmac, h.alone DESC, h.over_at DESC NULLS FIRST, h.id
     ), carried AS (
         INSERT INTO pix.carried_identifier
             (record_id, version, domain_id, identifier_hmac, identifier_sealed,
              identifier_value, key_id)
         SELECT w.record_id, w.version, k.domain_id, k.identifier_hmac, k.identifier_sealed,
                k.identifier_value, k.key_id
         FROM kept k CROSS JOIN written w
         ORDER BY k.domain_id, k.identifier_hmac
         RETURNING id, record_id, version, domain_id, identifier_hmac
     ), given AS (
         INSERT INTO pix.identifier_given (carried_id, record_id, version, given_by, given_at)
         SELECT n.id, n.record_id, n.version, g.given_by, g.given_at
         FROM carried n
         JOIN kept k USING (domain_id, identifier_hmac)
         JOIN pix.identifier_given g ON g.carried_id = k.id
     ), dated AS (
         INSERT INTO pix.identifier_period
             (carried_id, record_id, version, period, over_at, due_at, doubt_at, from_at)
         SELECT n.id, n.record_id, n.version, k.period, k.over_at,
                CASE WHEN k.over_at > now() THEN k.over_at END, k.doubt_at, k.begins
         FROM carried n JOIN kept k USING (domain_id, identifier_hmac)
         WHERE k.period IS NOT NULL
     ), block AS (
         UPDATE pix.record_block b
         SET carried = (SELECT string_agg(uuid_send(k.domain_id) || k.identifier_hmac, ''::bytea
                                          ORDER BY k.domain_id, k.identifier_hmac)
                        FROM kept k)
         WHERE b.record_id = $1
     )
     UPDATE pix.source_record r SET head_version = w.version
     FROM written w WHERE r.id = w.record_id"
);

/// Takes the identifiers that are over out of the next records that hold one, and
/// adds those that begin.
///
/// Each record has a transaction of its own that announces it. Returns how long
/// until there is more to do: no time at all when it did any, and `None` when no
/// identifier the store holds has an end or a start to come. A record that fails is
/// logged, waits a quarter of an hour and holds up no other. An identifier that is over is not
/// answered meanwhile.
///
/// # Errors
/// Returns [`StoreError::Query`] when what is due cannot be read.
pub async fn step(store: &Store) -> Result<Option<Duration>, StoreError> {
    let due: Vec<Uuid> = sqlx::query_scalar(
        "SELECT DISTINCT d.record_id FROM (
             (SELECT p.record_id FROM pix.identifier_period p
              WHERE p.due_at <= now() ORDER BY p.due_at LIMIT $1)
             UNION ALL
             (SELECT a.record_id FROM pix.identifier_ahead a
              WHERE a.due_at <= now() ORDER BY a.due_at LIMIT $1)
         ) d ORDER BY d.record_id",
    )
    .bind(STEP)
    .fetch_all(store.pool())
    .await?;
    let more = !due.is_empty();
    let mut taken = 0_u64;
    for record in due {
        match change(store, record).await {
            Ok(changed) => taken = taken.saturating_add(u64::from(changed)),
            Err(error) => {
                tracing::error!(%record, error = %ferrohealth_server::run::chain(&error), "an identifier whose period ended or began is not changed yet");
                later(store, record).await?;
            }
        }
    }
    if taken > 0 {
        store.announced();
        tracing::info!(
            records = taken,
            "identifiers whose period ended or began are changed"
        );
    }
    if more {
        return Ok(Some(Duration::ZERO));
    }
    let next: Option<f64> = sqlx::query_scalar(
        "SELECT extract(epoch FROM least(
                    (SELECT min(p.due_at) FROM pix.identifier_period p),
                    (SELECT min(a.due_at) FROM pix.identifier_ahead a)
                ) - now())::double precision",
    )
    .fetch_one(store.pool())
    .await?;
    Ok(next.map(|seconds| Duration::from_secs_f64(seconds.clamp(0.001, 86_400.0))))
}

/// Makes the identifiers of `record` due at `now()` wait for [`RETRY`].
async fn later(store: &Store, record: Uuid) -> Result<(), StoreError> {
    for statement in [
        "UPDATE pix.identifier_period SET due_at = now() + $2::text::interval
         WHERE record_id = $1 AND due_at <= now()",
        "UPDATE pix.identifier_ahead SET due_at = now() + $2::text::interval
         WHERE record_id = $1 AND due_at <= now()",
    ] {
        sqlx::query(statement)
            .bind(record)
            .bind(RETRY)
            .execute(store.pool())
            .await?;
    }
    Ok(())
}

/// Takes the identifiers that are over out of `record` and adds those that begin,
/// unless another server or a newer message did meanwhile, and returns whether it
/// changed any.
async fn change(store: &Store, record: Uuid) -> Result<bool, FeedError> {
    let mut transaction = store.pool().begin().await.map_err(StoreError::from)?;
    write::hold_records(&mut transaction, &[record]).await?;
    let changed = changed(&mut transaction, store, record).await?;
    transaction.commit().await.map_err(StoreError::from)?;
    Ok(changed)
}

/// Lets the locked `record`, which was removed or is fed under an identifier that may be
/// over, pass it on: it keeps its versions and its person, and the identifier is the key of the record
/// of the next patient fed under it. For a record that was removed it is over since then, and for
/// one whose number a steward gives to the next patient it is over `since` they had it, also when
/// its Source stated no end.
pub(super) async fn pass_on(
    connection: &mut PgConnection,
    store: &Store,
    record: RecordId,
    since: Option<Timestamp>,
) -> Result<(), FeedError> {
    sqlx::query(
        "UPDATE pix.source_record r SET former = (
             SELECT max(o.former) + 1 FROM pix.source_record o
             WHERE o.domain_id = r.domain_id AND o.identifier_hmac = r.identifier_hmac
         ), own_doubt_at = least(r.own_doubt_at, r.removed_at, s.since),
            own_over_at = least(r.own_over_at, r.removed_at, s.since)
         FROM (SELECT timestamptz 'epoch' + $2::bigint * interval '1 microsecond') s (since)
         WHERE r.id = $1",
    )
    .bind(record.uuid())
    .bind(since.map(Timestamp::as_microsecond))
    .execute(&mut *connection)
    .await
    .map_err(StoreError::from)?;
    ahead::passed(&mut *connection, record).await?;
    changed(connection, store, record.uuid()).await?;
    Ok(())
}

/// Returns the period held of the identifier `record` is fed under, `None` when its Source
/// stated none.
pub(super) async fn own_period(
    connection: &mut PgConnection,
    record: RecordId,
) -> Result<Option<String>, StoreError> {
    let sql = "SELECT own_period FROM pix.source_record WHERE id = $1";
    let period = sqlx::query_scalar(sql).bind(record.uuid());
    Ok(period.fetch_one(connection).await?)
}

/// A period as stored: what was stated, and when it begins, may be over and is over.
type HeldRow = (String, Option<i64>, Option<i64>, Option<i64>);

/// Returns the end held of the identifier the locked `record` is fed under, `None` when its
/// Source stated none and when the next period of it has begun, which the pass writes.
pub(super) async fn held(
    connection: &mut PgConnection,
    record: RecordId,
) -> Result<Option<Validity>, StoreError> {
    let row: Option<HeldRow> = sqlx::query_as(concat!(
        "SELECT coalesce(b.period, r.own_period),
                    (extract(epoch FROM CASE WHEN b.from_at > r.own_over_at THEN b.from_at
                                             ELSE r.own_from_at END) * 1000000)::bigint,
                    (extract(epoch FROM CASE WHEN b.period IS NULL THEN r.own_doubt_at
                                             ELSE b.doubt_at END) * 1000000)::bigint,
                    (extract(epoch FROM CASE WHEN b.period IS NULL THEN r.own_over_at
                                             ELSE b.over_at END) * 1000000)::bigint
             FROM pix.source_record r
             LEFT JOIN LATERAL (
                 SELECT a.period, a.from_at, a.over_at, a.doubt_at, a.alone
                 FROM pix.identifier_ahead a
                 WHERE a.domain_id = r.domain_id AND a.identifier_hmac = r.identifier_hmac AND ",
        begun!("r.id", "r.head_version"),
        "
                 ORDER BY a.alone DESC, a.over_at DESC NULLS FIRST LIMIT 1
             ) b ON b.alone OR r.own_over_at < coalesce(b.over_at, 'infinity')
             WHERE r.id = $1 AND r.own_period IS NOT NULL
               AND (b.period IS NOT NULL OR r.own_over_at IS NOT NULL)",
    ))
    .bind(record.uuid())
    .fetch_optional(connection)
    .await?;
    let Some((period, begins, doubt, Some(over))) = row else {
        return Ok(None);
    };
    let moment = |at: i64| {
        Timestamp::from_microsecond(at)
            .map_err(|range| StoreError::from(sqlx::Error::Decode(Box::new(range))))
    };
    Ok(Some(Validity {
        period,
        begins_from: begins.map(moment).transpose()?,
        doubt_from: doubt.map(moment).transpose()?,
        over_from: Some(moment(over)?),
    }))
}

/// Does what [`change`] does over the locked `record`.
async fn changed(
    transaction: &mut PgConnection,
    store: &Store,
    record: Uuid,
) -> Result<bool, FeedError> {
    ahead::begin(&mut *transaction, RecordId::from_uuid(record)).await?;
    let holding: Option<(i32, Option<Uuid>)> = sqlx::query_as(HOLDING)
        .bind(record)
        .fetch_optional(&mut *transaction)
        .await
        .map_err(StoreError::from)?;
    if let Some((head, person)) = holding {
        sqlx::query(CHANGED)
            .bind(record)
            .bind(head)
            .execute(&mut *transaction)
            .await
            .map_err(StoreError::from)?;
        if let Some(person) = person.map(PersonId::from_uuid) {
            write::advisory(&mut *transaction, vec![write::person_key(person)]).await?;
            announce::announce(&mut *transaction, store, &[Change::Updated(person)]).await?;
        }
    }
    for statement in [
        "UPDATE pix.identifier_period SET due_at = NULL
         WHERE record_id = $1 AND due_at IS NOT NULL AND over_at <= now()",
        "UPDATE pix.identifier_ahead SET due_at = NULL
         WHERE record_id = $1 AND due_at IS NOT NULL AND from_at <= now()",
    ] {
        sqlx::query(statement)
            .bind(record)
            .execute(&mut *transaction)
            .await
            .map_err(StoreError::from)?;
    }
    if let Some((head, _)) = holding {
        ahead::follow(&mut *transaction, RecordId::from_uuid(record), head).await?;
    }
    Ok(holding.is_some())
}
