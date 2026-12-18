// SPDX-FileCopyrightText: Cadasto B.V.
// SPDX-License-Identifier: BUSL-1.1

//! The cost of the narrowed phonetic reads, the feed's and ITI-119's, over a
//! store whose blocks are spread over the heap, behind `FERROPIX_E2E`: under
//! a custom and a generic plan each touches a shared buffer for each row it
//! returns and a few index pages, never the rest of the block (#1021,
//! #1115).

use std::fmt::Write as _;

use ferropix_testkit::containers::{e2e_enabled, postgres};
use sqlx::PgPool;
use uuid::Uuid;

use super::{FEED_BY_KEYS, MATCH_BY_PHONETIC};
use crate::store::schema::migrator;
use crate::testing::app_url;

/// The phonetic blocks of the scattered store, whose rows are written in
/// turn, so a heap page holds about one record of each block, as a store
/// filled over time does.
const SCATTERED_BLOCKS: i32 = 30;

/// The records of each block of the scattered store.
const SCATTERED_RECORDS: i32 = 240;

/// The most shared buffers a narrowed read may touch over the rows it
/// returns: its index pages and the unretired domains, as measured (#1115).
const NARROWED_OVERHEAD: f64 = 3.0;

/// The identifier domains the scattered rows are in, in turn.
const SCATTERED_DOMAINS: i32 = 4;

/// Writes the block rows of the scattered store: record `k` of each block
/// has the birth month `1 + k % 12` and the initial of letter `(k / 12) %
/// 20`, and a few lack their month or their initial. The rows are in
/// [`SCATTERED_DOMAINS`] unretired domains in turn.
async fn scatter(pool: &PgPool) {
    sqlx::query(
        "INSERT INTO pix.identifier_domain (system, name, kind, source_client_id, identifier_type)
         SELECT format('urn:oid:2.999.%s', n), format('domain %s', n), 'local', 'scattered', 'PI'
         FROM generate_series(1, $1) AS n",
    )
    .bind(SCATTERED_DOMAINS)
    .execute(pool)
    .await
    .expect("the domains are written");
    sqlx::query(
        "INSERT INTO pix.record_block (record_id, block_phonetic, block_month, block_initial,
                                       active, removed, person_id, domain_id, features,
                                       features_version)
         SELECT uuidv7(), format('1961|B%s', i % $1), CASE WHEN k % 40 <> 39 THEN 1 + k % 12 END,
                CASE WHEN k % 50 <> 49 THEN chr(97 + (k / 12) % 20) END, true, false, uuidv7(),
                (SELECT d.id FROM pix.identifier_domain d ORDER BY d.id OFFSET i % $3 LIMIT 1),
                decode(repeat('ab', 90), 'hex'), 3
         FROM generate_series(0, $1 * $2 - 1) AS i, LATERAL (SELECT i / $1 AS k) AS record
         ORDER BY i",
    )
    .bind(SCATTERED_BLOCKS)
    .bind(SCATTERED_RECORDS)
    .bind(SCATTERED_DOMAINS)
    .execute(pool)
    .await
    .expect("the scattered rows are written");
    sqlx::query("ANALYZE pix.record_block")
        .execute(pool)
        .await
        .expect("the store is analyzed");
}

/// What `EXPLAIN (ANALYZE, BUFFERS, FORMAT JSON)` reports of a statement.
#[derive(serde::Deserialize)]
struct Explained {
    /// The plan's top node.
    #[serde(rename = "Plan")]
    plan: PlanNode,
}

/// The rows and the shared buffers of a plan node.
#[derive(serde::Deserialize)]
struct PlanNode {
    /// The rows it returned.
    #[serde(rename = "Actual Rows")]
    rows: f64,
    /// The shared buffers it found in the cache.
    #[serde(rename = "Shared Hit Blocks")]
    hit: f64,
    /// The shared buffers it read.
    #[serde(rename = "Shared Read Blocks")]
    read: f64,
}

/// A narrowed read measured: its name, the types of its parameters, its
/// statement, and the arguments it takes after the narrowed key.
struct Read {
    /// The name the report gives it.
    name: &'static str,
    /// The types of its parameters.
    parameters: &'static str,
    /// The statement.
    statement: &'static str,
    /// The arguments after the block, the month and the initial.
    rest: String,
}

/// The two narrowed reads: [`FEED_BY_KEYS`] for the narrowed key alone, and
/// [`MATCH_BY_PHONETIC`].
fn reads() -> [Read; 2] {
    [
        Read {
            name: "the feed",
            parameters: "text, smallint, text, text, text, uuid[], bytea[], uuid, uuid",
            statement: FEED_BY_KEYS,
            rest: format!(
                ", NULL, NULL, '{{}}', '{{}}', '{nil}', '{nil}'",
                nil = Uuid::nil()
            ),
        },
        Read {
            name: "ITI-119",
            parameters: "text, smallint, text",
            statement: MATCH_BY_PHONETIC,
            rest: String::new(),
        },
    ]
}

/// Returns the rows and the shared buffers of `read` for the narrowed key
/// `(block, month, initial)`, prepared and run under the plan cache mode
/// `mode` on one connection, the second of two runs.
async fn narrowed_cost(
    pool: &PgPool,
    read: &Read,
    mode: &str,
    block: &str,
    month: i16,
    initial: &str,
) -> (f64, f64) {
    let mut connection = pool.acquire().await.expect("a connection");
    for statement in [
        format!("SET plan_cache_mode = {mode}"),
        format!(
            "PREPARE narrowed ({}) AS {}",
            read.parameters, read.statement
        ),
    ] {
        sqlx::raw_sql(sqlx::AssertSqlSafe(statement))
            .execute(&mut *connection)
            .await
            .expect("the read is prepared");
    }
    let explain = format!(
        "EXPLAIN (ANALYZE, BUFFERS, FORMAT JSON) EXECUTE narrowed('{block}', {month}, '{initial}'{})",
        read.rest
    );
    let mut cost = (0.0, 0.0);
    for _ in 0..2 {
        let plan: sqlx::types::Json<[Explained; 1]> =
            sqlx::query_scalar(sqlx::AssertSqlSafe(explain.clone()))
                .fetch_one(&mut *connection)
                .await
                .expect("the plan reads");
        let [Explained { plan }] = plan.0;
        cost = (plan.rows, plan.hit + plan.read);
    }
    sqlx::raw_sql("DEALLOCATE narrowed; RESET plan_cache_mode")
        .execute(&mut *connection)
        .await
        .expect("the read is released");
    cost
}

#[tokio::test]
async fn the_narrowed_reads_fetch_only_the_rows_they_return() {
    if !e2e_enabled() {
        return;
    }
    let postgres = postgres().await.expect("PostgreSQL starts");
    let pool = PgPool::connect(&app_url(&postgres).await)
        .await
        .expect("the role connects");
    migrator().run(&pool).await.expect("the set applies");
    scatter(&pool).await;
    let mut report = String::new();
    let mut over = false;
    for (block, month, initial) in [("1961|B4", 4, "c"), ("1961|B17", 11, "q")] {
        let expected: f64 = sqlx::query_scalar(
            "SELECT count(*)::float8 FROM pix.record_block
             WHERE block_phonetic = $1
               AND (block_month = $2 OR block_initial = $3 OR block_month IS NULL
                    OR block_initial IS NULL)",
        )
        .bind(block)
        .bind(month)
        .bind(initial)
        .fetch_one(&pool)
        .await
        .expect("the oracle counts");
        for (read, mode) in reads()
            .iter()
            .flat_map(|read| ["force_custom_plan", "force_generic_plan"].map(|mode| (read, mode)))
        {
            let (rows, buffers) = narrowed_cost(&pool, read, mode, block, month, initial).await;
            let name = read.name;
            assert!(
                (expected - rows).abs() < 0.5,
                "{name}'s read of {block} under {mode} returns {rows} rows, not {expected}"
            );
            let mark = if buffers > rows + NARROWED_OVERHEAD {
                over = true;
                "  OVER"
            } else {
                ""
            };
            writeln!(
                report,
                "  {name}, {block} under {mode}: {rows} rows, {buffers} buffers (ceiling {}){mark}",
                rows + NARROWED_OVERHEAD
            )
            .expect("a String takes it");
        }
    }
    assert!(
        !over,
        "a narrowed read fetches more than the rows it returns:\n{report}"
    );
}
