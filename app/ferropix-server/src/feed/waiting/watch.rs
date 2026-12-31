// SPDX-FileCopyrightText: Cadasto B.V.
// SPDX-License-Identifier: BUSL-1.1

//! How many questions wait for a steward and since when ([`super`], #1428), as gauges an
//! operator can set an alarm on.
//!
//! No specification governs this: our own design.

use std::time::Duration;

use ferrohealth_telemetry::telemetry::Telemetry;
use sqlx::PgConnection;
use tokio::task::JoinHandle;
use tokio::time::MissedTickBehavior;

use crate::METER;
use crate::store::{Store, StoreError};

/// How often the questions are counted.
const EVERY: Duration = Duration::from_mins(1);

/// The open questions a steward can answer.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Open {
    /// How many there are.
    pub questions: u64,
    /// Of those, how many report a death.
    pub deaths: u64,
    /// Of those, how many ask whose a pseudonym is that a patient has meanwhile: the record of
    /// that patient can show results of another.
    pub current_pseudonyms: u64,
    /// How long the oldest has waited, in whole seconds; zero when there is none.
    pub oldest_seconds: u64,
    /// How long the oldest that reports a death has waited, as [`Self::oldest_seconds`].
    pub oldest_death_seconds: u64,
}

/// Counts the open questions, those of a removed record left out and those about whose a
/// pseudonym is among them.
///
/// # Errors
/// Returns [`StoreError`] when the statement fails.
pub async fn open(connection: &mut PgConnection) -> Result<Open, StoreError> {
    let (questions, deaths, current, seconds, death_seconds): (i64, i64, i64, i64, i64) = sqlx::query_as(
        "SELECT count(*), count(*) FILTER (WHERE q.death), count(*) FILTER (WHERE q.current),
                coalesce(extract(epoch FROM now() - min(q.asked_at)), 0)::bigint,
                coalesce(extract(epoch FROM now() - min(q.asked_at) FILTER (WHERE q.death)), 0)::bigint
         FROM (
             SELECT q.death, false AS current, q.asked_at
             FROM pix.holder_question q JOIN pix.source_record r ON r.id = q.record_id
             WHERE q.state = 'open' AND r.removed_at IS NULL
             UNION ALL
             SELECT false, NOT p.aside, p.asked_at FROM pix.pseudonym_question p WHERE p.state = 'open'
         ) q",
    )
    .fetch_one(connection)
    .await?;
    Ok(Open {
        questions: u64::try_from(questions).unwrap_or_default(),
        deaths: u64::try_from(deaths).unwrap_or_default(),
        current_pseudonyms: u64::try_from(current).unwrap_or_default(),
        oldest_seconds: u64::try_from(seconds).unwrap_or_default(),
        oldest_death_seconds: u64::try_from(death_seconds).unwrap_or_default(),
    })
}

/// Counts the questions of `store` every minute into five gauges of `telemetry`, until the
/// task is aborted.
#[must_use]
pub fn start(telemetry: &Telemetry, store: Store) -> JoinHandle<()> {
    let meter = telemetry.meter(METER);
    let questions = meter
        .u64_gauge("ferropix.questions.open")
        .with_description("Questions that wait for a steward: messages about another person, and whose a pseudonym is.")
        .build();
    let oldest = meter
        .u64_gauge("ferropix.questions.oldest.age")
        .with_unit("s")
        .with_description("How long the oldest open question has waited.")
        .build();
    let deaths = meter
        .u64_gauge("ferropix.questions.deaths")
        .with_description("Open questions with a message that reports a death.")
        .build();
    let oldest_death = meter
        .u64_gauge("ferropix.questions.oldest.death.age")
        .with_unit("s")
        .with_description("How long the oldest open question that reports a death has waited.")
        .build();
    let current = meter
        .u64_gauge("ferropix.questions.pseudonyms.current")
        .with_description("Open questions about a pseudonym that a patient has meanwhile, whose record can show results of another.")
        .build();
    tokio::spawn(async move {
        let mut tick = tokio::time::interval(EVERY);
        tick.set_missed_tick_behavior(MissedTickBehavior::Delay);
        loop {
            tick.tick().await;
            let counted = match store.pool().acquire().await {
                Ok(mut connection) => open(&mut connection).await,
                Err(error) => Err(error.into()),
            };
            match counted {
                Ok(open) => {
                    questions.record(open.questions, &[]);
                    oldest.record(open.oldest_seconds, &[]);
                    deaths.record(open.deaths, &[]);
                    current.record(open.current_pseudonyms, &[]);
                    oldest_death.record(open.oldest_death_seconds, &[]);
                }
                Err(error) => tracing::warn!(
                    error = %ferrohealth_server::run::chain(&error),
                    "the questions for a steward could not be counted"
                ),
            }
        }
    })
}
