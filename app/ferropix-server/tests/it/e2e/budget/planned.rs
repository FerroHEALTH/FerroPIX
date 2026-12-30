// SPDX-FileCopyrightText: Cadasto B.V.
// SPDX-License-Identifier: BUSL-1.1

//! The statements of an ITI-78, an ITI-119 and an ITI-83 answer of one patient are planned
//! once for a connection and kept, behind `FERROPIX_E2E`. A statement PostgreSQL plans on
//! each request costs more with each table it names, which no count of the buffers it reads
//! shows. A page of several patients is planned for their number, so it names the tables of
//! the periods, the numbers that wait and the master identities only for a patient who has
//! one (#1399). No specification governs a request's cost: our own design.

use std::collections::BTreeMap;

use ferropix_testkit::containers::e2e_enabled;
use ferropix_testkit::fixtures::Fixture;
use ferropix_testkit::synthetic::{HOSPITAL_DOMAIN, LABORATORY_DOMAIN};
use http::StatusCode;

use super::{
    OWN, POPULATION, REQUESTS, feed_both, hold_statistics, populate, send, synthetic_seeds,
};
use crate::e2e::pixm::{Harness, fixture, hospital_identifiers};

/// The requests sent before the count: PostgreSQL plans the first five executions of a
/// prepared statement for their parameters, and compares the plan it keeps after them
/// (PostgreSQL 19, PREPARE, Notes).
const FIRST: usize = 10;

/// How often each prepared statement of the store's one connection was planned for its
/// parameters and how often it ran on the plan kept, by its text.
async fn plans(harness: &Harness) -> BTreeMap<String, (i64, i64)> {
    let rows: Vec<(String, i64, i64)> = sqlx::query_as(sqlx::AssertSqlSafe(format!(
        "/* {OWN} */ SELECT regexp_replace(statement, '\\s+', ' ', 'g'), custom_plans, generic_plans
         FROM pg_prepared_statements WHERE statement NOT LIKE '%{OWN}%'"
    )))
    .fetch_all(harness.store.pool())
    .await
    .expect("the prepared statements read");
    rows.into_iter()
        .map(|(statement, planned, kept)| (statement, (planned, kept)))
        .collect()
}

#[tokio::test]
async fn a_search_a_match_and_a_query_of_one_patient_are_not_planned_on_each_request() {
    if !e2e_enabled() {
        return;
    }
    let harness = Harness::start_on_one_connection(synthetic_seeds()).await;
    hold_statistics(&harness).await;
    let (hospital, _bsn) = feed_both(&harness).await;
    populate(&harness, 0..POPULATION).await;
    let mut planned = Vec::new();
    for name in ["ITI-78 search", "ITI-119 match", "ITI-83 GET"] {
        for _ in 0..FIRST {
            send(&harness, name, &hospital).await;
        }
        let before = plans(&harness).await;
        for _ in 0..REQUESTS {
            let answer = send(&harness, name, &hospital).await;
            assert_eq!(StatusCode::OK, answer.status, "{name}: {}", answer.body);
        }
        let mut ran_on_a_kept_plan = false;
        for (statement, (custom, kept)) in plans(&harness).await {
            let (custom_before, kept_before) = before.get(&statement).copied().unwrap_or_default();
            ran_on_a_kept_plan |= kept > kept_before;
            if custom > custom_before {
                let text: String = statement.chars().take(100).collect();
                planned.push(format!("{name}: {} times: {text}", custom - custom_before));
            }
        }
        assert!(ran_on_a_kept_plan, "{name}: its statements are counted");
    }
    assert!(
        planned.is_empty(),
        "of {REQUESTS} requests each, statements planned anew:\n{}",
        planned.join("\n")
    );
}

/// What a page names only for a patient with a period, a number that waits or a master
/// identity.
const RARE: [&str; 3] = ["identifier_period", "identifier_ahead", "pix.beside"];

/// The two patients of the performance gate (`scripts/perf/gate.sh`): the laboratory's
/// record states no BSN, so nobody joins it to the hospital's of the same name and date.
#[tokio::test]
async fn a_page_of_two_plain_patients_plans_no_table_of_periods_or_master_identities() {
    if !e2e_enabled() {
        return;
    }
    let harness = Harness::start_on_one_connection(synthetic_seeds()).await;
    let (hospital, _bsn) = hospital_identifiers();
    for (domain, value, fed) in [
        (HOSPITAL_DOMAIN, hospital.as_str(), Fixture::FeedHospital),
        (LABORATORY_DOMAIN, "L-200001", Fixture::FeedLaboratory),
    ] {
        let answer = harness.feed(domain, value, &fixture(fed)).await;
        assert_eq!(StatusCode::CREATED, answer.status, "{}", answer.body);
    }
    let mut planned = Vec::new();
    for name in ["ITI-78 search", "ITI-119 match"] {
        let before = plans(&harness).await;
        let answer = send(&harness, name, &hospital).await;
        let entries = answer.json()["entry"].as_array().map_or(0, Vec::len);
        assert_eq!(2, entries, "{name}: {}", answer.body);
        for (statement, runs) in plans(&harness).await {
            let ran = before.get(&statement) != Some(&runs);
            for table in RARE.iter().filter(|table| statement.contains(**table)) {
                if ran {
                    let text: String = statement.chars().take(60).collect();
                    planned.push(format!("{name}: {table} in {text}"));
                }
            }
        }
    }
    assert!(
        planned.is_empty(),
        "nobody on the page has one:\n{}",
        planned.join("\n")
    );
}

/// A question about whose a message is stands on the row a revision locks (#1428), so a
/// message about the patient who has the number asks no table of them.
#[tokio::test]
async fn an_ordinary_revision_runs_no_statement_on_the_questions() {
    if !e2e_enabled() {
        return;
    }
    let harness = Harness::start_on_one_connection(synthetic_seeds()).await;
    let (hospital, _bsn) = hospital_identifiers();
    let feed = fixture(Fixture::FeedHospital);
    for status in [StatusCode::CREATED, StatusCode::OK, StatusCode::OK] {
        let answer = harness.feed(HOSPITAL_DOMAIN, &hospital, &feed).await;
        assert_eq!(status, answer.status, "{}", answer.body);
    }
    for (statement, _runs) in plans(&harness).await {
        for table in ["holder_question", "waiting_message"] {
            assert!(!statement.contains(table), "{statement}");
        }
    }
}
