// SPDX-FileCopyrightText: Cadasto B.V.
// SPDX-License-Identifier: BUSL-1.1

//! The delivery of the outbox to its subscribers: each in order, a refusing
//! one retried for as long as it refuses, and no value of a message in the log.

#![expect(
    clippy::disallowed_types,
    reason = "the test seam: the messages are read as JSON values"
)]

use std::time::Duration;

use ferrohealth_health::document::State;
use ferrohealth_health::registry::HealthIndicator as _;
use ferropix_operator_api::delivery::{Deliveries, Delivery};
use ferropix_server::feed::Feeder;
use ferropix_server::feed::master::MasterChange;
use ferropix_server::outbox::Behind;
use ferropix_server::store::Store;
use ferropix_server::store::ending::{self, Ender};
use ferropix_server::store::outbox::Wake;
use ferropix_server::store::subscription::{self, Updated};
use ferropix_testkit::containers::e2e_enabled;
use http::{Method, StatusCode, header};
use ihe_iti::pmir::server::subscription::RequestedSubscription;
use ihe_iti::server::format::Format;
use serde_json::Value;
use uuid::Uuid;
use wiremock::matchers::{method, path};
use wiremock::{Mock, MockServer, ResponseTemplate};

use super::super::leak::Capture;
use super::super::operator::{document, get};
use super::super::pixm::Harness;
use super::{
    BSN, FAMILY, FIRST, MASTER, SECOND, SUBSCRIBER, context, feeding, in_error, patient, person,
    request, rows, sender, subscribe, until, with_master,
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

    let _stop = sender(&store, &wake, &harness.audit);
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

/// A subscriber that is away: it answers `503` until [`Away::back`].
struct Away {
    stub: MockServer,
    id: Uuid,
    endpoint: String,
}

impl Away {
    /// Subscribes one that is away to every change `store` makes.
    async fn subscribed(store: &Store) -> Self {
        let stub = MockServer::start().await;
        answering(&stub, 503).await;
        let endpoint = format!("{}/pmir", stub.uri());
        let id = subscribe(store, "Patient", &endpoint).await;
        Self { stub, id, endpoint }
    }

    /// Answers `200` from now on, and forgets the requests before.
    async fn back(&self) {
        self.stub.reset().await;
        answering(&self.stub, 200).await;
    }

    /// The subscription's status and error.
    async fn status(&self, store: &Store) -> (String, Option<String>) {
        let read = subscription::read(store, self.id, SUBSCRIBER)
            .await
            .expect("reads")
            .expect("there");
        (
            read.status.value.expect("a status"),
            read.error.and_then(|error| error.value),
        )
    }

    /// Waits until the first message was tried `attempts` times.
    async fn tried(&self, store: &Store, attempts: i32) {
        for _ in 0..400 {
            let made: Option<i32> = sqlx::query_scalar(
                "SELECT attempts FROM pix.outbox WHERE subscription_id = $1 ORDER BY id LIMIT 1",
            )
            .bind(self.id)
            .fetch_optional(store.pool())
            .await
            .expect("the attempts read");
            if made.is_some_and(|made| made >= attempts) {
                return;
            }
            tokio::time::sleep(Duration::from_millis(25)).await;
        }
        panic!("the first message was not tried {attempts} times");
    }
}

/// Has `stub` answer every post with `status`.
async fn answering(stub: &MockServer, status: u16) {
    Mock::given(method("POST"))
        .and(path("/pmir"))
        .respond_with(ResponseTemplate::new(status))
        .mount(stub)
        .await;
}

/// Has `stub` answer every post with `200` and a response message of `code`, whose
/// outcome names the patient in its text.
///
/// PMIR 1.6.0 §2:3.93.4.2.2: "a Bundle Resource with the type set to "message" and one
/// entry that is a `MessageHeader` Resource that reports the outcome of processing".
async fn reporting(stub: &MockServer, code: &str) {
    let answer = serde_json::json!({
        "resourceType": "Bundle",
        "type": "message",
        "entry": [{"resource": {
            "resourceType": "MessageHeader",
            "contained": [{"resourceType": "OperationOutcome", "id": "outcome", "issue": [
                {"severity": "error", "code": "not-found", "diagnostics": format!("no {FAMILY}")}
            ]}],
            "eventUri": "urn:ihe:iti:pmir:2019:patient-feed-response",
            "source": {"endpoint": "https://subscriber.example.org/fhir"},
            "response": {"identifier": "m-1", "code": code, "details": {"reference": "#outcome"}}
        }}]
    });
    Mock::given(method("POST"))
        .and(path("/pmir"))
        .respond_with(
            ResponseTemplate::new(200)
                .set_body_raw(answer.to_string(), "application/fhir+json; charset=utf-8"),
        )
        .mount(stub)
        .await;
}

/// Creates the first master identity, then writes it as `names` one after the
/// other.
async fn changed(feeder: &super::super::feeds::Fed, names: &[&str]) {
    for (index, name) in names.iter().enumerate() {
        let change = if index == 0 {
            MasterChange::Create
        } else {
            MasterChange::Update
        };
        feeder
            .master(
                change,
                MASTER,
                person(FIRST),
                &patient(FIRST, name),
                &context(),
            )
            .await
            .expect("changed");
    }
}

/// The given names of the patients `stub` received, a list for each message.
async fn named(stub: &MockServer) -> Vec<Vec<String>> {
    stub.received_requests()
        .await
        .unwrap_or_default()
        .iter()
        .map(|request| {
            let message: Value = serde_json::from_slice(&request.body).expect("a JSON message");
            message["entry"][1]["resource"]["entry"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(|entry| entry["resource"]["name"][0]["given"][0].as_str())
                .map(str::to_owned)
                .collect()
        })
        .collect()
}

#[tokio::test]
async fn a_subscriber_away_past_the_attempts_gets_every_message_in_order_once_it_is_back() {
    if !e2e_enabled() {
        return;
    }
    let harness = Harness::start(with_master()).await;
    let wake = Wake::default();
    let store = feeding(&harness, 2, &wake);
    let away = Away::subscribed(&store).await;
    let feeder =
        super::super::feeds::Fed::with(Feeder::new(store.clone(), &harness.matching), &store);
    changed(&feeder, &["Anna", "Annie"]).await;
    let _stop = sender(&store, &wake, &harness.audit);
    away.tried(&store, 5).await;
    let (status, error) = away.status(&store).await;
    assert_eq!("error", status);
    assert!(
        error.is_some_and(|error| error.contains("503")),
        "the error names the failure"
    );
    assert!(
        rows(&store).await.iter().all(|row| !row.2 && !row.3),
        "nothing is given up and nothing overtakes"
    );
    feeder
        .master(
            MasterChange::Update,
            MASTER,
            person(FIRST),
            &patient(FIRST, "Anouk"),
            &context(),
        )
        .await
        .expect("updated");
    assert_eq!(
        3,
        rows(&store).await.len(),
        "a change made while the subscription is in error waits too"
    );
    away.back().await;
    until(&store, |rows| rows.iter().all(|row| row.2)).await;
    assert_eq!(
        vec![vec!["Anna"], vec!["Annie"], vec!["Anouk"]],
        named(&away.stub).await,
        "each once, in the order they were made"
    );
    assert_eq!(
        (String::from("active"), None),
        away.status(&store).await,
        "a message that is taken ends the error"
    );
}

#[tokio::test]
async fn an_enable_starts_at_once_with_the_first_message_not_taken() {
    if !e2e_enabled() {
        return;
    }
    let harness = Harness::start(with_master()).await;
    let wake = Wake::default();
    let store = feeding(&harness, 1, &wake);
    let away = Away::subscribed(&store).await;
    let feeder =
        super::super::feeds::Fed::with(Feeder::new(store.clone(), &harness.matching), &store);
    changed(&feeder, &["Anna", "Annie"]).await;
    let stop = sender(&store, &wake, &harness.audit);
    away.tried(&store, 1).await;
    stop.send(true).expect("the sender runs");
    // No attempt falls due by itself any more, so what follows is the enable's.
    sqlx::query("UPDATE pix.outbox SET next_at = now() + interval '1 hour'")
        .execute(store.pool())
        .await
        .expect("the attempts are put off");
    away.back().await;
    let enable = request("Patient", &away.endpoint, "requested");
    let requested = RequestedSubscription::read(Format::Json, enable.to_string().as_bytes())
        .expect("a PMIR Subscription");
    assert!(matches!(
        subscription::update(
            &mut store.pool().acquire().await.expect("a connection"),
            store.sealer(),
            away.id,
            &requested,
            SUBSCRIBER,
        )
        .await,
        Ok(Updated::Done { claimed: false, .. })
    ));
    let _stop = sender(&store, &wake, &harness.audit);
    until(&store, |rows| rows.iter().all(|row| row.2)).await;
    assert_eq!(
        vec![vec!["Anna"], vec!["Annie"]],
        named(&away.stub).await,
        "the message it did not take comes first"
    );
}

#[tokio::test]
async fn a_disabled_subscription_waits_and_a_deleted_one_leaves_nothing_waiting() {
    if !e2e_enabled() {
        return;
    }
    let harness = Harness::start(with_master()).await;
    let wake = Wake::default();
    let store = feeding(&harness, 1, &wake);
    let away = Away::subscribed(&store).await;
    let feeder =
        super::super::feeds::Fed::with(Feeder::new(store.clone(), &harness.matching), &store);
    changed(&feeder, &["Anna"]).await;
    let mut connection = store.pool().acquire().await.expect("a connection");
    let disable = request("Patient", &away.endpoint, "off");
    let requested = RequestedSubscription::read(Format::Json, disable.to_string().as_bytes())
        .expect("a PMIR Subscription");
    let disabled = subscription::update(
        &mut connection,
        store.sealer(),
        away.id,
        &requested,
        SUBSCRIBER,
    )
    .await
    .expect("the update runs");
    assert!(matches!(disabled, Updated::Done { .. }), "{disabled:?}");
    let next = ferropix_server::store::outbox::next_due(&store)
        .await
        .expect("reads")
        .due;
    assert_eq!(None, next, "nothing is sent to it");
    assert!(!rows(&store).await[0].3, "its message waits");
    assert_eq!(vec![true], payloads(&store).await, "with what it says");
    let ended = ending::end(&mut connection, away.id, Ender::Client(SUBSCRIBER))
        .await
        .expect("deleted");
    assert!(ended.is_some_and(|ended| ended.telling.is_empty() && ended.untold.is_empty()));
    assert!(rows(&store).await[0].3, "nobody waits for it any more");
    assert_eq!(vec![false], payloads(&store).await, "nor for what it said");
}

/// Whether each PMIR row still holds its payload, oldest first.
async fn payloads(store: &Store) -> Vec<bool> {
    sqlx::query_scalar(
        "SELECT payload_sealed IS NOT NULL FROM pix.outbox WHERE channel = 'pmir' ORDER BY id",
    )
    .fetch_all(store.pool())
    .await
    .expect("the outbox reads")
}

#[tokio::test]
async fn an_operator_sees_who_is_behind_and_has_it_tried_or_passes_over_it() {
    if !e2e_enabled() {
        return;
    }
    let harness = Harness::start(with_master()).await;
    let wake = Wake::default();
    let store = feeding(&harness, 1, &wake);
    let away = Away::subscribed(&store).await;
    let feeder =
        super::super::feeds::Fed::with(Feeder::new(store.clone(), &harness.matching), &store);
    assert_eq!(Vec::<Delivery>::new(), behind(&harness).await);
    changed(&feeder, &["Anna", "Annie"]).await;
    let stop = sender(&store, &wake, &harness.audit);
    away.tried(&store, 1).await;
    stop.send(true).expect("the sender runs");
    let listed = behind(&harness).await;
    assert_eq!(1, listed.len(), "one recipient");
    let first = &listed[0];
    assert_eq!("127.0.0.1", first.recipient);
    assert_eq!(Some(away.id.to_string()), first.subscription);
    assert_eq!(2, first.waiting);
    assert!(first.failure.contains("503"), "{}", first.failure);
    let health = Behind::new(store.clone()).check().await;
    assert_eq!(State::Degraded, health.state());
    let retry = format!("/operator/deliveries/{}/retry", first.id);
    assert_eq!(StatusCode::NO_CONTENT, decide(&harness, &retry, "").await);
    let skip = format!("/operator/deliveries/{}/skip", first.id);
    assert_eq!(
        StatusCode::BAD_REQUEST,
        decide(&harness, &skip, r#"{"reason":" "}"#).await,
        "a reason is asked"
    );
    let reason = r#"{"reason":"the subscriber refuses this message"}"#;
    assert_eq!(
        StatusCode::NO_CONTENT,
        decide(&harness, &skip, reason).await
    );
    assert_eq!(
        StatusCode::NOT_FOUND,
        decide(&harness, &skip, reason).await,
        "it holds nobody back any more"
    );
    let trail: Vec<(String, Option<String>)> = sqlx::query_as(
        "SELECT kind, reason FROM pix.steward_action WHERE kind LIKE '%-delivery' ORDER BY id",
    )
    .fetch_all(store.pool())
    .await
    .expect("the trail reads");
    assert_eq!(
        vec![
            (String::from("retry-delivery"), None),
            (
                String::from("skip-delivery"),
                Some(String::from("the subscriber refuses this message"))
            ),
        ],
        trail
    );
    let recorded: Vec<String> = harness
        .audit_texts()
        .await
        .into_iter()
        .filter(|text| text.contains("waiting_message"))
        .collect();
    assert_eq!(2, recorded.len(), "one record for each decision");
    assert!(recorded[0].contains("retry-delivery") && recorded[1].contains("skip-delivery"));
    assert!(recorded[1].contains("the subscriber refuses this message"));
    assert!(
        recorded.iter().all(|text| !text.contains("Annie")),
        "no record names the patient"
    );
    away.back().await;
    let _stop = sender(&store, &wake, &harness.audit);
    until(&store, |rows| rows.get(1).is_some_and(|row| row.2)).await;
    assert_eq!(vec![vec!["Annie"]], named(&away.stub).await);
    assert_eq!(Vec::<Delivery>::new(), behind(&harness).await);
}

// NOTE: FHIR R4 response-code, transient-error: "wait and try again".
#[tokio::test]
async fn a_transient_error_in_a_200_is_tried_again_until_the_message_is_taken() {
    if !e2e_enabled() {
        return;
    }
    let harness = Harness::start(with_master()).await;
    let wake = Wake::default();
    let store = feeding(&harness, 2, &wake);
    let away = Away::subscribed(&store).await;
    away.stub.reset().await;
    reporting(&away.stub, "transient-error").await;
    let feeder =
        super::super::feeds::Fed::with(Feeder::new(store.clone(), &harness.matching), &store);
    changed(&feeder, &["Anna", "Annie"]).await;
    let _stop = sender(&store, &wake, &harness.audit);
    away.tried(&store, 3).await;
    let (status, error) = away.status(&store).await;
    assert_eq!("error", status);
    assert!(error.is_some_and(|error| error.contains("transient-error: not-found")));
    assert!(rows(&store).await.iter().all(|row| !row.2 && !row.3));
    away.stub.reset().await;
    reporting(&away.stub, "ok").await;
    until(&store, |rows| rows.iter().all(|row| row.2)).await;
    let mut told = named(&away.stub).await;
    // An attempt may reach the stub between its two answers.
    told.dedup();
    assert_eq!(vec![vec!["Anna"], vec!["Annie"]], told, "in their order");
}

// NOTE: FHIR R4 response-code, fatal-error: "There is no point in re-sending without change."
#[tokio::test]
async fn a_fatal_error_in_a_200_is_shown_to_the_operator_and_not_sent_again_by_itself() {
    if !e2e_enabled() {
        return;
    }
    let capture = Capture::default();
    let _subscriber = tracing::subscriber::set_default(capture.subscriber());
    let harness = Harness::start(with_master()).await;
    let wake = Wake::default();
    let store = feeding(&harness, 3, &wake);
    let away = Away::subscribed(&store).await;
    away.stub.reset().await;
    reporting(&away.stub, "fatal-error").await;
    let feeder =
        super::super::feeds::Fed::with(Feeder::new(store.clone(), &harness.matching), &store);
    changed(&feeder, &["Anna", "Annie"]).await;
    let _stop = sender(&store, &wake, &harness.audit);
    away.tried(&store, 1).await;
    let listed = behind(&harness).await;
    assert_eq!(1, listed.len(), "one recipient");
    let first = &listed[0];
    assert_eq!(2, first.waiting, "nothing overtakes the refused message");
    assert_eq!(
        "the subscriber answered fatal-error: not-found",
        first.failure
    );
    assert_eq!(None, first.next_attempt_at, "no attempt falls due");
    assert_eq!(1, named(&away.stub).await.len(), "it was sent once");
    let (status, error) = away.status(&store).await;
    assert_eq!("error", status, "at the first refusal");
    assert!(error.is_some_and(|error| !error.contains(FAMILY)));
    assert_eq!(
        State::Degraded,
        Behind::new(store.clone()).check().await.state()
    );
    assert!(!capture.text().contains(FAMILY), "no text of the answer");
    away.back().await;
    let retry = format!("/operator/deliveries/{}/retry", first.id);
    assert_eq!(StatusCode::NO_CONTENT, decide(&harness, &retry, "").await);
    wake.now();
    until(&store, |rows| rows.iter().all(|row| row.2)).await;
    assert_eq!(vec![vec!["Anna"], vec!["Annie"]], named(&away.stub).await);
}

/// The recipients the server lists as behind.
async fn behind(harness: &Harness) -> Vec<Delivery> {
    document::<Deliveries>(
        &get(harness, "/operator/deliveries").await,
        "the deliveries",
    )
    .behind
}

/// Posts `body` to `uri` as an administrator, and returns the answer's status.
async fn decide(harness: &Harness, uri: &str, body: &str) -> StatusCode {
    harness
        .send(
            Method::POST,
            uri,
            Some(&harness.admin()),
            &[(header::CONTENT_TYPE, "application/json")],
            Some(body.to_owned()),
        )
        .await
        .status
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
    let _stop = sender(&store, &wake, &harness.audit);
    in_error(&store).await;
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
