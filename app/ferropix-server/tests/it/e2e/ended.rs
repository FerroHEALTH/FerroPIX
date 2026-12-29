// SPDX-FileCopyrightText: Cadasto B.V.
// SPDX-License-Identifier: BUSL-1.1

//! The pass that takes an identifier out of its record when its period ended
//! (#1346), behind `FERROPIX_E2E`. The cases set the noted end back in place of
//! waiting for it. What the answers say is in `periods`.
#![expect(
    clippy::disallowed_types,
    reason = "the test seam: the periods are JSON values"
)]

use std::time::Duration;

use ferropix_server::feed::ended;
use ferropix_server::store::outbox::Wake;
use ferropix_testkit::containers::e2e_enabled;
use ferropix_testkit::synthetic::{HOSPITAL_DOMAIN, LABORATORY_DOMAIN};
use serde_json::json;

use super::feed_sender::{feeding, rows, subscribe};
use super::periods::{fed, valid};
use super::pixm::{Harness, synthetic_seeds};
use super::undone::owner;
use super::{BSN_SYSTEM, assert_blocks_mirror, bsn};

/// Feeds the hospital's `H-1` with the BSN at `0`, valid until a day no case
/// reaches.
async fn limited(harness: &Harness) {
    let period = json!({"end": "2999-01-01"});
    let number = [valid(BSN_SYSTEM, bsn(0).expose(), &period)];
    let own = (HOSPITAL_DOMAIN, "H-1", "Mira");
    let told = fed(harness, own, &number).await;
    assert!(told.is_empty(), "{told:?}");
}

/// Sets every noted end to yesterday.
async fn over(harness: &Harness) {
    let set = sqlx::query(
        "UPDATE pix.identifier_period SET over_at = now() - interval '1 day'
         WHERE over_at IS NOT NULL",
    )
    .execute(harness.store.pool())
    .await
    .expect("the ends are set back");
    assert_eq!(1, set.rows_affected(), "one number has an end");
}

/// The head version of the hospital's record, when it was received, and how many
/// identifiers it carries.
async fn head(harness: &Harness) -> (i32, String, i64) {
    sqlx::query_as(
        "SELECT r.head_version, v.received_at::text,
                (SELECT count(*) FROM pix.carried_identifier c
                 WHERE c.record_id = r.id AND c.version = r.head_version)
         FROM pix.source_record r
         JOIN pix.source_record_version v ON v.record_id = r.id AND v.version = r.head_version
         JOIN pix.identifier_domain d ON d.id = r.domain_id
         WHERE d.system = $1",
    )
    .bind(HOSPITAL_DOMAIN)
    .fetch_one(harness.store.pool())
    .await
    .expect("the head reads")
}

#[tokio::test]
async fn an_ended_number_leaves_its_record_and_the_version_before_keeps_it() {
    if !e2e_enabled() {
        return;
    }
    let harness = Harness::start(synthetic_seeds()).await;
    limited(&harness).await;
    let number = bsn(0);
    let same = [json!({"system": BSN_SYSTEM, "value": number.expose()})];
    fed(&harness, (LABORATORY_DOMAIN, "L-1", "Mira"), &same).await;
    let person = owner(&harness, HOSPITAL_DOMAIN, "H-1").await;
    assert_eq!(person, owner(&harness, LABORATORY_DOMAIN, "L-1").await);
    let waiting = ended::step(&harness.store).await.expect("a step");
    assert!(waiting.is_some_and(|wait| !wait.is_zero()), "it waits");
    let (version, received, carried) = head(&harness).await;
    assert_eq!((1, 2), (version, carried));

    over(&harness).await;
    let done = ended::step(&harness.store).await.expect("a step");
    assert_eq!(Some(Duration::ZERO), done, "it took one out");
    assert_eq!((2, received, 1), head(&harness).await);
    assert_blocks_mirror(harness.store.pool(), "an end").await;
    let kept: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM pix.identifier_period p
         JOIN pix.carried_identifier c ON c.id = p.carried_id WHERE p.version = 1",
    )
    .fetch_one(harness.store.pool())
    .await
    .expect("the history reads");
    assert_eq!(1, kept, "the version before says it was valid until then");
    assert_eq!(None, ended::step(&harness.store).await.expect("a step"));

    for (system, value) in [
        (HOSPITAL_DOMAIN, "H-1"),
        (LABORATORY_DOMAIN, "L-1"),
        (BSN_SYSTEM, number.expose()),
    ] {
        assert_eq!(
            person,
            owner(&harness, system, value).await,
            "the patients stay one, and the laboratory states the number still"
        );
    }
}

#[tokio::test]
async fn an_ended_number_is_told_to_a_subscriber_once() {
    if !e2e_enabled() {
        return;
    }
    let harness = Harness::start(synthetic_seeds()).await;
    limited(&harness).await;
    let store = feeding(&harness, 3, &Wake::default());
    subscribe(
        &store,
        "Patient?_id:missing=false",
        "http://127.0.0.1:9/fhir",
    )
    .await;
    over(&harness).await;
    assert_eq!(0, rows(&store).await.len());
    ended::step(&store).await.expect("a step");
    ended::step(&store).await.expect("a step");
    assert_eq!(1, rows(&store).await.len(), "one message, for one change");
}
