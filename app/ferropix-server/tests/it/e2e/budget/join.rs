// SPDX-FileCopyrightText: Cadasto B.V.
// SPDX-License-Identifier: BUSL-1.1

//! The statements of the everyday join of a young child without a name: the laboratory's record
//! joins the hospital's under the number of the mother, and nobody left that number (#1531).
//! Whoever once carried the number is asked about in one statement, and whom they stood beside
//! in none, however many versions the mother has. No specification governs a request's cost: our
//! own design.

use ferropix_testkit::containers::e2e_enabled;
use ferropix_testkit::synthetic::{FAMILY_NAMES, HOSPITAL_DOMAIN, LABORATORY_DOMAIN};
use serde_json::json;

use super::{Harness, Meter, hold_statistics, synthetic_seeds};
use crate::e2e::renamed_twin_asked::DAYS;
use crate::e2e::silent::ago;
use crate::e2e::undone::owner;
use crate::e2e::{BSN_SYSTEM, bsn};

/// The statements the join sends, as measured.
const STATEMENTS: u64 = 12;

/// Feeds a patient called `given` of `days` days, under the number of family `index`, as `value`
/// of `system`, with the telephone number `phone`, and returns the bytes of the answer.
async fn feed(
    harness: &Harness,
    (system, value): (&str, &str),
    (given, days): (&str, i64),
    (index, phone): (usize, usize),
) -> u64 {
    let patient = json!({
        "resourceType": "Patient",
        "identifier": [
            {"system": system, "value": value},
            {"system": BSN_SYSTEM, "value": bsn(index).expose()}
        ],
        "name": [{"family": FAMILY_NAMES[index], "given": [given]}],
        "gender": "female",
        "birthDate": ago(days),
        "telecom": [{"system": "phone", "value": format!("0100000{phone:03}")}]
    });
    let patient = serde_json::from_value(patient).expect("a document");
    let answer = harness.feed(system, value, &patient).await;
    assert!(answer.status.is_success(), "{}", answer.body);
    u64::try_from(answer.body.len()).expect("a length")
}

#[tokio::test]
async fn an_everyday_join_asks_once_who_left_the_number() {
    if !e2e_enabled() {
        return;
    }
    let harness = Harness::start_on_one_connection(synthetic_seeds()).await;
    hold_statistics(&harness).await;
    let mut meter = Meter::open(&harness, &harness.spool.path().join("spool")).await;
    // The first family warms the connection up.
    for (index, versions) in [1, 1, 20, 200].into_iter().enumerate() {
        let of = |kind: &str| format!("{kind}-{index}");
        let (child, mother, late) = (of("H"), of("M"), of("L"));
        let (girl, adult) = (("Baby girl", DAYS), ("Testina", 11_000));
        feed(&harness, (HOSPITAL_DOMAIN, &child), girl, (index, 0)).await;
        for version in 0..versions {
            let of = (index, version);
            feed(&harness, (HOSPITAL_DOMAIN, &mother), adult, of).await;
        }
        meter.start().await;
        let bytes = feed(&harness, (LABORATORY_DOMAIN, &late), girl, (index, 0)).await;
        let measured = meter.finish(bytes).await;
        let ledger = &measured.ledger;
        assert_eq!(
            owner(&harness, HOSPITAL_DOMAIN, &child).await,
            owner(&harness, LABORATORY_DOMAIN, &late).await,
            "the two records are of one child:\n{ledger}"
        );
        if index == 0 {
            continue;
        }
        let asked = ledger.matches("WITH RECURSIVE carrying (id").count();
        assert_eq!(1, asked, "who left the number is asked:\n{ledger}");
        assert!(
            !ledger.contains("WITH RECURSIVE number"),
            "nobody left, so nobody's times are compared:\n{ledger}"
        );
        assert_eq!(
            STATEMENTS, measured.statements,
            "the statements beside a mother of {versions} versions:\n{ledger}"
        );
    }
}
