// SPDX-FileCopyrightText: Cadasto B.V.
// SPDX-License-Identifier: BUSL-1.1

//! A mistyped national number parts no record from the results that name it (#1488, #1489), behind
//! `FERROPIX_E2E`. Every name, date and identifier is synthetic.
#![expect(
    clippy::disallowed_types,
    reason = "the test seam: the bodies and answers are JSON values"
)]

use ferropix_testkit::containers::e2e_enabled;
use ferropix_testkit::synthetic::{HOSPITAL_DOMAIN, LABORATORY_DOMAIN, PRACTICE_DOMAIN};
use serde_json::{Value, json};

use super::apart::{HOSPITAL, LABORATORY};
use super::decisions::queue;
use super::pixm::{Harness, synthetic_seeds};
use super::pseudonyms::started;
use super::silent::{ago, carrying, of};
use super::taken_out::{only, open_questions};
use super::two_numbers::counted;
use super::undone::owner;
use super::unread::{fed, joined};
use super::{BSN_SYSTEM, bsn};

/// The birth date of an adult, whom a name of their own tells from others.
const ADULT: &str = "1973-09-08";

/// The hospital's record H-1 of Ada, born `born`, with the national number at `person` and
/// the identifiers `more`.
fn hospital(born: &str, person: usize, more: &[Value]) -> Value {
    let mut identifiers = vec![
        json!({"system": HOSPITAL_DOMAIN, "value": "H-1"}),
        json!({"system": BSN_SYSTEM, "value": bsn(person).expose()}),
    ];
    identifiers.extend_from_slice(more);
    of(born, &["Ada"], json!({"identifier": identifiers}))
}

/// Feeds the registry's record of Ada under her national number, the hospital's H-1 that
/// carries it, and the laboratory's L-1 that carries both.
async fn registered(harness: &Harness, born: &str) {
    let number = json!({"identifier": [{"system": BSN_SYSTEM, "value": bsn(0).expose()}]});
    let registry = of(born, &["Ada"], number);
    fed(harness, BSN_SYSTEM, bsn(0).expose(), &registry).await;
    fed(harness, HOSPITAL_DOMAIN, "H-1", &hospital(born, 0, &[])).await;
    let laboratory = of(born, &["Ada"], carrying("H-1"));
    fed(harness, LABORATORY_DOMAIN, "L-1", &laboratory).await;
    assert!(joined(harness).await, "{born}: one patient");
}

#[tokio::test]
async fn a_mistyped_national_number_keeps_the_hospitals_record_beside_the_results_that_name_it() {
    if !e2e_enabled() {
        return;
    }
    for born in [String::from(ADULT), ago(400)] {
        let harness = Harness::start(synthetic_seeds()).await;
        registered(&harness, &born).await;
        // Nobody has the second person's number.
        fed(&harness, HOSPITAL_DOMAIN, "H-1", &hospital(&born, 1, &[])).await;
        assert!(
            joined(&harness).await,
            "{born}: the laboratory says that its results are of H-1"
        );
        assert_eq!(1, counted(&harness).await, "{born}: listed for a steward");
        fed(&harness, HOSPITAL_DOMAIN, "H-1", &hospital(&born, 0, &[])).await;
        assert!(joined(&harness).await, "{born}: the right number again");
        assert_eq!(0, counted(&harness).await, "{born}: one number");
    }
}

#[tokio::test]
async fn a_mistyped_national_number_leaves_the_pseudonym_and_asks_nobody() {
    if !e2e_enabled() {
        return;
    }
    let harness = started().await;
    registered(&harness, ADULT).await;
    let made = only(&harness, HOSPITAL).await;
    for person in [1, 0] {
        fed(
            &harness,
            HOSPITAL_DOMAIN,
            "H-1",
            &hospital(ADULT, person, &[]),
        )
        .await;
        for record in [HOSPITAL, LABORATORY] {
            assert_eq!(made, only(&harness, record).await, "{person}: {record:?}");
        }
        assert_eq!(0, open_questions(&harness).await, "{person}: no question");
    }
}

#[tokio::test]
async fn the_practices_and_the_national_number_changed_at_once_keep_a_record_others_name() {
    if !e2e_enabled() {
        return;
    }
    let practice = |value: &str| json!({"system": PRACTICE_DOMAIN, "value": value});
    let harness = Harness::start(synthetic_seeds()).await;
    let ada = of(ADULT, &["Ada"], json!({}));
    fed(&harness, PRACTICE_DOMAIN, "P-1", &ada).await;
    let right = hospital(ADULT, 0, &[practice("P-1")]);
    fed(&harness, HOSPITAL_DOMAIN, "H-1", &right).await;
    let laboratory = of(ADULT, &["Ada"], carrying("H-1"));
    fed(&harness, LABORATORY_DOMAIN, "L-1", &laboratory).await;
    assert!(joined(&harness).await, "one patient");
    let wrong = hospital(ADULT, 1, &[practice("P-7")]);
    for said in [&wrong, &right] {
        fed(&harness, HOSPITAL_DOMAIN, "H-1", said).await;
        assert!(joined(&harness).await, "the laboratory names H-1: {said}");
    }
}

#[tokio::test]
async fn another_patients_own_number_parts_no_record_from_the_results_that_name_it() {
    if !e2e_enabled() {
        return;
    }
    // The registry's other patient has the name and the birth date of Ada, or others.
    for (born, given, birth) in [
        (String::from(ADULT), "Ada", String::from(ADULT)),
        (String::from(ADULT), "Bea", String::from("1951-02-11")),
        (ago(400), "Ada", ago(400)),
    ] {
        let case = format!("{born} beside {given} of {birth}");
        let harness = started().await;
        registered(&harness, &born).await;
        let made = only(&harness, HOSPITAL).await;
        let number = json!({"identifier": [{"system": BSN_SYSTEM, "value": bsn(1).expose()}]});
        let other = of(&birth, &[given], number);
        fed(&harness, BSN_SYSTEM, bsn(1).expose(), &other).await;
        let theirs = owner(&harness, BSN_SYSTEM, bsn(1).expose()).await;
        assert_eq!(0, queue(&harness, "").await.total, "{case}: two patients");

        fed(&harness, HOSPITAL_DOMAIN, "H-1", &hospital(&born, 1, &[])).await;
        assert!(joined(&harness).await, "{case}: the results name H-1");
        assert_eq!(made, only(&harness, HOSPITAL).await, "{case}");
        assert_eq!(made, only(&harness, LABORATORY).await, "{case}");
        let now = owner(&harness, BSN_SYSTEM, bsn(1).expose()).await;
        assert_eq!(theirs, now, "{case}: the other patient is who they were");
        assert!(queue(&harness, "").await.total > 0, "{case}: a pair waits");

        fed(&harness, HOSPITAL_DOMAIN, "H-1", &hospital(&born, 0, &[])).await;
        assert!(joined(&harness).await, "{case}: the right number again");
        assert_eq!(made, only(&harness, HOSPITAL).await, "{case}");
    }
}
