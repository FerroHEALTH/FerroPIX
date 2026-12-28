// SPDX-FileCopyrightText: Cadasto B.V.
// SPDX-License-Identifier: MIT OR Apache-2.0

//! The retrieve of one Patient by its id (§2:3.78.4.3): the answers its cases
//! define, a merged Patient with what replaced it, and the ones that say
//! nothing about a patient.

use http::StatusCode;
use ihe_atna::user::OnBehalfOf;
use ihe_iti::outcome::IssueType;
use ihe_iti::pdqm::error::{Malformation, PdqmError};
use ihe_iti::pdqm::matches::Retrieved;
use secrecy::{ExposeSecret, SecretString};
use stub_server::MockServer;
use wiremock::matchers::{header, method, path};
use wiremock::{Mock, ResponseTemplate};

use super::{FHIR_JSON, PROMPT, client, outcome};

/// The Patient `p-old`, merged into `p-new`.
const MERGED: &str = r#"{"resourceType":"Patient","id":"p-old","active":false,"name":[{"family":"Proefsma"}],"link":[{"other":{"reference":"Patient/p-new"},"type":"replaced-by"}]}"#;

/// A stub Supplier that answers the retrieve of `p-old` with `status` and
/// `body`.
async fn supplier(status: u16, body: impl Into<String>) -> MockServer {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/fhir/Patient/p-old"))
        .and(header("accept", FHIR_JSON))
        .respond_with(
            ResponseTemplate::new(status).set_body_raw(body.into().into_bytes(), FHIR_JSON),
        )
        .mount(&server)
        .await;
    server
}

/// Retrieves `id` from `server`.
async fn retrieve(server: &MockServer, id: &str) -> Result<Option<Retrieved>, PdqmError> {
    client(server)
        .retrieve(&SecretString::from(id), &OnBehalfOf::System, PROMPT)
        .await
}

#[tokio::test]
async fn a_merged_patient_is_inactive_and_names_what_replaced_it() {
    let server = supplier(200, MERGED).await;
    let found = retrieve(&server, "p-old")
        .await
        .expect("an answer")
        .expect("a Patient");
    assert_eq!(
        Some(false),
        found.patient().active.as_ref().and_then(|a| a.value),
        "deprecated (Case 3)"
    );
    assert_eq!(
        Some("Patient/p-new"),
        found
            .replaced_by()
            .as_ref()
            .map(ExposeSecret::expose_secret)
    );
    let shown = format!("{found:?}");
    assert!(
        !shown.contains("Proefsma") && !shown.contains("p-new"),
        "{shown}"
    );
}

#[cfg(feature = "pmir")]
#[tokio::test]
async fn a_retrieved_patient_reads_as_the_identity_a_feed_gives() {
    use ihe_iti::pmir::feed::{LinkType, PatientIdentity};
    let server = supplier(200, MERGED).await;
    let found = retrieve(&server, "p-old")
        .await
        .expect("an answer")
        .expect("a Patient");
    let identity = PatientIdentity::read(0, found.patient()).expect("an identity");
    assert_eq!(Some(false), identity.active());
    let [link] = identity.links() else {
        panic!("one link");
    };
    assert_eq!(LinkType::ReplacedBy, link.kind());
}

#[tokio::test]
async fn a_patient_the_supplier_does_not_have_is_none() {
    for (status, body) in [
        (404, outcome("error", "not-found", "x")),
        (410, outcome("error", "deleted", "x")),
        (410, String::new()),
    ] {
        let server = supplier(status, body).await;
        assert!(
            retrieve(&server, "p-old")
                .await
                .expect("an answer")
                .is_none(),
            "{status}"
        );
    }
}

#[tokio::test]
async fn an_answer_that_says_nothing_about_the_patient_is_an_error() {
    for (status, body) in [
        (404, String::from("<html>no such route</html>")),
        (403, outcome("error", "forbidden", "x")),
        (503, String::new()),
    ] {
        let server = supplier(status, body).await;
        assert!(
            matches!(
                retrieve(&server, "p-old").await,
                Err(PdqmError::Rejected { status: answered, .. })
                    if answered == StatusCode::from_u16(status).expect("a status")
            ),
            "{status}"
        );
    }
    let server = supplier(403, outcome("error", "forbidden", "x")).await;
    assert!(matches!(
        retrieve(&server, "p-old").await,
        Err(PdqmError::Rejected { issues, .. }) if issues == [IssueType::Forbidden]
    ));
}

#[tokio::test]
async fn another_resource_or_another_patient_is_malformed() {
    for (body, expected) in [
        (
            String::from(r#"{"resourceType":"Bundle","type":"searchset","total":0}"#),
            Malformation::NotAPatient,
        ),
        (
            String::from(r#"{"resourceType":"Patient","id":"p-new"}"#),
            Malformation::AnotherPatient,
        ),
    ] {
        let server = supplier(200, body).await;
        assert!(matches!(
            retrieve(&server, "p-old").await,
            Err(PdqmError::Malformed(found)) if found == expected
        ));
    }
}

#[tokio::test]
async fn what_is_no_fhir_id_is_refused_before_anything_is_sent() {
    let server = supplier(200, MERGED).await;
    for id in ["", "..", ".", "a/b", "p?x=1", "p old"] {
        assert!(
            matches!(retrieve(&server, id).await, Err(PdqmError::NoId)),
            "{id:?}"
        );
    }
    assert!(
        server
            .received_requests()
            .await
            .is_some_and(|sent| sent.is_empty()),
        "nothing was sent"
    );
}
