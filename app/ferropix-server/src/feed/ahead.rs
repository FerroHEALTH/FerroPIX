// SPDX-FileCopyrightText: Cadasto B.V.
// SPDX-License-Identifier: BUSL-1.1

//! The identifiers whose period begins later, kept beside their record (#1346).
//!
//! A Source can state today the number a patient has from next month, and sends
//! nothing on that day. So an identifier of an `authoritative` domain whose period
//! has not begun is kept apart from those the record carries: no match finds a record by it,
//! and an answer and a comparison of two persons read it from its first moment on
//! ([`crate::store::xref`], [`crate::store::held`]). [`crate::feed::ended`] adds it
//! to the record after that.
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

/// Keeps `numbers`, which the version `version` of `record` states and which begin
/// later: a statement for each, and none for a message that states none.
pub(super) async fn keep(
    connection: &mut PgConnection,
    keys: &Sealer,
    (record, version): (RecordId, i32),
    numbers: &[Carried],
) -> Result<(), StoreError> {
    for number in numbers {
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
                  identifier_value, key_id, period, from_at, over_at, due_at)
             SELECT $1, $2, $3, $4, $5, $6, $7, $8, t.from_at,
                    timestamptz 'epoch' + $10::bigint * interval '1 microsecond', t.from_at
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
        .execute(&mut *connection)
        .await?;
    }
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
/// to nobody.
pub(super) async fn left(
    connection: &mut PgConnection,
    subsumed: &Locked,
    declined: &mut Vec<Declined>,
) -> Result<(), StoreError> {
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
