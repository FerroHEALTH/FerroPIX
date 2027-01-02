// SPDX-FileCopyrightText: Cadasto B.V.
// SPDX-License-Identifier: BUSL-1.1

//! ITI-93 sent over PostgreSQL 19 (#104), behind `FERROPIX_E2E`:
//! - a change to a person writes one outbox row per matching subscription
//!   in its own transaction, and none for a subscription it does not match;
//! - each subscriber receives its messages in order;
//! - a subscriber that answers `5xx` is retried, its subscription is set to
//!   `error` with the text once the attempts are spent, and it receives every
//!   message in order once it takes them again, by itself, after an enable or
//!   after an operator has it tried (#1264);
//! - a subscription past the end its subscriber stated gets no later change;
//! - no identifier or name reaches the log;
//! - a steward merge and its revert each queue one message per matching
//!   subscription;
//! - every Patient a message carries states `active` and its current links,
//!   and a revert sends both persons reinstated in one message;
//! - the deprecated Patient of a Resolve Duplicate and the deleted Patient
//!   of a delete carry the identifiers their records held.
//!
//! Every name, date and identifier is synthetic.
#![expect(
    clippy::disallowed_types,
    reason = "the test seam: the messages are read as JSON values"
)]

use ferropix_operator_api::patient::IdentifierType;

use std::time::Duration;

use ferropix_server::audit::Audit;
use ferropix_server::config::section::domain::{DomainKind, DomainSeed};
use ferropix_server::config::section::outbox::Outbox;
use ferropix_server::feed::Context;
use ferropix_server::outbox::{self, Backoff, Channels, Ends, PmirChannel};
use ferropix_server::store::Store;
use ferropix_server::store::outbox::Wake;
use ferropix_server::store::record::{Channel, PersonId};
use ferropix_server::store::subscription::{self, FeedSettings};
use fhir_types::codec::Json as _;
use fhir_types::codec::Path;
use fhir_types::r4::patient::Patient;
use ihe_iti::pmir::server::subscription::RequestedSubscription;
use ihe_iti::server::format::Format;
use serde_json::Value;
use uuid::Uuid;

use super::BSN_SYSTEM;
use super::pixm::{Harness, SOURCE, synthetic_seeds};

mod death;
mod delivery;
mod end;
mod identifiers;
mod in_question;
mod pseudonyms;
mod steward;
mod taken_out;
mod third_patient;
mod under_way;

/// The master domain: the harness's public base URL.
pub(super) const MASTER: &str = "http://localhost:8080";

/// The first master identity.
pub(super) const FIRST: &str = "4a0c2a5e-0000-4000-8000-000000000001";

/// The second master identity.
const SECOND: &str = "4a0c2a5e-0000-4000-8000-000000000002";

/// The third master identity, which a delete removes.
const THIRD: &str = "4a0c2a5e-0000-4000-8000-000000000003";

/// A synthetic BSN that passes the eleven-proof.
const BSN: &str = "111222333";

/// The family name the synthetic patients carry.
const FAMILY: &str = "Zandvoortje";

/// The seeds with the master domain, fed by [`SOURCE`].
pub(super) fn with_master() -> Vec<DomainSeed> {
    let mut seeds = synthetic_seeds();
    seeds.push(DomainSeed {
        system: MASTER.to_owned(),
        name: String::from("Master Patient Identification Domain"),
        kind: DomainKind::Master,
        identifier_type: IdentifierType::Pi,
        source_client_id: SOURCE.to_owned(),
        sensitive: false,
        time_zone: None,
    });
    seeds
}

/// The harness's store announcing changes with `max_attempts`, woken by
/// `wake`.
pub(super) fn feeding(harness: &Harness, max_attempts: u32, wake: &Wake) -> Store {
    harness.store.clone().with_feed(FeedSettings {
        registry: url::Url::parse(&format!("{MASTER}/fhir")).expect("a URL"),
        master: MASTER.to_owned(),
        max_attempts,
        wake: wake.clone(),
    })
}

/// The Source's context on the PMIR channel.
pub(super) fn context() -> Context {
    Context {
        actor: SOURCE.to_owned(),
        channel: Channel::Pmir,
        request_id: None,
        zone: None,
    }
}

/// The synthetic Patient `id`, carrying the BSN.
pub(super) fn patient(id: &str, given: &str) -> Patient {
    let value = serde_json::json!({
        "resourceType": "Patient",
        "id": id,
        "identifier": [{"system": BSN_SYSTEM, "value": BSN}],
        "name": [{"family": FAMILY, "given": [given]}],
        "gender": "female",
        "birthDate": "1970-02-03"
    });
    let document: fhir_types::codec::Value = serde_json::from_value(value).expect("a document");
    Patient::from_json(
        document.as_object().expect("an object"),
        &mut Path::root("Patient"),
    )
    .expect("a Patient")
}

/// The person `id` names.
pub(super) fn person(id: &str) -> PersonId {
    PersonId::from_uuid(Uuid::parse_str(id).expect("a UUID"))
}

/// The client the subscriptions belong to.
pub(super) const SUBSCRIBER: &str = "synthetic-subscriber";

/// Stores an active subscription with `criteria` delivering to `endpoint`.
pub(super) async fn subscribe(store: &Store, criteria: &str, endpoint: &str) -> Uuid {
    let resource = request(criteria, endpoint, "requested");
    let requested = RequestedSubscription::read(Format::Json, resource.to_string().as_bytes())
        .expect("a PMIR Subscription");
    let created = subscription::create(
        &mut store.pool().acquire().await.expect("a connection"),
        store.sealer(),
        &requested,
        SUBSCRIBER,
    )
    .await
    .expect("stored")
    .expect("each header has its value");
    Uuid::parse_str(created.id.as_deref().expect("an id")).expect("a UUID")
}

/// The vendored PMIR Subscription request with `criteria`, `endpoint` and
/// `status`.
pub(super) fn request(criteria: &str, endpoint: &str, status: &str) -> Value {
    let file = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../docs/specs/ihe-pmir/package/example/Subscription-ex-subscription-request.json"
    );
    let mut value: Value =
        serde_json::from_str(&std::fs::read_to_string(file).expect("the example reads"))
            .expect("JSON");
    value["criteria"] = Value::String(criteria.to_owned());
    value["channel"]["endpoint"] = Value::String(endpoint.to_owned());
    value["status"] = Value::String(status.to_owned());
    value
}

/// The outbox's PMIR rows as `(subscription, created_at, delivered,
/// abandoned)`, oldest first.
pub(super) async fn rows(store: &Store) -> Vec<(Uuid, String, bool, bool)> {
    sqlx::query_as(
        "SELECT subscription_id, created_at::text, delivered_at IS NOT NULL,
                abandoned_at IS NOT NULL
         FROM pix.outbox WHERE channel = 'pmir' ORDER BY created_at, id",
    )
    .fetch_all(store.pool())
    .await
    .expect("the outbox reads")
}

/// Waits until a subscription is in `error`.
pub(super) async fn in_error(store: &Store) {
    for _ in 0..400 {
        let found: bool = sqlx::query_scalar(
            "SELECT EXISTS (SELECT 1 FROM pix.subscription WHERE status = 'error')",
        )
        .fetch_one(store.pool())
        .await
        .expect("the subscriptions read");
        if found {
            return;
        }
        tokio::time::sleep(Duration::from_millis(25)).await;
    }
    panic!("no subscription is in error: {:?}", rows(store).await);
}

/// Starts the sender over `store` delivering ITI-93 with short waits.
pub(super) fn sender(
    store: &Store,
    wake: &Wake,
    audit: &Audit,
) -> tokio::sync::watch::Sender<bool> {
    let channels = Channels {
        xcpd: None,
        pmir: Some(PmirChannel {
            client: reqwest::Client::new(),
            consumers: Vec::new().into(),
            backoff: Backoff {
                initial: Duration::from_millis(20),
                max: Duration::from_millis(40),
            },
        }),
        hl7v2: None,
        ends: Some(Ends {
            audit: audit.clone(),
            registry: url::Url::parse(MASTER).expect("a URL"),
        }),
    };
    let (stop, stopped) = tokio::sync::watch::channel(false);
    let retention = Outbox::default().resolve().expect("the default retention");
    let _sender = outbox::start(store.clone(), channels, retention, wake.clone(), stopped);
    stop
}

/// Waits until `done` holds of the PMIR rows.
pub(super) async fn until(store: &Store, done: impl Fn(&[(Uuid, String, bool, bool)]) -> bool) {
    for _ in 0..400 {
        if done(&rows(store).await) {
            return;
        }
        tokio::time::sleep(Duration::from_millis(25)).await;
    }
    panic!("the outbox did not settle: {:?}", rows(store).await);
}
