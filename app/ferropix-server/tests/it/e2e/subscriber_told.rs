// SPDX-FileCopyrightText: Cadasto B.V.
// SPDX-License-Identifier: BUSL-1.1

//! A subscriber whose feed carries no pseudonyms is told so (#1481), over
//! PostgreSQL behind `FERROPIX_E2E`.
//!
//! The answer to its `Subscription` states it, naming no domain; the operator reads
//! the domains in the list of subscriptions, on the page of the domain and in the
//! log. PMIR 1.6.0 says nothing of a pseudonym: our own design.
#![expect(
    clippy::disallowed_types,
    reason = "the test seam: the Subscription bodies and answers are JSON values"
)]

use ferropix_server::config::section::pseudonym::{Clients, PseudonymSeed};
use ferropix_server::store::{pseudonym, subscriber};
use ferropix_testkit::containers::e2e_enabled;
use http::{Method, StatusCode, header};
use serde_json::{Value, json};

use super::feed_sender::request;
use super::leak::Capture;
use super::pixm::{Harness, synthetic_seeds};
use crate::auth::bearer;

/// The extension that states it.
const PSEUDONYMS: &str = "https://ferropix.eu/fhir/StructureDefinition/subscription-pseudonyms";

/// The client named as a subscriber of the first domain.
const NAMED: &str = "synthetic-named";

/// A client that reads the first domain and is named by none as a subscriber.
const READER: &str = "synthetic-reader";

/// A client that both domains name as a subscriber.
const TWICE: &str = "synthetic-twice";

/// A client that may read no domain.
const OTHER: &str = "synthetic-other";

/// The first domain's namespace.
const FIRST: &str = "urn:oid:2.999.7.1";

/// The second domain's namespace.
const SECOND: &str = "urn:oid:2.999.7.2";

/// Starts a server with both domains, as the store holds them.
async fn started() -> Harness {
    let harness = Harness::start_feeding(synthetic_seeds()).await;
    for (namespace, readers, subscribers) in [
        (FIRST, vec![NAMED, READER, TWICE], vec![NAMED, TWICE]),
        (SECOND, vec![TWICE], vec![TWICE]),
    ] {
        sqlx::query(
            "INSERT INTO pix.pseudonym_domain (namespace, name, consumer_client_ids,
                                               reader_client_ids, subscriber_client_ids)
             VALUES ($1, 'Synthetic domain', '{}', $2, $3)",
        )
        .bind(namespace)
        .bind(readers)
        .bind(subscribers)
        .execute(harness.store.pool())
        .await
        .expect("the domain is stored");
    }
    harness
}

/// Sends `body` to `uri` as `client` and returns the `Subscription` answered.
async fn sent(
    harness: &Harness,
    client: &str,
    (method, uri): (Method, &str),
    body: Option<&Value>,
) -> Value {
    let token = bearer(&harness.issuer.token(client, "system/Subscription.cruds"));
    let headers = [
        (header::CONTENT_TYPE, "application/fhir+json"),
        (header::ACCEPT, "application/fhir+json"),
    ];
    let answer = harness
        .send(
            method,
            uri,
            Some(&token),
            &headers,
            body.map(Value::to_string),
        )
        .await;
    assert!(answer.status.is_success(), "{client}: {}", answer.body);
    for namespace in [FIRST, SECOND] {
        assert!(!answer.body.contains(namespace), "no domain is named");
    }
    answer.json()
}

/// The subscription `client` makes.
async fn made(harness: &Harness, client: &str) -> Value {
    let body = request("Patient", "https://consumer.example.org/pmir", "requested");
    let call = (Method::POST, "/fhir/Subscription");
    sent(harness, client, call, Some(&body)).await
}

/// What `subscription` states of the pseudonyms: whether it carries any, and the words.
fn stated(subscription: &Value) -> Vec<(Value, Value)> {
    let extensions = subscription["extension"].as_array().expect("extensions");
    let part = |of: &Value, url: &str, value: &str| {
        let parts = of["extension"].as_array().expect("its parts");
        parts
            .iter()
            .find(|part| part["url"] == url)
            .map_or(Value::Null, |part| part[value].clone())
    };
    extensions
        .iter()
        .filter(|extension| extension["url"] == PSEUDONYMS)
        .map(|one| {
            (
                part(one, "carried", "valueBoolean"),
                part(one, "text", "valueString"),
            )
        })
        .collect()
}

/// What the administrator reads at `uri`.
async fn administered(harness: &Harness, uri: &str) -> Value {
    let answer = harness
        .send(Method::GET, uri, Some(&harness.admin()), &[], None)
        .await;
    assert_eq!(StatusCode::OK, answer.status, "{}", answer.body);
    answer.json()
}

#[tokio::test]
async fn a_reader_that_no_domain_names_as_a_subscriber_is_told_by_every_answer() {
    if !e2e_enabled() {
        return;
    }
    let harness = started().await;
    let created = made(&harness, READER).await;
    let told = vec![(json!(false), json!(subscriber::LEFT_OUT))];
    assert_eq!(told, stated(&created), "the create");
    let uri = format!("/fhir/Subscription/{}", created["id"].as_str().expect("id"));
    let mut read = sent(&harness, READER, (Method::GET, &uri), None).await;
    assert_eq!(told, stated(&read), "the read");
    read["status"] = json!("requested");
    let written = sent(&harness, READER, (Method::PUT, &uri), Some(&read)).await;
    assert_eq!(
        told,
        stated(&written),
        "the update, once when it is written back"
    );
}

#[tokio::test]
async fn a_named_subscriber_is_told_that_its_feed_carries_pseudonyms() {
    if !e2e_enabled() {
        return;
    }
    let harness = started().await;
    let created = made(&harness, NAMED).await;
    assert_eq!(vec![(json!(true), Value::Null)], stated(&created));
}

#[tokio::test]
async fn a_named_subscriber_that_reads_another_domain_is_told_that_one_is_left_out() {
    if !e2e_enabled() {
        return;
    }
    let harness = started().await;
    sqlx::query("UPDATE pix.pseudonym_domain SET consumer_client_ids = $2 WHERE namespace = $1")
        .bind(SECOND)
        .bind(vec![NAMED])
        .execute(harness.store.pool())
        .await
        .expect("it may read the second domain too");
    let created = made(&harness, NAMED).await;
    assert_eq!(
        vec![(json!(true), json!(subscriber::OTHERS_LEFT_OUT))],
        stated(&created)
    );
}

#[tokio::test]
async fn a_client_two_domains_name_is_told_that_its_feed_carries_none() {
    if !e2e_enabled() {
        return;
    }
    let harness = started().await;
    let created = made(&harness, TWICE).await;
    assert_eq!(
        vec![(json!(false), json!(subscriber::LEFT_OUT))],
        stated(&created)
    );
}

#[tokio::test]
async fn a_client_that_reads_no_domain_is_told_the_same_with_and_without_domains() {
    if !e2e_enabled() {
        return;
    }
    let none = vec![(json!(false), json!(subscriber::NONE))];
    let harness = started().await;
    let created = made(&harness, OTHER).await;
    assert_eq!(none, stated(&created), "two domains exist");
    sqlx::query("UPDATE pix.pseudonym_domain SET retired_at = now()")
        .execute(harness.store.pool())
        .await
        .expect("both are retired");
    let created = made(&harness, OTHER).await;
    assert_eq!(none, stated(&created), "no domain is open");
}

#[tokio::test]
async fn the_operator_reads_which_domain_a_subscription_carries_and_which_not() {
    if !e2e_enabled() {
        return;
    }
    let harness = started().await;
    for client in [NAMED, READER, TWICE, OTHER] {
        made(&harness, client).await;
    }
    let listed = administered(&harness, "/operator/subscriptions").await;
    let read: Vec<Value> = listed["subscriptions"]
        .as_array()
        .expect("the subscriptions")
        .iter()
        .map(|one| {
            json!([
                one["client_id"],
                one["pseudonyms_of"],
                one["pseudonyms_left_out"]
            ])
        })
        .collect();
    assert_eq!(
        vec![
            json!([NAMED, FIRST, []]),
            json!([READER, null, [FIRST]]),
            json!([TWICE, null, [FIRST, SECOND]]),
            json!([OTHER, null, []]),
        ],
        read
    );
}

#[tokio::test]
async fn the_page_of_a_domain_names_its_readers_that_subscribe_and_get_none() {
    if !e2e_enabled() {
        return;
    }
    let harness = started().await;
    let id: uuid::Uuid =
        sqlx::query_scalar("SELECT id FROM pix.pseudonym_domain WHERE namespace = $1")
            .bind(FIRST)
            .fetch_one(harness.store.pool())
            .await
            .expect("the domain");
    let uri = format!("/operator/pseudonym-domains/{id}");
    for client in [NAMED, OTHER] {
        made(&harness, client).await;
    }
    let page = administered(&harness, &uri).await;
    assert_eq!(json!([]), page["subscribers_without"], "nobody yet");
    made(&harness, READER).await;
    let page = administered(&harness, &uri).await;
    assert_eq!(json!([READER]), page["subscribers_without"]);
}

/// The first domain as a file states it, with `name`, `readers` and `subscribers`.
fn stated_by_the_file(name: &str, readers: &[&str], subscribers: &[&str]) -> PseudonymSeed {
    let owned = |clients: &[&str]| clients.iter().map(|&client| client.to_owned()).collect();
    PseudonymSeed {
        namespace: FIRST.to_owned(),
        name: name.to_owned(),
        clients: Clients {
            consumers: Vec::new(),
            readers: owned(readers),
        },
        subscribers: owned(subscribers),
    }
}

#[tokio::test]
async fn a_file_that_differs_from_a_stored_domain_is_named_at_the_start_with_its_settings() {
    if !e2e_enabled() {
        return;
    }
    let capture = Capture::default();
    let _subscriber = tracing::subscriber::set_default(capture.subscriber());
    let harness = started().await;
    let warnings = || -> Vec<String> {
        let log = capture.text();
        log.lines()
            .filter(|line| line.contains("states other settings"))
            .map(str::to_owned)
            .collect()
    };
    let same = stated_by_the_file("Synthetic domain", &[TWICE, READER, NAMED], &[TWICE, NAMED]);
    pseudonym::seed(&harness.store, &[same])
        .await
        .expect("it is held");
    assert_eq!(Vec::<String>::new(), warnings(), "the order says nothing");
    let other = stated_by_the_file("Synthetic domain", &[NAMED, READER], &[READER]);
    pseudonym::seed(&harness.store, std::slice::from_ref(&other))
        .await
        .expect("it is held");
    let warned = warnings();
    assert_eq!(1, warned.len(), "{warned:?}");
    assert!(warned[0].contains(FIRST), "it names the domain");
    assert!(warned[0].contains("reader_client_ids, subscriber_client_ids"));
    for unsaid in ["consumer_client_ids", "name,", READER, NAMED] {
        assert!(!warned[0].contains(unsaid), "{unsaid}: {warned:?}");
    }
    let kept: Vec<String> = sqlx::query_scalar(
        "SELECT subscriber_client_ids FROM pix.pseudonym_domain WHERE namespace = $1",
    )
    .bind(FIRST)
    .fetch_one(harness.store.pool())
    .await
    .expect("the domain");
    assert_eq!(vec![NAMED, TWICE], kept, "the store's settings stay");
    sqlx::query("UPDATE pix.pseudonym_domain SET retired_at = now()")
        .execute(harness.store.pool())
        .await
        .expect("it is retired");
    pseudonym::seed(&harness.store, &[other])
        .await
        .expect("it is held");
    assert_eq!(1, warnings().len(), "a retired domain is not changed");
}

/// The warnings of `log` that name `client`.
fn warned(log: &str, client: &str) -> usize {
    log.lines()
        .filter(|line| line.contains("its feed carries none") && line.contains(client))
        .count()
}

#[tokio::test]
async fn the_log_names_each_client_and_domain_when_it_subscribes_and_at_the_start() {
    if !e2e_enabled() {
        return;
    }
    let capture = Capture::default();
    let _subscriber = tracing::subscriber::set_default(capture.subscriber());
    let harness = started().await;
    for client in [NAMED, READER, OTHER] {
        made(&harness, client).await;
    }
    let log = capture.text();
    assert_eq!(1, warned(&log, READER), "one line for the one domain");
    assert_eq!(0, warned(&log, NAMED), "it gets them");
    assert_eq!(0, warned(&log, OTHER), "it may read none");
    subscriber::warn_left_out(&harness.store)
        .await
        .expect("the start reads them");
    let log = capture.text();
    assert_eq!(2, warned(&log, READER), "once more at the start");
    assert_eq!(0, warned(&log, NAMED) + warned(&log, OTHER));
}
