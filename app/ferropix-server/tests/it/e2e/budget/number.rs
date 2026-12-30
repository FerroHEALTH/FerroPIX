// SPDX-FileCopyrightText: Cadasto B.V.
// SPDX-License-Identifier: BUSL-1.1

//! The budget of an ITI-104 revision under a number of an authoritative domain that nobody
//! else had, whose family name changes each time: whose the message is takes no read of the
//! versions before (#1414). The record has one more version after each, so a read of them
//! would show in the shared buffers. No specification governs a request's cost: our own
//! design.

use ferropix_testkit::containers::e2e_enabled;
use fhir_types::codec::Value as Document;
use http::StatusCode;
use serde_json::json;

use super::{
    Ceiling, Harness, Meter, POPULATION, REQUESTS, WARMUP, analyzed, counted, hold_statistics,
    populate, runtime, synthetic_seeds, verdict,
};
use crate::e2e::{BSN_SYSTEM, bsn};

/// The ceiling of a revision: the statements as measured, and the shared buffers, the WAL, the
/// bytes and the allocations at most 2% above the values measured.
const REVISION: Ceiling = Ceiling {
    statements: 7,
    nested: 6,
    blocks: 2872,
    wal: 3580,
    audit: 0,
    answer: 172,
    allocations: 20_907,
    allocated: 312_968,
};

/// The patient with the family name at `turn` of two.
fn patient(turn: u64) -> Document {
    let family = ["Zandvliet", "Verschuur"][usize::from(turn % 2 == 1)];
    serde_json::from_value(json!({
        "resourceType": "Patient",
        "identifier": [{"system": BSN_SYSTEM, "value": bsn(900).expose()}],
        "name": [{"family": family, "given": ["Mira"]}],
        "gender": "female",
        "birthDate": "1950-01-02",
    }))
    .expect("a document")
}

/// Feeds the patient of each of `turns`, and returns the bytes of the answers.
async fn feed(harness: &Harness, turns: std::ops::Range<u64>) -> u64 {
    let mut bytes = 0;
    for turn in turns {
        let answer = harness
            .feed(BSN_SYSTEM, bsn(900).expose(), &patient(turn))
            .await;
        let expected = if turn == 0 {
            StatusCode::CREATED
        } else {
            StatusCode::OK
        };
        assert_eq!(expected, answer.status, "{}", answer.body);
        bytes += u64::try_from(answer.body.len()).expect("a length");
    }
    bytes
}

#[test]
fn a_revision_under_a_number_without_a_past_reads_no_version_before() {
    if !e2e_enabled() {
        return;
    }
    let runtime = runtime();
    let (harness, mut meter) = runtime.block_on(async {
        let harness = Harness::start_on_one_connection(synthetic_seeds()).await;
        hold_statistics(&harness).await;
        populate(&harness, 0..POPULATION).await;
        feed(&harness, 0..WARMUP).await;
        let meter = Meter::open(&harness, &harness.spool.path().join("spool")).await;
        (harness, meter)
    });
    runtime.block_on(meter.start());
    let (bytes, allocations) = counted(&runtime, feed(&harness, WARMUP..WARMUP + REQUESTS));
    let measured = runtime
        .block_on(meter.finish(bytes))
        .with_allocations(allocations);
    let mut report = String::new();
    let over = measured.judge("ITI-104 revise, a number", REVISION, &mut report);
    let analyzed = runtime.block_on(analyzed(&harness));
    assert!(
        analyzed.is_empty(),
        "no table was analyzed during the measurement: {analyzed:?}\n{report}"
    );
    runtime.block_on(async move { drop((meter, harness)) });
    verdict(over, "a revision under a number without a past", &report);
}
