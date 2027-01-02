// SPDX-FileCopyrightText: Cadasto B.V.
// SPDX-License-Identifier: BUSL-1.1

//! A number whose last day is over at one place and not at another, while no next holder is
//! known (#1537), behind `FERROPIX_E2E`.
//!
//! No specification governs the answer: our own design. PIXm 3.1.0 §2:3.83.4.2.2 names no case
//! for a number whose end is in doubt. Every name, date and identifier is synthetic.
#![expect(
    clippy::disallowed_types,
    reason = "the test seam: the bodies and answers are JSON values"
)]

use ferropix_server::hl7v2::cursor::Cursors;
use ferropix_testkit::containers::e2e_enabled;
use ferropix_testkit::synthetic::{HOSPITAL_DOMAIN, LABORATORY_DOMAIN};
use http::StatusCode;
use serde_json::json;

use super::handed_on::last_day;
use super::hl7v2::{V2, bsn_cx, code, pix_query};
use super::new_year::{asked, graded_by, searched, zoned};
use super::periods::{fed, valid};
use super::pixm::{Harness, synthetic_seeds};
use super::undone::owner;
use super::{BSN_SYSTEM, bsn};

/// Feeds Mira at the hospital with the number at 0 until the day in doubt.
async fn ends(harness: &Harness) {
    let period = json!({"end": last_day().to_string()});
    let number = [valid(BSN_SYSTEM, bsn(0).expose(), &period)];
    fed(harness, (HOSPITAL_DOMAIN, "H-1", "Mira"), &number).await;
}

#[tokio::test]
async fn the_former_holder_is_not_named_for_a_next_patient_fed_without_the_number() {
    if !e2e_enabled() {
        return;
    }
    let harness = Harness::start(synthetic_seeds()).await;
    ends(&harness).await;
    fed(&harness, (LABORATORY_DOMAIN, "L-1", "Ilse"), &[]).await;
    let former = owner(&harness, HOSPITAL_DOMAIN, "H-1").await;
    assert_ne!(former, owner(&harness, LABORATORY_DOMAIN, "L-1").await);
    let answer = asked(&harness, 0).await;
    assert!(
        answer.status != StatusCode::OK || answer.target_ids() != former,
        "the number is Ilse's by now, and the answer is Mira: {}",
        answer.body
    );
}

#[tokio::test]
async fn a_time_zone_named_later_ends_the_hours_when_the_number_is_sent_again() {
    if !e2e_enabled() {
        return;
    }
    let harness = Harness::start(synthetic_seeds()).await;
    ends(&harness).await;
    assert_eq!(StatusCode::OK, asked(&harness, 0).await.status);
    let answer = zoned(&harness, "Pacific/Kiritimati").await;
    assert_eq!(StatusCode::OK, answer.status, "{}", answer.body);
    assert_eq!(StatusCode::OK, asked(&harness, 0).await.status);
    ends(&harness).await;
    assert_eq!(StatusCode::NOT_FOUND, asked(&harness, 0).await.status);
}

#[tokio::test]
async fn in_the_hours_of_doubt_the_other_transactions_name_the_former_holder_too() {
    if !e2e_enabled() {
        return;
    }
    let v2 = Box::pin(V2::start(Cursors::default())).await;
    ends(&v2.pix).await;
    assert_eq!(StatusCode::OK, asked(&v2.pix, 0).await.status);
    assert_eq!(1, searched(&v2.pix, 0).await.len(), "ITI-78");
    let answer = v2.send(&pix_query("H-9", &bsn_cx(0), "")).await;
    assert_eq!("AA", code(&answer), "{answer}");
    assert!(answer.contains("\rPID|"), "{answer}");
    assert_eq!(vec!["certain"], graded_by(&v2.pix, 0, false).await);
}
