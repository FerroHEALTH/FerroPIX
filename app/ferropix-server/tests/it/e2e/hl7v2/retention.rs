// SPDX-FileCopyrightText: Cadasto B.V.
// SPDX-License-Identifier: BUSL-1.1

//! The retention of the HL7 v2 receipts (`docs/architecture.md` §7): a
//! receipt past it is deleted a batch at a time, and a receipt within it
//! is kept, so a resent message is still acknowledged again.
use ferropix_server::hl7v2::receipt::{self, RETENTION};
use ferropix_testkit::containers::e2e_enabled;

use super::super::pixm::{Harness, synthetic_seeds};

#[tokio::test]
async fn the_receipts_past_the_retention_are_pruned_and_the_fresh_ones_kept() {
    if !e2e_enabled() {
        return;
    }
    let harness = Harness::start(synthetic_seeds()).await;
    for (control, days) in [("OLD-1", 31), ("OLD-2", 45), ("FRESH", 29), ("TODAY", 0)] {
        sqlx::query(
            "INSERT INTO pix.v2_receipt (control_id, sending_facility, received_at, ack_code)
             VALUES ($1, 'EAST|ADT', now() - make_interval(days => $2), 'AA')",
        )
        .bind(control)
        .bind(days)
        .execute(harness.store.pool())
        .await
        .expect("a receipt written");
    }
    let pool = harness.store.pool();
    assert_eq!(
        1,
        receipt::prune(pool, RETENTION, 1).await.expect("pruned"),
        "a batch of one"
    );
    assert_eq!(
        1,
        receipt::prune(pool, RETENTION, 10).await.expect("pruned")
    );
    assert_eq!(
        0,
        receipt::prune(pool, RETENTION, 10).await.expect("pruned")
    );
    let left: Vec<String> =
        sqlx::query_scalar("SELECT control_id FROM pix.v2_receipt ORDER BY control_id")
            .fetch_all(pool)
            .await
            .expect("the receipts read");
    assert_eq!(
        vec!["FRESH", "TODAY"],
        left,
        "the receipts within the retention stay"
    );
    assert_eq!(
        Some(String::from("AA")),
        receipt::answered(pool, "EAST|ADT", "FRESH")
            .await
            .expect("read")
            .map(|answered| answered.code),
        "a message resent within the retention is still known"
    );
}
