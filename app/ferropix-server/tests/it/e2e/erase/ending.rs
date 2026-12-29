// SPDX-FileCopyrightText: Cadasto B.V.
// SPDX-License-Identifier: BUSL-1.1

//! A subscription that ends while the message of an erasure waits for it (#1352, GDPR
//! Art. 19): an administrator or an erasure that ends it lets the message go out first,
//! within its time, and a subscriber that ends its own is sent nothing (PMIR 1.6.0
//! §2:3.94.4.5). Whoever is not told is named in the answer and in the audit trail. How an
//! end by anybody but the subscriber works is our own design.

use ferropix_operator_api::subscription::Ended;
use ferropix_server::feed::erase::Told;
use ferropix_server::store::Store;
use ferropix_server::store::outbox::Wake;
use ferropix_testkit::containers::e2e_enabled;
use http::{Method, StatusCode, header};
use uuid::Uuid;
use wiremock::matchers::method;
use wiremock::{Mock, MockServer, ResponseTemplate};

use super::{
    HOSPITAL, Harness, asked, both, count, erase, erased, feed, journal_of, synthetic_seeds,
};
use crate::auth::bearer;
use crate::e2e::feed_sender::{SUBSCRIBER, context, feeding, sender, subscribe, until};
use crate::e2e::operator::document;
use crate::e2e::pixm::Answer;

/// Where a subscriber nobody reaches takes its messages.
const ENDPOINT: &str = "https://subscriber.example.org/pmir";

/// A subscriber that answers each message with `status`.
async fn answering(status: u16) -> MockServer {
    let stub = MockServer::start().await;
    Mock::given(method("POST"))
        .respond_with(ResponseTemplate::new(status))
        .mount(&stub)
        .await;
    stub
}

/// A store that announces, with the hospital's patient erased while a subscriber to every
/// patient at `endpoint` waits for its messages; returns the subscription and the act.
async fn told(harness: &Harness, wake: &Wake, endpoint: &str) -> (Store, Uuid, Uuid) {
    let store = feeding(harness, 3, wake);
    let id = subscribe(&store, "Patient", endpoint).await;
    feed(harness, HOSPITAL, None, None).await;
    let asked = asked(&store, HOSPITAL).await;
    let done = erased(&store, &asked).await.expect("erased");
    (store, id, done.act)
}

/// Ends the subscription `id` as an administrator.
async fn ended(harness: &Harness, id: Uuid) -> Answer {
    harness
        .send(
            Method::POST,
            &format!("/operator/subscriptions/{id}/end"),
            Some(&harness.admin()),
            &[(header::CONTENT_TYPE, "application/json")],
            Some(String::from(r#"{"reason":"the laboratory is closed"}"#)),
        )
        .await
}

/// How many messages wait.
async fn waiting(store: &Store) -> i64 {
    let rows = "outbox WHERE delivered_at IS NULL AND abandoned_at IS NULL";
    count(store, rows).await
}

/// Waits until the sending to the subscription `id` is over.
async fn over(store: &Store, id: Uuid) {
    for _ in 0..400 {
        let ending: bool = sqlx::query_scalar(
            "SELECT ending_until IS NOT NULL FROM pix.subscription WHERE id = $1",
        )
        .bind(id)
        .fetch_one(store.pool())
        .await
        .expect("the subscription reads");
        if !ending {
            return;
        }
        tokio::time::sleep(std::time::Duration::from_millis(25)).await;
    }
    panic!("the sending does not end");
}

/// The audit records that say that the subscriber is not told of the act `act`.
async fn untold(harness: &Harness, act: Uuid) -> usize {
    let records = harness.audit_texts().await;
    let names = |text: &&String| text.contains("not-told") && text.contains(&act.to_string());
    records.iter().filter(names).count()
}

#[tokio::test]
async fn a_subscription_an_administrator_ends_takes_the_deletion_first() {
    if !e2e_enabled() {
        return;
    }
    let harness = Harness::start(synthetic_seeds()).await;
    let wake = Wake::default();
    let stub = answering(200).await;
    let (store, id, act) = told(&harness, &wake, &stub.uri()).await;
    assert_eq!(1, waiting(&store).await);
    let answer = ended(&harness, id).await;
    assert_eq!(StatusCode::OK, answer.status, "{}", answer.body);
    let said: Ended = document(&answer, "the end");
    assert_eq!(vec![act.to_string()], Vec::from_iter(said.erasures));
    assert!(said.sent_until.is_some(), "it is sent for a while");
    assert_eq!(1, waiting(&store).await, "the deletion waits still");

    let stop = sender(&store, &wake, &harness.audit);
    until(&store, |rows| rows.iter().all(|row| row.2)).await;
    over(&store, id).await;
    stop.send(true).expect("the sender runs");
    let sent = stub.received_requests().await.expect("the requests");
    assert_eq!(1, sent.len());
    assert!(String::from_utf8_lossy(&sent[0].body).contains("DELETE"));
    assert_eq!(0, untold(&harness, act).await, "it was told");
}

#[tokio::test]
async fn what_is_no_erasure_is_not_sent_to_an_ended_subscription() {
    if !e2e_enabled() {
        return;
    }
    let harness = Harness::start(synthetic_seeds()).await;
    let (store, id, _act) = told(&harness, &Wake::default(), ENDPOINT).await;
    sqlx::query("UPDATE pix.outbox SET erasure = NULL")
        .execute(store.pool())
        .await
        .expect("it tells of no erasure");
    let answer = ended(&harness, id).await;
    assert_eq!(StatusCode::NO_CONTENT, answer.status, "{}", answer.body);
    assert_eq!(0, waiting(&store).await);
}

#[tokio::test]
async fn a_subscriber_that_takes_nothing_in_time_is_named_as_not_told() {
    if !e2e_enabled() {
        return;
    }
    let harness = Harness::start(synthetic_seeds()).await;
    let wake = Wake::default();
    let stub = answering(503).await;
    let (store, id, act) = told(&harness, &wake, &stub.uri()).await;
    assert_eq!(StatusCode::OK, ended(&harness, id).await.status);
    sqlx::query("UPDATE pix.subscription SET ending_until = now() - interval '1 second'")
        .execute(store.pool())
        .await
        .expect("its time is over");
    let stop = sender(&store, &wake, &harness.audit);
    over(&store, id).await;
    stop.send(true).expect("the sender runs");
    assert_eq!(0, waiting(&store).await, "it is sent no longer");
    assert_eq!(1, untold(&harness, act).await);
}

#[tokio::test]
async fn a_subscriber_that_ends_its_own_is_sent_nothing_and_named_as_not_told() {
    if !e2e_enabled() {
        return;
    }
    let harness = Harness::start(synthetic_seeds()).await;
    let (store, id, act) = told(&harness, &Wake::default(), ENDPOINT).await;
    let token = harness
        .issuer
        .token(SUBSCRIBER, "system/Subscription.cruds");
    let uri = format!("/fhir/Subscription/{id}");
    let answer = harness
        .send(Method::DELETE, &uri, Some(&bearer(&token)), &[], None)
        .await;
    assert_eq!(StatusCode::OK, answer.status, "{}", answer.body);
    assert!(answer.body.contains("OperationOutcome") && answer.body.contains("warning"));
    assert_eq!(0, waiting(&store).await, "PMIR 1.6.0 §2:3.94.4.5");
    assert_eq!(1, untold(&harness, act).await);
}

#[tokio::test]
async fn a_subscription_that_is_off_is_sent_nothing_when_it_ends() {
    if !e2e_enabled() {
        return;
    }
    let harness = Harness::start(synthetic_seeds()).await;
    let (store, id, act) = told(&harness, &Wake::default(), ENDPOINT).await;
    sqlx::query("UPDATE pix.subscription SET status = 'off'")
        .execute(store.pool())
        .await
        .expect("its subscriber disabled it");
    let said: Ended = document(&ended(&harness, id).await, "the end");
    assert_eq!(None, said.sent_until, "the administrator tells it");
    assert_eq!(0, waiting(&store).await);
    assert_eq!(1, untold(&harness, act).await);
}

#[tokio::test]
async fn a_subscriber_of_one_number_that_no_message_tells_is_named() {
    if !e2e_enabled() {
        return;
    }
    let harness = Harness::start(synthetic_seeds()).await;
    both(&harness).await;
    let store = feeding(&harness, 3, &Wake::default());
    let criteria = format!("Patient?identifier={}|{}", HOSPITAL.0, HOSPITAL.1);
    let id = subscribe(&store, &criteria, ENDPOINT).await;
    let journal = journal_of(&store).await;
    let asked = asked(&store, HOSPITAL).await;
    let erasing = erase(&store, &asked, &context()).await.expect("it goes");
    let lined = erasing.lined(&journal).await.expect("it has its line");
    let Told { recipients, ended } = lined.told().clone();
    lined.commit().await.expect("erased");
    assert!(
        recipients.untold.contains(ENDPOINT),
        "the person stays, and has the number no more: {recipients:?}"
    );
    let ids: Vec<Uuid> = ended.iter().map(|one| one.id).collect();
    assert_eq!(vec![id], ids);
    assert_eq!(0, waiting(&store).await);
}
