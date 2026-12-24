// SPDX-FileCopyrightText: Cadasto B.V.
// SPDX-License-Identifier: BUSL-1.1

//! The delivery of the outbox to its subscribers: each in order, a refusing
//! one retried then set to `error`, and no value of a message in the log.

#![expect(
    clippy::disallowed_types,
    reason = "the test seam: the messages are read as JSON values"
)]

use std::time::Duration;

use ferropix_server::feed::Feeder;
use ferropix_server::feed::master::MasterChange;
use ferropix_server::store::outbox::Wake;
use ferropix_server::store::subscription::{self, Updated};
use ferropix_testkit::containers::e2e_enabled;
use ihe_iti::pmir::server::subscription::RequestedSubscription;
use ihe_iti::server::format::Format;
use serde_json::Value;
use stub_server::MockServer;
use uuid::Uuid;
use wiremock::matchers::{method, path};
use wiremock::{Mock, ResponseTemplate};

use super::super::leak::Capture;
use super::super::pixm::Harness;
use super::{
    BSN, FAMILY, FIRST, MASTER, SECOND, context, feeding, patient, person, request, rows, sender,
    subscribe, until, with_master,
};

#[tokio::test]
async fn each_matching_subscription_gets_its_messages_in_order_and_no_other() {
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
    let every = subscribe(&store, "Patient", &format!("{}/every", stub.uri())).await;
    let one = subscribe(
        &store,
        &format!("Patient?_id={FIRST}"),
        &format!("{}/one", stub.uri()),
    )
    .await;
    let _other = subscribe(
        &store,
        &format!("Patient?_id={SECOND}"),
        &format!("{}/other", stub.uri()),
    )
    .await;
    let feeder =
        super::super::feeds::Fed::with(Feeder::new(store.clone(), &harness.matching), &store);
    feeder
        .master(
            MasterChange::Create,
            MASTER,
            person(FIRST),
            &patient(FIRST, "Anna"),
            &context(),
        )
        .await
        .expect("created");
    let written = rows(&store).await;
    assert_eq!(2, written.len(), "two matching subscriptions: {written:?}");
    let mut named: Vec<Uuid> = written.iter().map(|row| row.0).collect();
    named.sort_unstable();
    let mut wanted = vec![every, one];
    wanted.sort_unstable();
    assert_eq!(wanted, named);
    assert!(
        written.iter().all(|row| row.1 == written[0].1),
        "written in the one transaction of the change"
    );
    feeder
        .master(
            MasterChange::Update,
            MASTER,
            person(FIRST),
            &patient(FIRST, "Annie"),
            &context(),
        )
        .await
        .expect("updated");
    assert_eq!(4, rows(&store).await.len());

    let _stop = sender(&store, &wake);
    until(&store, |rows| rows.iter().all(|row| row.2)).await;
    for route in ["/every", "/one"] {
        assert_eq!(
            vec![vec![String::from("POST")], vec![String::from("PUT")]],
            methods(&stub, route).await,
            "{route}: the create, then the update"
        );
    }
    assert_eq!(Vec::<Vec<String>>::new(), methods(&stub, "/other").await);
}

#[tokio::test]
async fn a_refusing_subscriber_is_set_to_error_and_an_enable_resumes_from_the_next_message() {
    if !e2e_enabled() {
        return;
    }
    let harness = Harness::start(with_master()).await;
    let wake = Wake::default();
    let store = feeding(&harness, 2, &wake);
    let stub = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path("/pmir"))
        .respond_with(ResponseTemplate::new(503))
        .up_to_n_times(2)
        .with_priority(1)
        .mount(&stub)
        .await;
    Mock::given(method("POST"))
        .and(path("/pmir"))
        .respond_with(ResponseTemplate::new(200))
        .with_priority(2)
        .mount(&stub)
        .await;
    let endpoint = format!("{}/pmir", stub.uri());
    let id = subscribe(&store, "Patient", &endpoint).await;
    let feeder =
        super::super::feeds::Fed::with(Feeder::new(store.clone(), &harness.matching), &store);
    feeder
        .master(
            MasterChange::Create,
            MASTER,
            person(FIRST),
            &patient(FIRST, "Anna"),
            &context(),
        )
        .await
        .expect("created");
    feeder
        .master(
            MasterChange::Update,
            MASTER,
            person(FIRST),
            &patient(FIRST, "Annie"),
            &context(),
        )
        .await
        .expect("updated");

    let _stop = sender(&store, &wake);
    until(&store, |rows| rows.first().is_some_and(|row| row.3)).await;
    let read = subscription::read(&store, id)
        .await
        .expect("reads")
        .expect("there");
    assert_eq!(Some("error"), read.status.value.as_deref());
    assert!(
        read.error
            .as_ref()
            .and_then(|error| error.value.as_deref())
            .is_some_and(|error| error.contains("503")),
        "the error names the failure: {:?}",
        read.error
    );
    tokio::time::sleep(Duration::from_millis(200)).await;
    assert_eq!(
        2,
        stub.received_requests().await.unwrap_or_default().len(),
        "two attempts within the bounds, and nothing sent while in error"
    );
    assert!(!rows(&store).await[1].2, "the next message waits");

    let enable = request("Patient", &endpoint, "requested");
    let requested = RequestedSubscription::read(Format::Json, enable.to_string().as_bytes())
        .expect("a PMIR Subscription");
    assert!(matches!(
        subscription::update(
            &mut store.pool().acquire().await.expect("a connection"),
            id,
            &requested
        )
        .await,
        Ok(Updated::Done(_))
    ));
    wake.now();
    until(&store, |rows| rows.get(1).is_some_and(|row| row.2)).await;
    assert_eq!(
        vec![vec![String::from("PUT")]],
        methods(&stub, "/pmir").await.split_off(2),
        "the enable resumes with the update"
    );
}

#[tokio::test]
async fn no_identifier_or_name_of_a_message_reaches_the_log() {
    if !e2e_enabled() {
        return;
    }
    let capture = Capture::default();
    let _subscriber = tracing::subscriber::set_default(capture.subscriber());
    let harness = Harness::start(with_master()).await;
    let wake = Wake::default();
    let store = feeding(&harness, 3, &wake);
    let stub = MockServer::start().await;
    Mock::given(method("POST"))
        .respond_with(ResponseTemplate::new(500))
        .mount(&stub)
        .await;
    subscribe(&store, "Patient", &format!("{}/pmir", stub.uri())).await;
    let feeder =
        super::super::feeds::Fed::with(Feeder::new(store.clone(), &harness.matching), &store);
    feeder
        .master(
            MasterChange::Create,
            MASTER,
            person(FIRST),
            &patient(FIRST, "Anna"),
            &context(),
        )
        .await
        .expect("created");
    let _stop = sender(&store, &wake);
    until(&store, |rows| rows.iter().all(|row| row.3)).await;
    let logs = capture.text();
    assert!(logs.contains("ITI-93"), "the sender logged: {logs}");
    for (label, secret) in [
        ("the BSN", BSN),
        ("the family name", FAMILY),
        ("the person id", FIRST),
    ] {
        assert!(!logs.contains(secret), "{label} reached the log");
    }
}

/// The history methods of each message `stub` received on `route`, in
/// order.
async fn methods(stub: &MockServer, route: &str) -> Vec<Vec<String>> {
    stub.received_requests()
        .await
        .unwrap_or_default()
        .iter()
        .filter(|request| request.url.path() == route)
        .map(|request| {
            let message: Value = serde_json::from_slice(&request.body).expect("a JSON message");
            message["entry"][1]["resource"]["entry"]
                .as_array()
                .into_iter()
                .flatten()
                .map(|entry| {
                    entry["request"]["method"]
                        .as_str()
                        .unwrap_or_default()
                        .to_owned()
                })
                .collect()
        })
        .collect()
}
