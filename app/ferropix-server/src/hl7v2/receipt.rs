// SPDX-FileCopyrightText: Cadasto B.V.
// SPDX-License-Identifier: BUSL-1.1

//! The receipt of each feed message: its sender, MSH-10 and acknowledgment.
//!
//! A message sent again is acknowledged again with the same code and not
//! applied twice (`docs/architecture.md` §7).
//!
//! The sender is named by MSH-3 and MSH-4 together, so two applications of
//! one facility never share a control id. A receipt is written once the
//! message settled, after its transaction committed; a message refused
//! because the store or the audit spool could not take it leaves none, so
//! the sender's retry is applied. A receipt also keeps the instant MSH-7
//! names, the trigger event, the person and the first error or warning code,
//! which a source's page shows (#1134). No specification governs the receipts:
//! our own design.

use std::time::Duration;

use sqlx::PgPool;

use crate::store::StoreError;
use crate::store::record::PersonId;

/// How a message received before was acknowledged.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Answered {
    /// The acknowledgment code, MSA-1.
    pub code: String,
    /// The HL7 table 0357 code of its first error or warning, `None` for a
    /// message taken whole.
    pub error: Option<String>,
}

/// Returns how the message `control_id` of `sender` was acknowledged, `None`
/// when it was not received before.
///
/// # Errors
/// Returns [`StoreError::Query`] when the statement fails.
pub async fn answered(
    pool: &PgPool,
    sender: &str,
    control_id: &str,
) -> Result<Option<Answered>, StoreError> {
    let row: Option<(String, Option<String>)> = sqlx::query_as(
        "SELECT ack_code, error_code FROM pix.v2_receipt WHERE sending_facility = $1 AND control_id = $2",
    )
    .bind(sender)
    .bind(control_id)
    .fetch_optional(pool)
    .await?;
    Ok(row.map(|(code, error)| Answered { code, error }))
}

/// One message's receipt: what the source's page shows of it.
#[derive(Debug, Clone, Copy)]
pub struct Receipt<'a> {
    /// The sender, MSH-4 and MSH-3 joined by `|`.
    pub sender: &'a str,
    /// MSH-10.
    pub control_id: &'a str,
    /// The acknowledgment code, MSA-1.
    pub code: &'a str,
    /// The instant MSH-7 names, when it names one.
    pub sent_at: Option<jiff::Timestamp>,
    /// The trigger event, MSH-9.2.
    pub event: Option<&'a str>,
    /// The person the message's record is in afterwards.
    pub person: Option<PersonId>,
    /// The HL7 table 0357 code of the first error, or of the first warning
    /// beside an `AA`.
    pub error: Option<&'static str>,
}

/// Records `receipt`; a receipt already written is kept.
///
/// # Errors
/// Returns [`StoreError::Query`] when the statement fails.
pub async fn record(pool: &PgPool, receipt: &Receipt<'_>) -> Result<(), StoreError> {
    sqlx::query(
        "INSERT INTO pix.v2_receipt
             (control_id, sending_facility, ack_code, lag_seconds, event, person_id, error_code)
         VALUES ($1, $2, $3, greatest(0, round(extract(epoch FROM now() - $4::text::timestamptz)))::integer, $5, $6, $7) ON CONFLICT DO NOTHING",
    )
    .bind(receipt.control_id)
    .bind(receipt.sender)
    .bind(receipt.code)
    .bind(receipt.sent_at.map(|at| at.to_string()))
    .bind(receipt.event)
    .bind(receipt.person.map(PersonId::uuid))
    .bind(receipt.error)
    .execute(pool)
    .await?;
    Ok(())
}

/// How long a receipt is kept (`docs/architecture.md` §7): a sender that
/// resends a message within it is acknowledged again, and a source's page
/// reads its day and its last messages within it.
pub const RETENTION: Duration = Duration::from_hours(30 * 24);

/// How often the receipts past [`RETENTION`] are deleted.
pub const PRUNE_EVERY: Duration = Duration::from_hours(1);

/// The most receipts one statement deletes, so one prune holds no long lock.
pub const PRUNE_BATCH: u32 = 1000;

/// Deletes up to `batch` receipts that arrived longer ago than `keep`, and
/// returns how many it deleted.
///
/// # Errors
/// Returns [`StoreError::Query`] when the statement fails.
pub async fn prune(pool: &PgPool, keep: Duration, batch: u32) -> Result<u64, StoreError> {
    let deleted = sqlx::query(
        "DELETE FROM pix.v2_receipt WHERE ctid = ANY(ARRAY(
             SELECT ctid FROM pix.v2_receipt
             WHERE received_at < now() - make_interval(secs => $1::double precision)
             LIMIT $2))",
    )
    .bind(keep.as_secs_f64())
    .bind(i64::from(batch))
    .execute(pool)
    .await?;
    Ok(deleted.rows_affected())
}

/// Starts deleting the receipts past [`RETENTION`] every [`PRUNE_EVERY`]; the
/// MLLP listener starts it and aborts it once it stops accepting.
#[must_use]
pub fn start_pruning(pool: PgPool) -> tokio::task::JoinHandle<()> {
    tokio::spawn(async move {
        let mut every = tokio::time::interval(PRUNE_EVERY);
        every.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
        loop {
            every.tick().await;
            prune_all(&pool).await;
        }
    })
}

/// Deletes every receipt past [`RETENTION`], a batch at a time.
async fn prune_all(pool: &PgPool) {
    let mut total: u64 = 0;
    loop {
        match prune(pool, RETENTION, PRUNE_BATCH).await {
            Ok(deleted) => {
                total = total.saturating_add(deleted);
                if deleted < u64::from(PRUNE_BATCH) {
                    break;
                }
            }
            Err(error) => {
                tracing::error!(error = %ferrohealth_server::run::chain(&error), "the HL7 v2 receipts could not be pruned");
                break;
            }
        }
    }
    if total > 0 {
        tracing::info!(
            deleted = total,
            "HL7 v2 receipts past their retention are pruned"
        );
    }
}
