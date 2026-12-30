// SPDX-FileCopyrightText: Cadasto B.V.
// SPDX-License-Identifier: BUSL-1.1

//! A subscription that ends while the message of an erasure waits for it (#1352, GDPR
//! Art. 19): an administrator or an erasure that ends it lets the message go out first,
//! within its time, and a subscriber that ends its own is sent nothing (PMIR 1.6.0
//! §2:3.94.4.5). Whoever is not told is named in the answer and in the audit trail. How an
//! end by anybody but the subscriber works is our own design.

use ferropix_operator_api::subscription::Ended;
use ferropix_server::config::section::outbox::Outbox;
use ferropix_server::feed::erase::Told;
use ferropix_server::outbox::{Channels, Ends};
use ferropix_server::store::Store;
use ferropix_server::store::ending::{self, Ender};
use ferropix_server::store::outbox::{self, Channel, Message, Wake};
use ferropix_testkit::containers::e2e_enabled;
use http::{Method, StatusCode, header};
use secrecy::SecretString;
use uuid::Uuid;
use wiremock::matchers::method;
use wiremock::{Mock, MockServer, ResponseTemplate};

use super::told::updated;
use super::{
    HOSPITAL, Harness, LABORATORY, asked, both, count, erase, erased, feed, journal_of,
    synthetic_seeds,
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

/// Whether the sender finds that the sending to an ended subscription is over.
async fn ends(store: &Store) -> bool {
    outbox::next_due(store).await.expect("it reads").over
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
    assert!(!ends(&store).await, "so the sender ends nothing yet");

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
    assert!(ends(&store).await, "the sender is told so");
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

/// Lets the end of every subscription have passed, each with the status `status`.
async fn past(store: &Store, status: &str) {
    sqlx::query(
        "UPDATE pix.subscription SET status = $1,
             resource = resource || jsonb_build_object('end', '2020-01-31T12:00:00Z')",
    )
    .bind(status)
    .execute(store.pool())
    .await
    .expect("its end has passed");
}

/// Erases the hospital's patient, and returns whom that concerned.
async fn concerned(store: &Store) -> Told {
    let journal = journal_of(store).await;
    let asked = asked(store, HOSPITAL).await;
    let erasing = erase(store, &asked, &context()).await.expect("it goes");
    let lined = erasing.lined(&journal).await.expect("it has its line");
    let told = lined.told().clone();
    lined.commit().await.expect("erased");
    told
}

#[tokio::test]
async fn a_subscriber_past_its_end_gets_no_update_of_a_person_who_stays_and_is_named() {
    if !e2e_enabled() {
        return;
    }
    let harness = Harness::start(synthetic_seeds()).await;
    both(&harness).await;
    let store = feeding(&harness, 3, &Wake::default());
    subscribe(&store, "Patient", ENDPOINT).await;
    past(&store, "active").await;
    let Told { recipients, .. } = concerned(&store).await;
    assert_eq!(0, waiting(&store).await, "an update holds demographics");
    assert!(recipients.untold.contains(ENDPOINT), "{recipients:?}");
}

#[tokio::test]
async fn a_subscriber_past_its_end_that_is_off_finds_the_deletion_and_no_update() {
    if !e2e_enabled() {
        return;
    }
    for stays in [false, true] {
        let harness = Harness::start(synthetic_seeds()).await;
        if stays {
            both(&harness).await;
        } else {
            feed(&harness, HOSPITAL, None, None).await;
        }
        let store = feeding(&harness, 3, &Wake::default());
        subscribe(&store, "Patient", ENDPOINT).await;
        past(&store, "off").await;
        let recipients = concerned(&store).await.recipients;
        assert_eq!(
            !stays,
            recipients.waiting.contains(ENDPOINT),
            "{recipients:?}"
        );
        assert_eq!(
            stays,
            recipients.untold.contains(ENDPOINT),
            "{recipients:?}"
        );
        assert_eq!(i64::from(!stays), waiting(&store).await);
    }
}

#[tokio::test]
async fn a_subscription_past_its_end_that_an_administrator_ends_takes_the_deletion_first() {
    if !e2e_enabled() {
        return;
    }
    let harness = Harness::start(synthetic_seeds()).await;
    let (store, id, act) = told(&harness, &Wake::default(), ENDPOINT).await;
    past(&store, "active").await;
    let said: Ended = document(&ended(&harness, id).await, "the end");
    assert_eq!(vec![act.to_string()], Vec::from_iter(said.erasures));
    assert!(said.sent_until.is_some(), "it is sent for a while");
    assert_eq!(1, waiting(&store).await, "the deletion waits still");
}

/// The book tells the operator to ask who had a subscription before.
#[tokio::test]
async fn a_subscription_that_was_over_before_the_erasure_gets_nothing_and_is_not_named() {
    if !e2e_enabled() {
        return;
    }
    let harness = Harness::start(synthetic_seeds()).await;
    feed(&harness, HOSPITAL, None, None).await;
    let store = feeding(&harness, 3, &Wake::default());
    let id = subscribe(&store, "Patient", ENDPOINT).await;
    past(&store, "active").await;
    let answer = ended(&harness, id).await;
    assert_eq!(
        StatusCode::NO_CONTENT,
        answer.status,
        "nothing waited for it"
    );
    let recipients = concerned(&store).await.recipients;
    assert_eq!(0, waiting(&store).await);
    assert!(!recipients.untold.contains(ENDPOINT), "{recipients:?}");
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
    let Told { recipients, ended } = concerned(&store).await;
    assert!(
        recipients.untold.contains(ENDPOINT),
        "the person stays, and has the number no more: {recipients:?}"
    );
    let ids: Vec<Uuid> = ended.iter().map(|one| one.id).collect();
    assert_eq!(vec![id], ids);
    assert_eq!(0, waiting(&store).await);
}

/// The payloads of the messages that wait, opened.
async fn waits(store: &Store) -> Vec<String> {
    let rows: Vec<(Uuid, Vec<u8>)> = sqlx::query_as(
        "SELECT id, payload_sealed FROM pix.outbox
         WHERE delivered_at IS NULL AND abandoned_at IS NULL ORDER BY id",
    )
    .fetch_all(store.pool())
    .await
    .expect("the outbox reads");
    let opened = |(id, sealed): (Uuid, Vec<u8>)| {
        let payload = store.sealer().open(id, &sealed).expect("it opens");
        payload.expose().to_owned()
    };
    rows.into_iter().map(opened).collect()
}

/// Holds that one message waits in `store`, which deletes a patient and holds none of
/// `others`.
async fn assert_only_the_deletion_waits(store: &Store, others: &[&str]) {
    let waiting = waits(store).await;
    assert_eq!(1, waiting.len(), "the deletion alone");
    assert!(waiting[0].contains("DELETE"));
    for other in others {
        assert!(!waiting[0].contains(other), "it names nobody else");
    }
}

/// Another patient of the hospital.
const OTHER: (&str, &str, &str) = (HOSPITAL.0, "HX-7709", "Verzingax");

#[tokio::test]
async fn an_ended_subscriber_is_told_nothing_of_a_patient_who_stays() {
    if !e2e_enabled() {
        return;
    }
    let harness = Harness::start(synthetic_seeds()).await;
    feed(&harness, OTHER, None, None).await;
    both(&harness).await;
    let store = feeding(&harness, 3, &Wake::default());
    let id = subscribe(&store, "Patient", ENDPOINT).await;
    let first = asked(&store, OTHER).await;
    erased(&store, &first).await.expect("erased");
    assert_eq!(StatusCode::OK, ended(&harness, id).await.status);
    let second = asked(&store, HOSPITAL).await;
    erased(&store, &second).await.expect("erased");
    assert_only_the_deletion_waits(&store, &[LABORATORY.1, LABORATORY.2]).await;
}

#[tokio::test]
async fn the_end_keeps_no_message_of_an_erasure_that_tells_of_somebody_else() {
    if !e2e_enabled() {
        return;
    }
    let harness = Harness::start(synthetic_seeds()).await;
    // The laboratory gave the same number to another patient.
    let namesake = (LABORATORY.0, HOSPITAL.1, "Quastorix");
    feed(&harness, HOSPITAL, None, None).await;
    feed(&harness, namesake, None, None).await;
    let store = feeding(&harness, 3, &Wake::default());
    let id = subscribe(&store, "Patient", ENDPOINT).await;
    updated(&harness, &store).await;
    let asked = asked(&store, HOSPITAL).await;
    erased(&store, &asked).await.expect("erased");
    let live = waits(&store).await;
    assert_eq!(2, live.len(), "a live one is told of both");
    assert!(live.iter().any(|payload| payload.contains(namesake.2)));
    assert_eq!(StatusCode::OK, ended(&harness, id).await.status);
    assert_only_the_deletion_waits(&store, &[namesake.2]).await;
}

/// Has a feed write a message for a subscription that `by` ends at the same moment, and
/// returns the store once both are done.
async fn raced(harness: &Harness, by: Ender<'_>) -> Store {
    let (store, id, _act) = told(harness, &Wake::default(), ENDPOINT).await;
    let message = Message {
        channel: Channel::Pmir,
        destination: ENDPOINT.to_owned(),
        media_type: "application/fhir+json",
        payload: SecretString::from("a synthetic message of another patient"),
        max_attempts: 3,
        subscription: Some(id),
        consumer: None,
        carrying: None,
    };
    let mut ending = store.pool().begin().await.expect("a transaction");
    let over = ending::end(&mut ending, id, by).await.expect("it ends");
    assert!(over.is_some());
    let mut feeding = std::pin::pin!(outbox::enqueue(store.pool(), store.sealer(), &message));
    tokio::select! {
        _ = &mut feeding => panic!("the feed does not wait for the end"),
        () = super::raced::a_session_waits(harness) => {}
    }
    ending.commit().await.expect("it commits");
    feeding.await.expect("the feed goes on");
    store.clone()
}

#[tokio::test]
async fn a_feed_that_races_with_the_end_leaves_no_message_for_an_ending_subscription() {
    if !e2e_enabled() {
        return;
    }
    let harness = Harness::start(synthetic_seeds()).await;
    let store = raced(&harness, Ender::Administrator).await;
    assert_only_the_deletion_waits(&store, &["another patient"]).await;
}

#[tokio::test]
async fn a_feed_that_races_with_a_subscribers_own_end_leaves_no_message() {
    if !e2e_enabled() {
        return;
    }
    let harness = Harness::start(synthetic_seeds()).await;
    let store = raced(&harness, Ender::Client(SUBSCRIBER)).await;
    assert_eq!(Vec::<String>::new(), waits(&store).await);
}

#[tokio::test]
async fn the_sending_to_an_ended_subscriber_stops_also_while_pmir_is_off() {
    if !e2e_enabled() {
        return;
    }
    let harness = Harness::start(synthetic_seeds()).await;
    let wake = Wake::default();
    let (store, id, act) = told(&harness, &wake, ENDPOINT).await;
    assert_eq!(StatusCode::OK, ended(&harness, id).await.status);
    sqlx::query("UPDATE pix.subscription SET ending_until = now() - interval '1 second'")
        .execute(store.pool())
        .await
        .expect("its time is over");
    let channels = Channels {
        ends: Some(Ends {
            audit: harness.audit.clone(),
            registry: harness.public_base_url.clone(),
        }),
        ..Channels::default()
    };
    let (stop, stopped) = tokio::sync::watch::channel(false);
    let retention = Outbox::default().resolve().expect("the default retention");
    let _sender = ferropix_server::outbox::start(store.clone(), channels, retention, wake, stopped);
    over(&store, id).await;
    stop.send(true).expect("the sender runs");
    assert_eq!(0, waiting(&store).await);
    assert_eq!(1, untold(&harness, act).await);
}

#[tokio::test]
async fn an_end_after_the_erasure_sends_no_update_of_the_person_who_stays() {
    if !e2e_enabled() {
        return;
    }
    let harness = Harness::start(synthetic_seeds()).await;
    both(&harness).await;
    let store = feeding(&harness, 3, &Wake::default());
    let id = subscribe(&store, "Patient", ENDPOINT).await;
    let asked = asked(&store, HOSPITAL).await;
    let act = erased(&store, &asked).await.expect("erased").act;
    let live = waits(&store).await;
    assert!(live.len() == 1 && live[0].contains(LABORATORY.2));
    let answer = ended(&harness, id).await;
    assert_eq!(Vec::<String>::new(), waits(&store).await);
    assert_eq!(StatusCode::OK, answer.status, "{}", answer.body);
    assert_eq!(1, untold(&harness, act).await, "somebody has to tell it");
}

#[tokio::test]
async fn an_ending_subscriber_that_is_told_nothing_of_the_act_is_named() {
    if !e2e_enabled() {
        return;
    }
    let harness = Harness::start(synthetic_seeds()).await;
    feed(&harness, OTHER, None, None).await;
    both(&harness).await;
    let store = feeding(&harness, 3, &Wake::default());
    let id = subscribe(&store, "Patient", ENDPOINT).await;
    let first = asked(&store, OTHER).await;
    erased(&store, &first).await.expect("erased");
    assert_eq!(StatusCode::OK, ended(&harness, id).await.status);
    let recipients = concerned(&store).await.recipients;
    assert!(recipients.untold.contains(ENDPOINT), "{recipients:?}");
    assert!(!recipients.waiting.contains(ENDPOINT), "{recipients:?}");
}

#[tokio::test]
async fn an_ending_subscriber_that_gets_the_deletion_is_not_named() {
    if !e2e_enabled() {
        return;
    }
    let harness = Harness::start(synthetic_seeds()).await;
    feed(&harness, OTHER, None, None).await;
    feed(&harness, HOSPITAL, None, None).await;
    let store = feeding(&harness, 3, &Wake::default());
    let id = subscribe(&store, "Patient", ENDPOINT).await;
    let first = asked(&store, OTHER).await;
    erased(&store, &first).await.expect("erased");
    assert_eq!(StatusCode::OK, ended(&harness, id).await.status);
    let recipients = concerned(&store).await.recipients;
    assert!(recipients.waiting.contains(ENDPOINT), "{recipients:?}");
    assert!(!recipients.untold.contains(ENDPOINT), "{recipients:?}");
}

#[tokio::test]
async fn a_message_about_somebody_else_tells_nobody_of_the_erasure() {
    if !e2e_enabled() {
        return;
    }
    let harness = Harness::start(synthetic_seeds()).await;
    // The laboratory gave the same number to another patient.
    let namesake = (LABORATORY.0, HOSPITAL.1, "Quastorix");
    feed(&harness, HOSPITAL, None, None).await;
    feed(&harness, namesake, None, None).await;
    let store = feeding(&harness, 3, &Wake::default());
    subscribe(&store, "Patient", ENDPOINT).await;
    let criteria = format!("Patient?identifier={}|{}", namesake.0, namesake.1);
    let theirs = "https://laboratory.example.org/pmir";
    let id = subscribe(&store, &criteria, theirs).await;
    updated(&harness, &store).await;
    let recipients = concerned(&store).await.recipients;
    assert!(recipients.waiting.contains(ENDPOINT), "{recipients:?}");
    assert!(!recipients.waiting.contains(theirs), "{recipients:?}");
    assert_eq!(StatusCode::NO_CONTENT, ended(&harness, id).await.status);
}
