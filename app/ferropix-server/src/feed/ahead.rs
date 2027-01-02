// SPDX-FileCopyrightText: Cadasto B.V.
// SPDX-License-Identifier: BUSL-1.1

//! The identifiers whose period begins later, kept beside their record (#1346).
//!
//! A Source can state today the number a patient has from next month, and sends
//! nothing on that day. So an identifier of an `authoritative` domain whose period
//! has not begun is kept apart from those the record carries: no match finds a record by it,
//! and an answer and a comparison of two persons read it from its first moment on
//! ([`crate::store::xref`], [`crate::store::held`]). [`crate::feed::ended`] adds it
//! to the record after that. The next period of the identifier a record is fed under waits
//! here too: the record keeps the last day held of it until then.
//!
//! A row is of the version whose message stated it, and stands until a later
//! message states the identifiers of the record again (`pix.still_ahead`). FHIR R4
//! `Identifier.period` says when an identifier is valid and not how one is kept
//! before that: our own design.

use sqlx::PgConnection;
use uuid::Uuid;

use crate::feed::gained::Declined;
use crate::feed::write::{Carried, Locked};
use crate::store::StoreError;
use crate::store::record::{DomainId, RecordId};
use crate::store::seal::{SealError, Sealer};
use crate::store::xref::begun;

/// The period of the identifier the record `$r` is fed under that waits beside it, the one that
/// begins last, `NULL` when none does.
macro_rules! own_ahead {
    ($r:literal) => {
        concat!(
            "(SELECT a.period FROM pix.identifier_ahead a
              WHERE a.record_id = ",
            $r,
            ".id AND a.domain_id = ",
            $r,
            ".domain_id AND a.identifier_hmac = ",
            $r,
            ".identifier_hmac AND a.due_at IS NOT NULL
                AND pix.still_ahead(a.record_id, a.version, ",
            $r,
            ".head_version)
              ORDER BY a.from_at DESC LIMIT 1)"
        )
    };
}

pub(super) use own_ahead;

/// Keeps `numbers`, which the version `version` of `record` states and which begin
/// later, each with whether it states it alone: a statement for each, and none for a message
/// that states none.
pub(super) async fn keep(
    connection: &mut PgConnection,
    keys: &Sealer,
    (record, version): (RecordId, i32),
    numbers: &[(Carried, bool)],
) -> Result<(), StoreError> {
    for (number, alone) in numbers {
        let Some(validity) = &number.validity else {
            continue;
        };
        let domain = number.domain.uuid();
        let (sealed, plain) = if number.sensitive {
            (Some(keys.seal(domain, &number.value)?), None)
        } else {
            (None, Some(number.value.expose()))
        };
        let moment = |at: Option<jiff::Timestamp>| at.map(jiff::Timestamp::as_microsecond);
        sqlx::query(
            "WITH dated AS (
                 UPDATE pix.source_record SET dated = true WHERE id = $1 AND dated IS NOT TRUE
             )
             INSERT INTO pix.identifier_ahead
                 (record_id, version, domain_id, identifier_hmac, identifier_sealed,
                  identifier_value, key_id, period, from_at, over_at, due_at, doubt_at,
                  alone)
             SELECT $1, $2, $3, $4, $5, $6, $7, $8, t.from_at,
                    timestamptz 'epoch' + $10::bigint * interval '1 microsecond', t.from_at,
                    timestamptz 'epoch' + $11::bigint * interval '1 microsecond', $12
             FROM (SELECT timestamptz 'epoch' + $9::bigint * interval '1 microsecond') t (from_at)",
        )
        .bind(record.uuid())
        .bind(version)
        .bind(domain)
        .bind(number.hmac.as_slice())
        .bind(sealed)
        .bind(plain)
        .bind(keys.key_id().as_bytes().as_slice())
        .bind(&validity.period)
        .bind(moment(validity.begins_from))
        .bind(moment(validity.over_from))
        .bind(moment(validity.doubt_from))
        .bind(alone)
        .execute(&mut *connection)
        .await?;
    }
    Ok(())
}

/// Makes the periods of the identifier `record` is fed under that waited beside the version
/// `head` wait beside `version`, whose message states the one that begins on `from`: those that
/// end before that day, and every one when it is `None` and the message states none that counts.
///
/// What a message leaves out says nothing of a period sent before (#1439).
pub(super) async fn stay(
    connection: &mut PgConnection,
    record: RecordId,
    (head, version): (i32, i32),
    from: Option<&str>,
) -> Result<(), StoreError> {
    sqlx::query(
        "UPDATE pix.identifier_ahead a
         SET version = CASE WHEN s.stays THEN $3 ELSE a.version END,
             due_at = CASE WHEN s.stays THEN a.due_at END
         FROM pix.source_record r
         JOIN pix.identifier_ahead w
             ON w.record_id = r.id AND w.domain_id = r.domain_id
            AND w.identifier_hmac = r.identifier_hmac
         CROSS JOIN LATERAL (
             SELECT $4::text IS NULL OR (
                 split_part(w.period, '/', 2) <> ''
                 AND split_part(w.period, '/', 2) COLLATE \"C\" < $4::text
             ) AS stays
         ) s
         WHERE r.id = $1 AND a.id = w.id AND a.due_at IS NOT NULL
           AND pix.still_ahead(a.record_id, a.version, $2)",
    )
    .bind(record.uuid())
    .bind(head)
    .bind(version)
    .bind(from)
    .execute(&mut *connection)
    .await?;
    Ok(())
}

/// Gives `record` the period that began of the identifier it is fed under, which waited beside
/// it, in the place of the one held: when that ends first, or when its message stated it alone. A
/// record that was merged or removed has it as well, for its survivor and for when it is back. The
/// start stays that of the one held when no day is between the two.
pub(super) async fn begin(
    connection: &mut PgConnection,
    record: RecordId,
) -> Result<(), StoreError> {
    sqlx::query(concat!(
        "UPDATE pix.source_record r
         SET own_period = b.period, own_over_at = b.over_at,
             own_doubt_at = coalesce(b.doubt_at, b.over_at),
             own_from_at = CASE WHEN r.own_over_at < b.from_at THEN b.from_at
                                ELSE r.own_from_at END
         FROM (
             SELECT a.period, a.from_at, a.over_at, a.doubt_at, a.alone
             FROM pix.source_record s
             JOIN pix.identifier_ahead a
                 ON a.domain_id = s.domain_id AND a.identifier_hmac = s.identifier_hmac AND ",
        begun!("s.id", "s.head_version"),
        "
             WHERE s.id = $1
             ORDER BY a.alone DESC, a.over_at DESC NULLS FIRST LIMIT 1
         ) b
         WHERE r.id = $1 AND r.former = 0
           AND (b.alone OR r.own_over_at < coalesce(b.over_at, 'infinity'))",
    ))
    .bind(record.uuid())
    .execute(&mut *connection)
    .await?;
    Ok(())
}

/// Ends the wait of the periods of the identifier `record` is fed under, which it passes on.
pub(super) async fn passed(
    connection: &mut PgConnection,
    record: RecordId,
) -> Result<(), StoreError> {
    sqlx::query(
        "UPDATE pix.identifier_ahead a SET due_at = NULL
         FROM pix.source_record r
         WHERE r.id = $1 AND a.record_id = r.id AND a.domain_id = r.domain_id
           AND a.identifier_hmac = r.identifier_hmac AND a.due_at IS NOT NULL",
    )
    .bind(record.uuid())
    .execute(&mut *connection)
    .await?;
    Ok(())
}

/// Makes the identifiers that waited beside the version `head` of `record` wait
/// beside its current one, which no message made.
pub(super) async fn follow(
    connection: &mut PgConnection,
    record: RecordId,
    head: i32,
) -> Result<(), StoreError> {
    sqlx::query(
        "UPDATE pix.identifier_ahead a SET version = r.head_version
         FROM pix.source_record r
         WHERE r.id = $1 AND a.record_id = r.id AND a.due_at IS NOT NULL AND a.version <= $2
           AND pix.still_ahead(a.record_id, a.version, $2)",
    )
    .bind(record.uuid())
    .bind(head)
    .execute(&mut *connection)
    .await?;
    Ok(())
}

/// Adds to `declined` the identifiers that wait beside `subsumed`, which a merge gives
/// to nobody. The one it is fed under goes on naming the survivor, so the next period of that one
/// waits on, beside the version of the merge, and is none of them.
pub(super) async fn left(
    connection: &mut PgConnection,
    subsumed: &Locked,
    declined: &mut Vec<Declined>,
) -> Result<(), StoreError> {
    let merged = (subsumed.head, subsumed.head.saturating_add(1));
    stay(&mut *connection, subsumed.id, merged, None).await?;
    let rows: Vec<(Uuid, Vec<u8>)> = sqlx::query_as(
        "SELECT a.domain_id, a.identifier_hmac FROM pix.identifier_ahead a
         WHERE a.record_id = $1 AND a.due_at IS NOT NULL AND a.version <= $2
           AND pix.still_ahead(a.record_id, a.version, $2)
         ORDER BY a.domain_id, a.identifier_hmac",
    )
    .bind(subsumed.id.uuid())
    .bind(subsumed.head)
    .fetch_all(&mut *connection)
    .await?;
    for (domain, hmac) in rows {
        let hmac = hmac.try_into().map_err(|_short| SealError::Malformed)?;
        let key = (DomainId::from_uuid(domain), hmac);
        if !declined.contains(&key) {
            declined.push(key);
        }
    }
    Ok(())
}
