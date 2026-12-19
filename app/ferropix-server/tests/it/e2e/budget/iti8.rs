// SPDX-FileCopyrightText: Cadasto B.V.
// SPDX-License-Identifier: BUSL-1.1

//! The budget of ITI-8 over MLLP: the revision of a known clinic patient,
//! each message with a fresh MSH-10, so none is answered from its receipt,
//! and the `ConceptMap/$translate` calls each sends to the terminology
//! server, held to a ceiling of their own.

use std::fmt::Write as _;

use ferropix_server::hl7v2::cursor::Cursors;
use ferropix_testkit::containers::e2e_enabled;

use super::{Ceiling, Meter, REQUESTS, WARMUP, counted, hold_statistics, runtime, verdict};
use crate::e2e::hl7v2::{V2, adt, code};

/// The ceiling of one ITI-8 revision: the statements as measured, the shared
/// buffers, the WAL and the bytes at most 2% above the values measured
/// (#713), and the allocations 2% above three macOS runs, which CI's Linux
/// runner stays under (#721). The WAL ceiling is the owner's, set for the
/// source health receipt row (#1134).
const CEILING: Ceiling = Ceiling {
    statements: 10,
    nested: 1,
    blocks: 82,
    wal: 2340,
    audit: 0,
    answer: 106,
    allocations: 3727,
    allocated: 772_580,
};

/// The terminology requests one ITI-8 revision sends: its translations go
/// in one `batch` (#734). Its PID-3 assigning authority's `NamingSystem`
/// search is answered once, in the warm-up, and held across messages
/// (`ferrobridge-hl7v2` 0.40, FerroHEALTH/FerroBRIDGE#2411).
const TRANSLATIONS: u64 = 1;

/// The revision with control id `control`.
fn revision(control: &str) -> String {
    adt("A08", control, "H-1^^^HOSP", 0, "19800229")
}

/// Sends each of `messages` and returns the bytes of their
/// acknowledgments.
async fn revise(v2: &V2, messages: Vec<String>) -> u64 {
    let mut bytes = 0;
    for message in messages {
        let answer = v2.send(&message).await;
        assert_eq!(code(&answer), "AA", "{answer}");
        bytes += u64::try_from(answer.len()).expect("a length");
    }
    bytes
}

/// The requests the terminology stub received.
async fn translated(v2: &V2) -> u64 {
    let received = v2
        .terminology
        .0
        .received_requests()
        .await
        .expect("the stub records its requests");
    u64::try_from(received.len()).expect("a count")
}

#[test]
fn an_iti_8_revision_stays_within_its_budget() {
    if !e2e_enabled() {
        return;
    }
    let runtime = runtime();
    let (v2, meter, calls_before) = runtime.block_on(async {
        let v2 = Box::pin(V2::start_on_one_connection(Cursors::default())).await;
        hold_statistics(&v2.pix).await;
        let created = v2
            .send(&adt("A01", "B-0", "H-1^^^HOSP", 0, "19800229"))
            .await;
        assert_eq!(code(&created), "AA", "{created}");
        revise(
            &v2,
            (0..WARMUP)
                .map(|warm| revision(&format!("W-{warm}")))
                .collect(),
        )
        .await;
        let mut meter = Meter::open(&v2.pix, &v2.spool.path().join("spool")).await;
        meter.start().await;
        let calls_before = translated(&v2).await;
        (v2, meter, calls_before)
    });
    let messages = (0..REQUESTS)
        .map(|request| revision(&format!("B-{}", request + 1)))
        .collect();
    let (bytes, allocations) = counted(&runtime, revise(&v2, messages));
    let (calls, measured) = runtime.block_on(async {
        let calls = translated(&v2).await - calls_before;
        (calls, meter.finish(bytes).await)
    });
    let measured = measured.with_allocations(allocations);
    runtime.block_on(async move { drop((meter, v2)) });
    let mut report = String::new();
    let mut over = measured.judge("ITI-8 revise", CEILING, &mut report);
    let each = calls.div_ceil(REQUESTS);
    writeln!(
        report,
        "  terminology requests per message: {each} (ceiling {TRANSLATIONS})"
    )
    .expect("a String takes it");
    over |= each > TRANSLATIONS;
    verdict(over, "ITI-8", &report);
}
