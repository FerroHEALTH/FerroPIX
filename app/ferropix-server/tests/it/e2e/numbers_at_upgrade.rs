// SPDX-FileCopyrightText: Cadasto B.V.
// SPDX-License-Identifier: BUSL-1.1

//! The queries of the book's upgrade page, run as it prints them over the store, behind
//! `FERROPIX_E2E`: the numbers that end soon, and the patients who can have been written
//! over, over the numbers of a hospital as well (#1450). Every name, date and identifier is synthetic. No specification governs the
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
use sqlx::{AssertSqlSafe, Column, Row as _};

use super::fed_message::{FACES, MIRA};
use super::feeds::condition;
use super::own_number::under;
use super::pixm::{Harness, synthetic_seeds};
use super::waiting_person::{asked, asking, one};
use super::{BSN_SYSTEM, bsn};

/// The queries of the page, in its order.
pub(super) fn queries() -> Vec<String> {
    book::blocks("sql")
        .expect("the book is read")
        .into_iter()
        .filter(|block| block.page.ends_with("operate/upgrades.md"))
        .map(|block| block.body)
        .collect()
}

/// How many rows each query about the numbers that end or pass on finds, in the order of the page.
async fn found(harness: &Harness) -> Vec<usize> {
    let mut counts = Vec::new();
    for query in queries().into_iter().take(4) {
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

#[tokio::test]
async fn the_page_lists_whose_number_ended_by_the_period_before() {
    if !e2e_enabled() {
        return;
    }
    let harness = Harness::start(synthetic_seeds()).await;
    let pool = harness.store.pool();
    let query = queries().into_iter().nth(4).expect("the query");
    let listed = async || -> Vec<(Option<uuid::Uuid>, String, String, String)> {
        sqlx::query_as(AssertSqlSafe(query.clone()))
            .fetch_all(pool)
            .await
            .expect("the query runs")
    };
    sent(&harness, 0, "Mira", &json!({"start": "2021-01-01"})).await;
    let ended = json!({"start": "2010-01-01", "end": "2020-01-31"});
    sent(&harness, 1, "Ilse", &ended).await;
    assert_eq!(0, listed().await.len(), "one goes on, and one ended");
    // As v0.0.78 held the last day of the old card, sent after the new period.
    sqlx::query(
        "UPDATE pix.source_record SET own_period = '/2020-12-31',
                own_doubt_at = '2020-12-31', own_over_at = '2021-01-01'
         WHERE own_period = '2021-01-01/'",
    )
    .execute(pool)
    .await
    .expect("the old day is held");
    let rows = listed().await;
    let [(Some(_person), _source, held, replaced)] = rows.as_slice() else {
        panic!("one number: {}", rows.len());
    };
    assert_eq!(
        ("/2020-12-31", "2021-01-01/"),
        (held.as_str(), replaced.as_str())
    );
}

#[tokio::test]
async fn the_page_counts_and_lists_who_was_written_over_under_a_number_of_the_hospital() {
    if !e2e_enabled() {
        return;
    }
    let mut queries = queries().into_iter().skip(5);
    let (Some(months), Some(records)) = (queries.next(), queries.next()) else {
        panic!("the page has two queries about the numbers of a hospital");
    };
    let rest = queries.count();
    assert_eq!(
        3, rest,
        "the records taken out, the children joined, the last days taken back"
    );
    for face in FACES {
        let mut sent = asking(face).await;
        let pool = sent.store().pool().clone();
        let count = async || -> Vec<(String, i64)> {
            sqlx::query_as(AssertSqlSafe(months.clone()))
                .fetch_all(&pool)
                .await
                .expect("the months")
        };
        // One change at a time is a correction, and so is the name of a patient without one.
        sent.taken(MIRA.local().born("1950-02-01"), &[]).await;
        sent.taken(MIRA.local().given("Mara").born("1950-02-01"), &["name"])
            .await;
        assert_eq!(Vec::<(String, i64)>::new(), count().await, "{face:?}");
        let answered = one(&sent, &asked(&sent, 1).await).await;
        assert!(answered.status.is_success(), "{}", answered.body);
        let now: String = sqlx::query_scalar("SELECT to_char(now(), 'YYYY-MM')")
            .fetch_one(&pool)
            .await
            .expect("the month");
        assert_eq!(vec![(now, 1)], count().await, "{face:?}");
        let rows = sqlx::query(AssertSqlSafe(records.clone()))
            .fetch_all(&pool)
            .await
            .expect("the records");
        let [row] = rows.as_slice() else {
            panic!("one record: {}", rows.len());
        };
        let columns: Vec<&str> = row.columns().iter().map(Column::name).collect();
        assert_eq!(vec!["person_id", "version", "received_at"], columns);
        let person: uuid::Uuid =
            sqlx::query_scalar("SELECT person_id FROM pix.link WHERE upper_inf(valid)")
                .fetch_one(&pool)
                .await
                .expect("the person");
        assert_eq!((person, 4), (row.get(0), row.get::<i32, _>(1)), "{face:?}");
    }
}
