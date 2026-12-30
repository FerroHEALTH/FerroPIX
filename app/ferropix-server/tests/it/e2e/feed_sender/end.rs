// SPDX-FileCopyrightText: Cadasto B.V.
// SPDX-License-Identifier: BUSL-1.1

//! The end a subscriber states for its subscription (FHIR R4 `Subscription.end`: "The time
//! for the server to turn the subscription off", #1396): no change after it is written for
//! the subscriber.

#![expect(
    clippy::disallowed_types,
    reason = "the test seam: the messages are read as JSON values"
)]

use ferropix_server::feed::Feeder;
use ferropix_server::feed::master::MasterChange;
use ferropix_server::store::Store;
use ferropix_server::store::outbox::Wake;
use ferropix_server::store::subscription;
use ferropix_testkit::containers::e2e_enabled;
use ihe_iti::pmir::server::subscription::RequestedSubscription;
use ihe_iti::server::format::Format;
use serde_json::Value;
use uuid::Uuid;
use wiremock::matchers::method;
use wiremock::{Mock, MockServer, ResponseTemplate};

use super::super::feeds::Fed;
use super::super::pixm::Harness;
use super::{
    FIRST, MASTER, SUBSCRIBER, context, feeding, patient, person, request, rows, sender, until,
    with_master,
};

/// A moment that has passed.
const PASSED: &str = "2020-01-31T12:00:00Z";

/// A moment far ahead.
const AHEAD: &str = "2999-12-31T12:00:00Z";

/// Subscribes to every patient until `end` and returns the subscription's id.
async fn until_end(store: &Store, endpoint: &str, end: Option<&str>) -> Uuid {
    let mut asked = request("Patient", endpoint, "requested");
    if let Some(end) = end {
        asked["end"] = Value::from(end);
    }
    let asked = RequestedSubscription::read(Format::Json, asked.to_string().as_bytes())
        .expect("a PMIR Subscription");
    let mut connection = store.pool().acquire().await.expect("a connection");
    let made = subscription::create(&mut connection, store.sealer(), &asked, SUBSCRIBER)
        .await
        .expect("stored")
        .expect("each header has its value");
    Uuid::parse_str(made.id.as_deref().expect("an id")).expect("a UUID")
}

/// Sets the end the store holds of the subscription `id`, as time or a mistake would.
async fn ends(store: &Store, id: Uuid, end: &str) {
    let changed = sqlx::query(
        "UPDATE pix.subscription SET resource = jsonb_set(resource, '{end}', to_jsonb($2::text))
         WHERE id = $1",
    )
    .bind(id)
    .bind(end)
    .execute(store.pool())
    .await
    .expect("the end is set");
    assert_eq!(1, changed.rows_affected());
}

/// Sends `change` of the first patient, named `given`.
async fn fed(feeder: &Fed, change: MasterChange, given: &str) {
    let patient = patient(FIRST, given);
    feeder
        .master(change, MASTER, person(FIRST), &patient, &context())
        .await
        .expect("changed");
}

/// The subscriptions a message was written for, oldest first.
async fn written(store: &Store) -> Vec<Uuid> {
    rows(store).await.into_iter().map(|row| row.0).collect()
}

#[tokio::test]
async fn a_subscription_past_its_end_gets_no_message_and_the_others_do() {
    if !e2e_enabled() {
        return;
    }
    let harness = Harness::start(with_master()).await;
    let store = feeding(&harness, 3, &Wake::default());
    let over = until_end(&store, "http://localhost/over", Some(PASSED)).await;
    let ahead = until_end(&store, "http://localhost/ahead", Some(AHEAD)).await;
    let endless = until_end(&store, "http://localhost/endless", None).await;
    let feeder = Fed::with(Feeder::new(store.clone(), &harness.matching), &store);
    fed(&feeder, MasterChange::Create, "Anna").await;
    let mut told = written(&store).await;
    told.sort_unstable();
    let mut expected = vec![ahead, endless];
    expected.sort_unstable();
    assert_eq!(expected, told, "{over} is over");
}

#[tokio::test]
async fn an_end_that_is_no_moment_ends_nothing_and_stops_no_feed() {
    if !e2e_enabled() {
        return;
    }
    let harness = Harness::start(with_master()).await;
    let store = feeding(&harness, 3, &Wake::default());
    let id = until_end(&store, "http://localhost/patients", None).await;
    let feeder = Fed::with(Feeder::new(store.clone(), &harness.matching), &store);
    ends(&store, id, "2020-02-31T12:00:00Z").await;
    fed(&feeder, MasterChange::Create, "Anna").await;
    ends(&store, id, "").await;
    fed(&feeder, MasterChange::Update, "Berta").await;
    assert_eq!(vec![id, id], written(&store).await);
}

#[tokio::test]
async fn a_message_that_waits_when_the_end_comes_is_the_last_one() {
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
    let id = until_end(&store, &format!("{}/patients", stub.uri()), Some(AHEAD)).await;
    let feeder = Fed::with(Feeder::new(store.clone(), &harness.matching), &store);
    fed(&feeder, MasterChange::Create, "Anna").await;
    ends(&store, id, PASSED).await;
    fed(&feeder, MasterChange::Update, "Berta").await;
    let _stop = sender(&store, &wake, &harness.audit);
    until(&store, |rows| {
        !rows.is_empty() && rows.iter().all(|row| row.2)
    })
    .await;
    let received = stub.received_requests().await.expect("they are recorded");
    assert_eq!(1, received.len());
    let message = String::from_utf8_lossy(&received[0].body);
    assert!(message.contains("Anna") && !message.contains("Berta"));
}
