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
//! names, the trigger event, the person and the first error code, which a
//! source's page shows (#1134). No specification governs the receipts:
//! our own design.

use sqlx::PgPool;

use crate::store::StoreError;
use crate::store::record::PersonId;

/// Returns the code the message `control_id` of `sender` was acknowledged
/// with, `None` when it was not received before.
///
/// # Errors
/// Returns [`StoreError::Query`] when the statement fails.
pub async fn answered(
    pool: &PgPool,
    sender: &str,
    control_id: &str,
) -> Result<Option<String>, StoreError> {
    Ok(sqlx::query_scalar(
        "SELECT ack_code FROM pix.v2_receipt WHERE sending_facility = $1 AND control_id = $2",
    )
    .bind(sender)
    .bind(control_id)
    .fetch_optional(pool)
    .await?)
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
    /// The HL7 table 0357 code of the first error.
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
