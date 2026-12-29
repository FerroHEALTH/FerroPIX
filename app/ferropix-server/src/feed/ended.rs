// SPDX-FileCopyrightText: Cadasto B.V.
// SPDX-License-Identifier: BUSL-1.1

//! The identifiers whose period ends while the store holds them (#1346).
//!
//! FHIR R4 `Identifier.period` is the "time period during which identifier
//! is/was valid for use", and CX-8 of HL7 v2.5.1 §2.A.14.8 the last date on
//! which one is "valid and active". After its last moment an identifier of an
//! `authoritative` domain is what a retired one is in a message: it links to
//! nobody, conflicts with nothing and is answered to nobody.
//!
//! The answers compare the end themselves ([`crate::store::xref`]). [`step`]
//! then takes the identifier out of its record, in a version that is the one
//! before it without the identifier, received when that was: its Source sent
//! nothing. The version before keeps it. The record stays in its person, since
//! the link was right when it was made, and nobody is joined by an end. The
//! identifier a record is fed under stays, as long as its Source keeps the
//! record. No specification governs the pass: our own design.

use std::time::Duration;

use uuid::Uuid;

use crate::feed::FeedError;
use crate::feed::announce::{self, Change};
use crate::feed::write;
use crate::store::record::PersonId;
use crate::store::{Store, StoreError};

/// The records one step takes.
const STEP: i64 = 64;

/// The head version of `$1` and its person, when that version carries an
/// identifier that is over beside the one the record is fed under.
const HOLDING: &str = "SELECT r.head_version,
            (SELECT l.person_id FROM pix.link l WHERE l.record_id = r.id AND upper_inf(l.valid))
     FROM pix.source_record r
     WHERE r.id = $1 AND r.active AND r.removed_at IS NULL AND EXISTS (
         SELECT 1 FROM pix.identifier_period p
         JOIN pix.carried_identifier c ON c.id = p.carried_id
         WHERE p.record_id = r.id AND p.version = r.head_version AND p.over_at <= now()
           AND (c.domain_id, c.identifier_hmac)
               IS DISTINCT FROM (r.domain_id, r.identifier_hmac)
     )";

/// Writes the version after `$2` of the record `$1`: the same one, without the
/// identifiers that are over.
const WITHOUT: &str = "WITH written AS (
         INSERT INTO pix.source_record_version
             (record_id, version, demographics, received_at, channel, request_id, stated)
         SELECT v.record_id, v.version + 1, v.demographics, v.received_at, v.channel,
                v.request_id, v.stated
         FROM pix.source_record_version v WHERE v.record_id = $1 AND v.version = $2
         RETURNING record_id, version
     ), kept AS (
         SELECT c.id, c.domain_id, c.identifier_hmac, c.identifier_sealed, c.identifier_value,
                c.key_id, p.period, p.over_at
         FROM pix.carried_identifier c
         JOIN pix.source_record r ON r.id = c.record_id
         LEFT JOIN pix.identifier_period p ON p.carried_id = c.id
         WHERE c.record_id = $1 AND c.version = $2
           AND (p.over_at IS NULL OR p.over_at > now()
                OR (c.domain_id, c.identifier_hmac) = (r.domain_id, r.identifier_hmac))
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
         INSERT INTO pix.identifier_period (carried_id, record_id, version, period, over_at)
         SELECT n.id, n.record_id, n.version, k.period, k.over_at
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
     FROM written w WHERE r.id = w.record_id";

/// Takes the identifiers that are over out of the next records that hold one.
///
/// Each record has a transaction of its own that announces it. Returns how long
/// until there is more to do: no time at all when it did any, and `None` when no
/// identifier the store holds has an end to come. A record that fails is logged and tried again by a later step. Its identifier
/// is not answered meanwhile.
///
/// # Errors
/// Returns [`StoreError::Query`] when what is due cannot be read.
pub async fn step(store: &Store) -> Result<Option<Duration>, StoreError> {
    let due: Vec<Uuid> = sqlx::query_scalar(
        "SELECT DISTINCT d.record_id FROM (
             SELECT p.record_id FROM pix.identifier_period p
             WHERE NOT p.settled AND p.over_at <= now()
             ORDER BY p.over_at LIMIT $1
         ) d ORDER BY d.record_id",
    )
    .bind(STEP)
    .fetch_all(store.pool())
    .await?;
    let (mut settled, mut taken) = (false, 0_u64);
    for record in due {
        match take_out(store, record).await {
            Ok(changed) => {
                settled = true;
                taken = taken.saturating_add(u64::from(changed));
            }
            Err(error) => {
                tracing::error!(%record, error = %ferrohealth_server::run::chain(&error), "an identifier whose period ended is still held");
            }
        }
    }
    if taken > 0 {
        store.announced();
        tracing::info!(
            records = taken,
            "identifiers whose period ended are taken out"
        );
    }
    if settled {
        return Ok(Some(Duration::ZERO));
    }
    let next: Option<f64> = sqlx::query_scalar(
        "SELECT extract(epoch FROM min(p.over_at) - now())::double precision
         FROM pix.identifier_period p WHERE NOT p.settled AND p.over_at > now()",
    )
    .fetch_one(store.pool())
    .await?;
    Ok(next.map(|seconds| Duration::from_secs_f64(seconds.clamp(0.001, 86_400.0))))
}

/// Takes the identifiers that are over out of `record`, unless another server or
/// a newer message did meanwhile, and returns whether it held one.
async fn take_out(store: &Store, record: Uuid) -> Result<bool, FeedError> {
    let mut transaction = store.pool().begin().await.map_err(StoreError::from)?;
    write::hold_records(&mut transaction, &[record]).await?;
    let holding: Option<(i32, Option<Uuid>)> = sqlx::query_as(HOLDING)
        .bind(record)
        .fetch_optional(&mut *transaction)
        .await
        .map_err(StoreError::from)?;
    if let Some((head, person)) = holding {
        sqlx::query(WITHOUT)
            .bind(record)
            .bind(head)
            .execute(&mut *transaction)
            .await
            .map_err(StoreError::from)?;
        if let Some(person) = person.map(PersonId::from_uuid) {
            write::advisory(&mut transaction, vec![write::person_key(person)]).await?;
            announce::announce(&mut transaction, store, &[Change::Updated(person)]).await?;
        }
    }
    sqlx::query(
        "UPDATE pix.identifier_period SET settled = true
         WHERE record_id = $1 AND NOT settled AND over_at <= now()",
    )
    .bind(record)
    .execute(&mut *transaction)
    .await
    .map_err(StoreError::from)?;
    transaction.commit().await.map_err(StoreError::from)?;
    Ok(holding.is_some())
}
