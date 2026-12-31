// SPDX-FileCopyrightText: Cadasto B.V.
// SPDX-License-Identifier: BUSL-1.1

//! What the feed says of a pseudonym once a steward takes a record out (#1466).
//!
//! Behind `FERROPIX_E2E`: the message states both persons with a pseudonym of their own at
//! once, and a doubtful one at neither until the answer.

use ferropix_operator_api::pseudonym::PseudonymQuestions;
use ferropix_testkit::containers::e2e_enabled;
use http::{Method, StatusCode, header};

use super::super::apart::{HOSPITAL, LABORATORY, feed, person_of};
use super::super::operator::{document, get, post};
use super::super::pixm::{Harness, pix_uri};
use super::super::taken_out::taken_out_as;
use super::pseudonyms::{BRIDGE, EHR, NAMESPACE, bodies, carried, of, settled, started, subscribe};
use crate::auth::bearer;

/// The current pseudonym of the hospital's patient, which the first ask makes.
async fn minted(harness: &Harness) -> String {
    let answer = harness
        .send(
            Method::GET,
            &pix_uri(HOSPITAL.0, HOSPITAL.1, &[NAMESPACE]),
            Some(&bearer(&harness.issuer.token(BRIDGE, "system/Patient.rs"))),
            &[(header::ACCEPT, "application/fhir+json")],
            None,
        )
        .await;
    assert_eq!(StatusCode::OK, answer.status, "{}", answer.body);
    answer
        .identifiers()
        .iter()
        .find_map(|identifier| identifier.strip_prefix(&format!("{NAMESPACE}|")))
        .expect("a pseudonym")
        .to_owned()
}

/// The current pseudonym the store has for `person`.
async fn own(harness: &Harness, person: &str) -> String {
    sqlx::query_scalar(
        "SELECT value::text FROM pix.pseudonym WHERE person_id = $1::uuid AND NOT returned",
    )
    .bind(person)
    .fetch_one(harness.store.pool())
    .await
    .expect("one pseudonym")
}

#[tokio::test]
async fn a_doubtful_pseudonym_is_told_of_nobody_until_a_steward_says_whose_it_is() {
    if !e2e_enabled() {
        return;
    }
    let (harness, stub) = started().await;
    feed(&harness, HOSPITAL, "Ada", Some(0)).await;
    feed(&harness, LABORATORY, "Ada", Some(0)).await;
    let made = minted(&harness).await;
    subscribe(&harness.store, &stub, "/ehr", Some(EHR)).await;
    settled(&harness, 1).await;
    let taken = taken_out_as(&harness, "unknown").await;
    assert_eq!(StatusCode::OK, taken.status, "{}", taken.body);
    settled(&harness, 2).await;

    let hospital = person_of(&harness, HOSPITAL.1).await.to_string();
    let laboratory = person_of(&harness, LABORATORY.1).await.to_string();
    let (first, second) = (
        own(&harness, &hospital).await,
        own(&harness, &laboratory).await,
    );
    let ehr = bodies(&stub, "/ehr").await;
    assert_eq!(vec![of(&hospital, &made, false)], carried(&ehr[0]));
    let mut both = carried(&ehr[1]);
    both.sort();
    let mut each = vec![
        of(&hospital, &first, false),
        of(&laboratory, &second, false),
    ];
    each.sort();
    assert_eq!(each, both, "each has their own at once");
    assert!(!ehr[1].contains(&made), "it is named at nobody");

    let list = get(&harness, "/operator/pseudonyms/questions").await;
    let list: PseudonymQuestions = document(&list, "the list");
    let answer = post(
        &harness,
        &format!("/operator/pseudonyms/questions/{}/answer", list.rows[0].id),
        r#"{"whose":"second","reason":"read in the record"}"#,
    )
    .await;
    assert_eq!(StatusCode::OK, answer.status, "{}", answer.body);
    settled(&harness, 3).await;
    let ehr = bodies(&stub, "/ehr").await;
    assert_eq!(
        vec![
            of(&laboratory, &second, false),
            of(&laboratory, &made, true),
        ],
        carried(&ehr[2]),
        "the answer names it at that patient, beside their own"
    );
}
