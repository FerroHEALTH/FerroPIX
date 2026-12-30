// SPDX-FileCopyrightText: Cadasto B.V.
// SPDX-License-Identifier: BUSL-1.1

//! The queries of the book's upgrade page, run as it prints them over the store, behind
//! `FERROPIX_E2E`: the numbers that end soon, and the patients who can have been written
//! over. Every name, date and identifier is synthetic. No specification governs the
//! queries: our own design.
#![expect(
    clippy::disallowed_types,
    reason = "the test seam: the bodies and answers are JSON values"
)]

use ferropix_testkit::book;
use ferropix_testkit::containers::e2e_enabled;
use http::Method;
use jiff::{SignedDuration, Timestamp};
use serde_json::{Value, json};
use sqlx::AssertSqlSafe;

use super::feeds::condition;
use super::own_number::under;
use super::pixm::{Harness, synthetic_seeds};
use super::{BSN_SYSTEM, bsn};

/// How many rows each query of the page finds, in the order of the page.
async fn found(harness: &Harness) -> Vec<usize> {
    let queries: Vec<String> = book::blocks("sql")
        .expect("the book is read")
        .into_iter()
        .filter(|block| block.page.ends_with("operate/upgrades.md"))
        .map(|block| block.body)
        .collect();
    let mut counts = Vec::new();
    for query in queries {
        let rows = sqlx::query(AssertSqlSafe(query))
            .fetch_all(harness.store.pool())
            .await
            .expect("the query runs");
        counts.push(rows.len());
    }
    counts
}

/// Feeds the patient `given` under the number at `index` for `period`.
async fn sent(harness: &Harness, index: usize, given: &str, period: &Value) {
    let number = bsn(index);
    under(harness, (BSN_SYSTEM, number.expose()), given, period).await;
}

#[tokio::test]
async fn the_queries_of_the_upgrade_page_find_what_they_say() {
    if !e2e_enabled() {
        return;
    }
    let harness = Harness::start(synthetic_seeds()).await;
    let soon = Timestamp::now() + SignedDuration::from_hours(24 * 5);
    let soon = json!({"start": "2010-01-01", "end": soon.strftime("%F").to_string()});
    let late = json!({"start": "2010-01-01", "end": "2999-12-31"});
    let open = json!({"start": "2010-01-01"});
    sent(&harness, 0, "Mira", &soon).await;
    sent(&harness, 1, "Ilse", &late).await;
    sent(&harness, 2, "Oona", &open).await;
    assert_eq!(
        vec![1, 0, 0, 0],
        found(&harness).await,
        "one number ends soon"
    );

    sent(&harness, 0, "Mira", &open).await;
    assert_eq!(vec![0, 0, 0, 0], found(&harness).await, "its end is lifted");

    sent(&harness, 1, "Ilsa", &late).await;
    assert_eq!(
        vec![0, 1, 0, 0],
        found(&harness).await,
        "a given name changed"
    );

    let uri = format!("/fhir/Patient?{}", condition(BSN_SYSTEM, bsn(2).expose()));
    let answer = harness
        .send(Method::DELETE, &uri, Some(&harness.source()), &[], None)
        .await;
    assert!(answer.status.is_success(), "{}", answer.body);
    assert_eq!(vec![0, 1, 0, 0], found(&harness).await, "removed alone");
    sent(&harness, 2, "Oona", &open).await;
    assert_eq!(vec![0, 1, 1, 0], found(&harness).await, "and sent again");

    sent(&harness, 3, "Mira", &json!({"end": "2020-01-31"})).await;
    let last = json!({"end": "2999-12-31"});
    sent(&harness, 3, "Nora", &last).await;
    let none = found(&harness).await;
    assert_eq!(vec![0, 1, 1, 1], none, "passed on, and no first day held");
    sent(&harness, 3, "Nora", &late).await;
    assert_eq!(vec![0, 1, 1, 0], found(&harness).await, "her first day");
}
