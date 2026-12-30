// SPDX-FileCopyrightText: Cadasto B.V.
// SPDX-License-Identifier: BUSL-1.1

//! Whose a PMIR subscription is, over PostgreSQL behind `FERROPIX_E2E`.
//!
//! Its own client reads, changes and deletes it, and to any other client it is
//! not there; one with no client on record is claimed by its endpoint and its
//! headers, or given to a client by an administrator; and no header value stands
//! in the store or in an answer.
#![expect(
    clippy::disallowed_types,
    reason = "the test seam: the Subscription bodies and answers are JSON values"
)]

use ferropix_operator_api::subscription::{Subscription, Subscriptions};
use ferropix_server::store::seal::Sealer;
use ferropix_server::store::{channel_header, subscription};
use ferropix_testkit::containers::e2e_enabled;
use http::{Method, StatusCode, header};
use serde_json::{Value, json};
use uuid::Uuid;

use super::feed_sender::request;
use super::fresh_key;
use super::operator::document;
use super::pixm::{Answer, Harness, synthetic_seeds};
use crate::auth::bearer;

/// The client that makes the subscriptions.
const OWNER: &str = "synthetic-subscriber";

/// Another client with the same scope.
const OTHER: &str = "synthetic-other";

/// Where the subscriptions are sent.
const ENDPOINT: &str = "https://consumer.example.org/pmir";

/// The credential of that endpoint, invented here.
const CREDENTIAL: &str = "Bearer invented-for-this-case";

/// The FHIR JSON media type.
const FHIR_JSON: &str = "application/fhir+json";

/// Sends `body` to `uri` as the client `client`, with the subscription scope.
async fn send(
    harness: &Harness,
    client: &str,
    (method, uri): (Method, &str),
    body: Option<&Value>,
) -> Answer {
    let token = bearer(&harness.issuer.token(client, "system/Subscription.cruds"));
    let headers = [
        (header::CONTENT_TYPE, FHIR_JSON),
        (header::ACCEPT, FHIR_JSON),
    ];
    harness
        .send(
            method,
            uri,
            Some(&token),
            &headers,
            body.map(Value::to_string),
        )
        .await
}

/// Sends `body` to `uri` as an administrator.
async fn administer(harness: &Harness, method: Method, uri: &str, body: Option<Value>) -> Answer {
    harness
        .send(
            method,
            uri,
            Some(&harness.admin()),
            &[(header::CONTENT_TYPE, "application/json")],
            body.map(|body| body.to_string()),
        )
        .await
}

/// A request to `endpoint` in `status` that states `headers`, and no `header` for
/// none: FHIR JSON has no empty array (FHIR R4 json.html).
fn asking(endpoint: &str, status: &str, headers: &[&str]) -> Value {
    let mut value = request("Patient", endpoint, status);
    if !headers.is_empty() {
        value["channel"]["header"] = json!(headers);
    }
    value
}

/// The header with the credential, as its subscriber states it.
fn credential() -> String {
    format!("Authorization: {CREDENTIAL}")
}

/// Makes a subscription of [`OWNER`] with its credential, and returns its id.
async fn made(harness: &Harness) -> Uuid {
    let body = asking(ENDPOINT, "requested", &[&credential()]);
    let made = send(
        harness,
        OWNER,
        (Method::POST, "/fhir/Subscription"),
        Some(&body),
    )
    .await;
    assert_eq!(StatusCode::CREATED, made.status, "{}", made.body);
    assert_eq!(json!(["Authorization"]), made.json()["channel"]["header"]);
    assert!(!made.body.contains(CREDENTIAL), "no answer shows a value");
    Uuid::parse_str(made.json()["id"].as_str().expect("an id")).expect("a UUID")
}

/// Sets the subscription `id` back to how a release before stored it: no
/// client, and its header in the clear.
async fn aged(harness: &Harness, id: Uuid) {
    sqlx::query(
        "UPDATE pix.subscription
         SET client_id = NULL, headers_sealed = NULL, key_id = NULL,
             resource = jsonb_set(resource, '{channel,header}', $2)
         WHERE id = $1",
    )
    .bind(id)
    .bind(sqlx::types::Json(vec![credential()]))
    .execute(harness.store.pool())
    .await
    .expect("the row is an old one");
}

/// The credential the messages of `id` are sent with.
async fn sent_with(harness: &Harness, id: Uuid) -> Option<String> {
    let sealed: Option<Vec<u8>> =
        sqlx::query_scalar("SELECT headers_sealed FROM pix.subscription WHERE id = $1")
            .bind(id)
            .fetch_one(harness.store.pool())
            .await
            .expect("the row reads");
    let headers = channel_header::Headers::opened(harness.store.sealer(), id, sealed.as_deref())
        .expect("the headers open")
        .fields()
        .expect("each is a field");
    let value = headers.get(header::AUTHORIZATION)?;
    Some(value.to_str().expect("text").to_owned())
}

/// The client `id` belongs to, and whether it is live.
async fn owner(harness: &Harness, id: Uuid) -> (Option<String>, bool) {
    sqlx::query_as("SELECT client_id, deleted_at IS NULL FROM pix.subscription WHERE id = $1")
        .bind(id)
        .fetch_one(harness.store.pool())
        .await
        .expect("the row reads")
}

/// The live subscriptions as an administrator reads them.
async fn listed(harness: &Harness) -> Vec<Subscription> {
    let answer = administer(harness, Method::GET, "/operator/subscriptions", None).await;
    assert!(!answer.body.contains(CREDENTIAL), "the list shows no value");
    document::<Subscriptions>(&answer, "the subscriptions").subscriptions
}

#[tokio::test]
async fn another_client_finds_no_subscription_to_read_change_or_delete() {
    if !e2e_enabled() {
        return;
    }
    let harness = Harness::start(synthetic_seeds()).await;
    let id = made(&harness).await;
    let uri = format!("/fhir/Subscription/{id}");
    let elsewhere = asking("https://other.example.org/pmir", "requested", &[]);
    let exact = asking(ENDPOINT, "off", &[&credential()]);
    for (method, body) in [
        (Method::GET, None),
        (Method::PUT, Some(&elsewhere)),
        (Method::PUT, Some(&exact)),
        (Method::DELETE, None),
    ] {
        let answer = send(&harness, OTHER, (method.clone(), &uri), body).await;
        assert_eq!(StatusCode::NOT_FOUND, answer.status, "{method}");
        let nobody = format!("/fhir/Subscription/{}", Uuid::now_v7());
        let absent = send(&harness, OTHER, (method.clone(), &nobody), body).await;
        assert_eq!(absent.body, answer.body, "{method}: it is as one not there");
    }
    let admin = administer(&harness, Method::GET, &uri, None).await;
    assert_eq!(
        StatusCode::FORBIDDEN,
        admin.status,
        "an administrator is no subscriber"
    );
    assert_eq!((Some(OWNER.to_owned()), true), owner(&harness, id).await);
    let fed = subscription::fed(&harness.store).await.expect("reads");
    assert_eq!(ENDPOINT, fed[0].endpoint, "its messages go where they went");
}

#[tokio::test]
async fn its_client_reads_changes_and_deletes_it_and_a_name_alone_keeps_the_value() {
    if !e2e_enabled() {
        return;
    }
    let harness = Harness::start(synthetic_seeds()).await;
    let id = made(&harness).await;
    let uri = format!("/fhir/Subscription/{id}");
    let read = send(&harness, OWNER, (Method::GET, &uri), None).await;
    assert_eq!(StatusCode::OK, read.status, "{}", read.body);
    assert!(!read.body.contains(CREDENTIAL), "a read shows no value");
    let mut back = read.json();
    back["status"] = json!("off");
    let off = send(&harness, OWNER, (Method::PUT, &uri), Some(&back)).await;
    assert_eq!(StatusCode::OK, off.status, "{}", off.body);
    assert_eq!(
        Some(CREDENTIAL),
        sent_with(&harness, id).await.as_deref(),
        "what it read, written back, changes no value"
    );
    let moved = asking(
        "https://moved.example.org/pmir",
        "requested",
        &["Authorization"],
    );
    let refused = send(&harness, OWNER, (Method::PUT, &uri), Some(&moved)).await;
    assert_eq!(
        StatusCode::BAD_REQUEST,
        refused.status,
        "no value goes to an endpoint it was not written for"
    );
    let moved = asking(
        "https://moved.example.org/pmir",
        "requested",
        &["Authorization: Bearer other"],
    );
    let written = send(&harness, OWNER, (Method::PUT, &uri), Some(&moved)).await;
    assert_eq!(StatusCode::OK, written.status, "{}", written.body);
    assert_eq!(
        Some("Bearer other"),
        sent_with(&harness, id).await.as_deref()
    );
    let deleted = send(&harness, OWNER, (Method::DELETE, &uri), None).await;
    assert_eq!(StatusCode::NO_CONTENT, deleted.status, "{}", deleted.body);
    let sealed: Option<Vec<u8>> =
        sqlx::query_scalar("SELECT headers_sealed FROM pix.subscription WHERE id = $1")
            .bind(id)
            .fetch_one(harness.store.pool())
            .await
            .expect("the row reads");
    assert_eq!(None, sealed, "its headers go with it");
}

#[tokio::test]
async fn a_header_without_a_value_is_refused_when_a_subscription_is_made() {
    if !e2e_enabled() {
        return;
    }
    let harness = Harness::start(synthetic_seeds()).await;
    let body = asking(ENDPOINT, "requested", &["Authorization"]);
    let refused = send(
        &harness,
        OWNER,
        (Method::POST, "/fhir/Subscription"),
        Some(&body),
    )
    .await;
    assert_eq!(StatusCode::BAD_REQUEST, refused.status, "{}", refused.body);
    assert_eq!(Vec::<Subscription>::new(), listed(&harness).await);
}

#[tokio::test]
async fn an_old_subscription_is_sealed_at_the_start_and_claimed_by_what_it_states_alone() {
    if !e2e_enabled() {
        return;
    }
    let harness = Harness::start(synthetic_seeds()).await;
    let id = made(&harness).await;
    let uri = format!("/fhir/Subscription/{id}");
    aged(&harness, id).await;
    let sealed = channel_header::seal_plain(&harness.store).await;
    assert_eq!(1, sealed.expect("the headers are sealed"));
    let text: String = sqlx::query_scalar("SELECT s::text FROM pix.subscription s WHERE s.id = $1")
        .bind(id)
        .fetch_one(harness.store.pool())
        .await
        .expect("the row reads");
    assert!(!text.contains(CREDENTIAL), "the row holds no value");
    assert_eq!(Some(CREDENTIAL), sent_with(&harness, id).await.as_deref());
    let again = channel_header::seal_plain(&harness.store).await;
    assert_eq!(0, again.expect("nothing is left to seal"));

    let exact = asking(ENDPOINT, "requested", &[&credential()]);
    for (what, stated) in [
        (
            "a wrong value",
            asking(ENDPOINT, "requested", &["Authorization: Bearer guessed"]),
        ),
        (
            "a name alone",
            asking(ENDPOINT, "requested", &["Authorization"]),
        ),
        ("no header", asking(ENDPOINT, "requested", &[])),
        (
            "another endpoint",
            asking(
                "https://other.example.org/pmir",
                "requested",
                &[&credential()],
            ),
        ),
    ] {
        let refused = send(&harness, OTHER, (Method::PUT, &uri), Some(&stated)).await;
        assert_eq!(StatusCode::NOT_FOUND, refused.status, "{what}");
    }
    for method in [Method::GET, Method::DELETE] {
        let refused = send(&harness, OWNER, (method.clone(), &uri), None).await;
        assert_eq!(
            StatusCode::NOT_FOUND,
            refused.status,
            "{method} claims nothing"
        );
    }
    assert_eq!((None, true), owner(&harness, id).await);
    let claimed = send(&harness, OWNER, (Method::PUT, &uri), Some(&exact)).await;
    assert_eq!(StatusCode::OK, claimed.status, "{}", claimed.body);
    assert_eq!((Some(OWNER.to_owned()), true), owner(&harness, id).await);
    let late = send(&harness, OTHER, (Method::PUT, &uri), Some(&exact)).await;
    assert_eq!(StatusCode::NOT_FOUND, late.status, "it is claimed once");
    let records: Vec<String> = harness
        .audit_texts()
        .await
        .into_iter()
        .filter(|text| text.contains("subscription_client"))
        .collect();
    assert_eq!(1, records.len(), "the claim leaves its own record");
    assert!(records[0].contains(OWNER) && !records[0].contains(CREDENTIAL));
}

#[tokio::test]
async fn an_old_subscription_without_a_header_is_nobodys_until_an_administrator_gives_it() {
    if !e2e_enabled() {
        return;
    }
    let harness = Harness::start(synthetic_seeds()).await;
    let plain = asking(ENDPOINT, "requested", &[]);
    let route = (Method::POST, "/fhir/Subscription");
    let made = send(&harness, OWNER, route, Some(&plain)).await;
    let id = made.json()["id"].as_str().expect("an id").to_owned();
    let id = Uuid::parse_str(&id).expect("a UUID");
    sqlx::query("UPDATE pix.subscription SET client_id = NULL WHERE id = $1")
        .bind(id)
        .execute(harness.store.pool())
        .await
        .expect("the row is an old one");
    let uri = format!("/fhir/Subscription/{id}");
    for client in [OWNER, OTHER] {
        let refused = send(&harness, client, (Method::PUT, &uri), Some(&plain)).await;
        assert_eq!(StatusCode::NOT_FOUND, refused.status, "{client}");
    }
    let waits = &listed(&harness).await[0];
    assert_eq!(None, waits.client_id);
    assert!(
        !waits.claimable,
        "the list says that an administrator gives it"
    );
    let assign = format!("/operator/subscriptions/{id}/client");
    let named = json!({"client_id": OWNER, "reason": "the laboratory named its client"});
    let given = administer(&harness, Method::POST, &assign, Some(named)).await;
    assert_eq!(StatusCode::NO_CONTENT, given.status, "{}", given.body);
    let enabled = send(&harness, OWNER, (Method::PUT, &uri), Some(&plain)).await;
    assert_eq!(StatusCode::OK, enabled.status, "{}", enabled.body);
}

#[tokio::test]
async fn an_administrator_gives_an_old_subscription_to_a_client_and_ends_one() {
    if !e2e_enabled() {
        return;
    }
    let harness = Harness::start(synthetic_seeds()).await;
    let id = made(&harness).await;
    aged(&harness, id).await;
    channel_header::seal_plain(&harness.store)
        .await
        .expect("the headers are sealed");
    let held = listed(&harness).await;
    assert_eq!(1, held.len());
    assert_eq!(None, held[0].client_id, "it belongs to nobody yet");
    assert_eq!(vec!["Authorization"], held[0].headers);
    assert!(held[0].claimable, "its credential proves a claim");
    let assign = format!("/operator/subscriptions/{id}/client");
    let end = format!("/operator/subscriptions/{id}/end");
    let named = json!({"client_id": OWNER, "reason": "the laboratory named its client"});
    for (uri, body) in [
        (&assign, json!({"client_id": OWNER, "reason": " "})),
        (&assign, json!({"client_id": " ", "reason": "why"})),
        (&end, json!({"reason": ""})),
    ] {
        let refused = administer(&harness, Method::POST, uri, Some(body)).await;
        assert_eq!(StatusCode::BAD_REQUEST, refused.status, "{}", refused.body);
    }
    let steward = harness
        .send(
            Method::POST,
            &assign,
            Some(&harness.steward()),
            &[(header::CONTENT_TYPE, "application/json")],
            Some(named.to_string()),
        )
        .await;
    assert_eq!(StatusCode::FORBIDDEN, steward.status, "a steward does not");
    let given = administer(&harness, Method::POST, &assign, Some(named)).await;
    assert_eq!(StatusCode::NO_CONTENT, given.status, "{}", given.body);
    assert_eq!(Some(OWNER), listed(&harness).await[0].client_id.as_deref());
    let uri = format!("/fhir/Subscription/{id}");
    let read = send(&harness, OWNER, (Method::GET, &uri), None).await;
    assert_eq!(StatusCode::OK, read.status, "{}", read.body);
    let gone = json!({"reason": "the laboratory is closed"});
    let ended = administer(&harness, Method::POST, &end, Some(gone.clone())).await;
    assert_eq!(StatusCode::NO_CONTENT, ended.status, "{}", ended.body);
    assert_eq!(Vec::<Subscription>::new(), listed(&harness).await);
    let twice = administer(&harness, Method::POST, &end, Some(gone)).await;
    assert_eq!(StatusCode::NOT_FOUND, twice.status);
    let kinds: Vec<String> = sqlx::query_scalar(
        "SELECT kind FROM pix.steward_action WHERE kind LIKE 'subscription-%' ORDER BY id",
    )
    .fetch_all(harness.store.pool())
    .await
    .expect("the trail reads");
    assert_eq!(vec!["subscription-assign", "subscription-end"], kinds);
    let records = harness.audit_texts().await;
    let decided = records
        .iter()
        .filter(|text| text.contains("subscription_client"));
    assert_eq!(2, decided.count(), "each decision leaves its record");
}

#[tokio::test]
async fn a_new_key_reseals_the_headers_of_a_subscription() {
    if !e2e_enabled() {
        return;
    }
    let harness = Harness::start(synthetic_seeds()).await;
    let id = made(&harness).await;
    let new = Sealer::new(&fresh_key()).expect("a key");
    let mut connection = harness.store.pool().acquire().await.expect("a connection");
    let resealed = channel_header::reseal(&mut connection, harness.store.sealer(), &new)
        .await
        .expect("the headers are resealed");
    assert_eq!(1, resealed);
    let sealed: Vec<u8> =
        sqlx::query_scalar("SELECT headers_sealed FROM pix.subscription WHERE id = $1")
            .bind(id)
            .fetch_one(&mut *connection)
            .await
            .expect("the row reads");
    let opened = channel_header::Headers::opened(&new, id, Some(&sealed)).expect("the new key");
    assert_eq!(vec!["Authorization"], opened.names());
    assert!(channel_header::Headers::opened(harness.store.sealer(), id, Some(&sealed)).is_err());
}
