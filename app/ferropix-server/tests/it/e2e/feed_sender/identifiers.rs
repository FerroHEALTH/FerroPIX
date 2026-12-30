// SPDX-FileCopyrightText: Cadasto B.V.
// SPDX-License-Identifier: BUSL-1.1

//! The identifiers the deprecated Patient of a Resolve Duplicate and the
//! deleted Patient of a delete carry, and the related person of a created one.

#![expect(
    clippy::disallowed_types,
    reason = "the test seam: the messages are read as JSON values"
)]

use ferropix_server::feed::Feeder;
use ferropix_server::feed::master::MasterChange;
use ferropix_server::store::outbox::Wake;
use ferropix_testkit::containers::e2e_enabled;
use ferropix_testkit::synthetic::HOSPITAL_DOMAIN;
use serde_json::Value;
use wiremock::matchers::method;
use wiremock::{Mock, MockServer, ResponseTemplate};

use super::super::BSN_SYSTEM;
use super::super::pixm::Harness;
use super::{
    BSN, FAMILY, MASTER, THIRD, context, feeding, patient, person, sender, subscribe, until,
    with_master,
};

/// Every history entry of every message `stub` received on `route`, in
/// order.
async fn entries(stub: &MockServer, route: &str) -> Vec<Value> {
    stub.received_requests()
        .await
        .unwrap_or_default()
        .iter()
        .filter(|request| request.url.path() == route)
        .flat_map(|request| {
            let message: Value = serde_json::from_slice(&request.body).expect("a JSON message");
            message["entry"][1]["resource"]["entry"]
                .as_array()
                .cloned()
                .unwrap_or_default()
        })
        .collect()
}

/// The `(system, value)` of each identifier of `patient`.
fn identifiers_of(patient: &Value) -> Vec<(String, String)> {
    patient["identifier"]
        .as_array()
        .into_iter()
        .flatten()
        .map(|identifier| {
            (
                identifier["system"].as_str().unwrap_or_default().to_owned(),
                identifier["value"].as_str().unwrap_or_default().to_owned(),
            )
        })
        .collect()
}

#[tokio::test]
async fn a_resolve_duplicate_and_a_delete_carry_the_identifiers_their_records_held() {
    if !e2e_enabled() {
        return;
    }
    let harness = Harness::start(with_master()).await;
    let wake = Wake::default();
    let store = feeding(&harness, 3, &wake);
    let stub = MockServer::start().await;
    Mock::given(method("POST"))
        .respond_with(ResponseTemplate::new(200))
        .mount(&stub)
        .await;
    let feeder =
        super::super::feeds::Fed::with(Feeder::new(store.clone(), &harness.matching), &store);
    let subsumed = super::super::feeds::Patient::new(HOSPITAL_DOMAIN, "H-80", FAMILY, "Anna")
        .carrying(BSN_SYSTEM, super::super::bsn(80).expose());
    let survivor = super::super::feeds::Patient::new(HOSPITAL_DOMAIN, "H-81", FAMILY, "Anna")
        .carrying(BSN_SYSTEM, super::super::bsn(81).expose());
    let merged = feeder
        .revise(&subsumed.revision(), &super::super::feeds::context())
        .await
        .expect("fed")
        .person
        .expect("a person");
    feeder
        .revise(&survivor.revision(), &super::super::feeds::context())
        .await
        .expect("fed");
    feeder
        .master(
            MasterChange::Create,
            MASTER,
            person(THIRD),
            &patient(THIRD, "Cora"),
            &context(),
        )
        .await
        .expect("created");
    subscribe(&store, "Patient", &format!("{}/pmir", stub.uri())).await;
    feeder
        .resolve_duplicate(
            &subsumed.subsumed_by("H-81"),
            &super::super::feeds::context(),
        )
        .await
        .expect("resolved");
    feeder
        .delete(MASTER, person(THIRD), &context())
        .await
        .expect("deleted");

    let _stop = sender(&store, &wake, &harness.audit);
    until(&store, |rows| {
        rows.len() == 2 && rows.iter().all(|row| row.2)
    })
    .await;
    let entries = entries(&stub, "/pmir").await;
    let merged_id = merged.uuid().to_string();
    let deprecated = entries
        .iter()
        .find(|entry| entry["resource"]["id"] == merged_id.as_str())
        .expect("the deprecated Patient is sent");
    assert_eq!("PUT", deprecated["request"]["method"]);
    assert_eq!(Some(false), deprecated["resource"]["active"].as_bool());
    assert!(
        identifiers_of(&deprecated["resource"])
            .contains(&(HOSPITAL_DOMAIN.to_owned(), String::from("H-80"))),
        "PMIR 1.6.0 §2:3.93.4.1.2.4: the subsumed record's identifier, beside the master one: {:?}",
        identifiers_of(&deprecated["resource"])
    );
    assert!(
        identifiers_of(&deprecated["resource"]).contains(&(MASTER.to_owned(), merged_id.clone())),
        "the master identifier"
    );
    let deleted = entries
        .iter()
        .find(|entry| entry["request"]["method"] == "DELETE")
        .expect("the delete is sent");
    assert_eq!(format!("Patient/{THIRD}"), deleted["request"]["url"]);
    let held = identifiers_of(&deleted["resource"]);
    assert!(
        held.contains(&(MASTER.to_owned(), THIRD.to_owned())),
        "the deleted Patient by its master identifier: {held:?}"
    );
    assert!(
        held.contains(&(BSN_SYSTEM.to_owned(), BSN.to_owned())),
        "the authoritative identifier its record carried: {held:?}"
    );
}

// NOTE: PMIR 1.6.0 §2:3.93.4.1.2.5, the `seealso` link of a mother's Patient to the related
// person that stands for her at her newborn.
#[tokio::test]
async fn a_message_carries_the_related_person_of_a_master_identity() {
    if !e2e_enabled() {
        return;
    }
    let harness = Harness::start(with_master()).await;
    let wake = Wake::default();
    let store = feeding(&harness, 3, &wake);
    let stub = MockServer::start().await;
    Mock::given(method("POST"))
        .respond_with(ResponseTemplate::new(200))
        .mount(&stub)
        .await;
    subscribe(&store, "Patient", &format!("{}/pmir", stub.uri())).await;
    let link = serde_json::json!({
        "other": {"reference": "https://ehr.example.org/fhir/RelatedPerson/mom"},
        "type": "seealso"
    });
    let mut mother = patient(THIRD, "Cora");
    mother.link = vec![serde_json::from_value(link.clone()).expect("a link")];
    super::super::feeds::Fed::with(Feeder::new(store.clone(), &harness.matching), &store)
        .master(
            MasterChange::Create,
            MASTER,
            person(THIRD),
            &mother,
            &context(),
        )
        .await
        .expect("created");
    let _stop = sender(&store, &wake, &harness.audit);
    until(&store, |rows| {
        rows.len() == 1 && rows.iter().all(|row| row.2)
    })
    .await;
    let sent = entries(&stub, "/pmir").await;
    assert_eq!(1, sent.len());
    assert_eq!(THIRD, sent[0]["resource"]["id"]);
    assert_eq!(serde_json::json!([link]), sent[0]["resource"]["link"]);
}
