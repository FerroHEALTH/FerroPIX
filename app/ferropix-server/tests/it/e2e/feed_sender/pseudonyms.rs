// SPDX-FileCopyrightText: Cadasto B.V.
// SPDX-License-Identifier: BUSL-1.1

//! The pseudonyms the ITI-93 feed carries (#1262).
//!
//! The subscription of a client named on a pseudonymisation domain gets them
//! among the patient's identifiers: with a change, when one is made, and once
//! those that exist already. Any other subscription sees neither the value nor
//! that one exists, and a client taken off the list gets no more, a message
//! that waited included. PMIR 1.6.0 says nothing of a pseudonym: our own
//! design.

#![expect(
    clippy::disallowed_types,
    reason = "the test seam: the messages are read as JSON values"
)]

use ferropix_server::config::section::pseudonym::{Clients, PseudonymSeed};
use ferropix_server::feed::load;
use ferropix_server::feed::master::MasterChange;
use ferropix_server::feed::merging;
use ferropix_server::feed::returned::{self, Asked};
use ferropix_server::feed::{Context, Feeder};
use ferropix_server::store::record::Channel;
use ferropix_server::store::{Store, pseudonym, subscription};
use ferropix_testkit::containers::e2e_enabled;
use http::{Method, StatusCode, header};
use ihe_iti::pmir::server::subscription::RequestedSubscription;
use ihe_iti::server::format::Format;
use serde_json::Value;
use wiremock::matchers::method;
use wiremock::{Mock, MockServer, ResponseTemplate};

use super::super::feeds;
use super::super::pixm::{Answer, Harness, pix_uri};
use super::super::returned::holder_with_a_record;
use super::{
    FIRST, MASTER, SECOND, context, patient, person, request, rows, sender, until, with_master,
};
use crate::auth::bearer;

/// The clinical domain's namespace.
pub(super) const NAMESPACE: &str = "urn:oid:2.999.7.1";

/// The client that mints in the clinical domain.
const BRIDGE: &str = "synthetic-bridge";

/// The client whose subscriptions carry its pseudonyms.
pub(super) const EHR: &str = "synthetic-ehr";

/// A client the domain does not name.
const OTHER: &str = "synthetic-other";

/// Starts a server that feeds, with the clinical domain, and a stub that takes
/// every message.
pub(super) async fn started() -> (Harness, MockServer) {
    let harness = Harness::start_feeding(with_master()).await;
    pseudonym::seed(
        &harness.store,
        &[PseudonymSeed {
            namespace: NAMESPACE.to_owned(),
            name: String::from("Clinical domain"),
            clients: Clients {
                consumers: vec![BRIDGE.to_owned()],
                readers: vec![EHR.to_owned()],
            },
            subscribers: vec![EHR.to_owned()],
        }],
    )
    .await
    .expect("the domain is seeded");
    let stub = MockServer::start().await;
    Mock::given(method("POST"))
        .respond_with(ResponseTemplate::new(200))
        .mount(&stub)
        .await;
    (harness, stub)
}

/// Stores a subscription to every patient of `client` at `route` of `stub`.
pub(super) async fn subscribe(store: &Store, stub: &MockServer, route: &str, client: Option<&str>) {
    let resource = request("Patient", &format!("{}{route}", stub.uri()), "requested");
    let requested = RequestedSubscription::read(Format::Json, resource.to_string().as_bytes())
        .expect("a PMIR Subscription");
    let mut connection = store.pool().acquire().await.expect("a connection");
    let named = client.unwrap_or(OTHER);
    let made = subscription::create(&mut connection, store.sealer(), &requested, named)
        .await
        .expect("stored")
        .expect("each header has its value");
    if client.is_none() {
        sqlx::query("UPDATE pix.subscription SET client_id = NULL WHERE id = $1::uuid")
            .bind(made.id)
            .execute(&mut *connection)
            .await
            .expect("it is one from before the client was on record");
    }
}

/// Lets the first load of each subscription find that nothing exists yet.
async fn nothing_yet(harness: &Harness) {
    while load::step(&harness.store).await.expect("the load reads") {}
    assert!(rows(&harness.store).await.is_empty(), "nothing is sent");
}

/// Creates both master identities.
async fn both(harness: &Harness) {
    let feeder = feeds::Fed::with(
        Feeder::new(harness.store.clone(), &harness.matching),
        &harness.store,
    );
    for (id, given) in [(FIRST, "Anna"), (SECOND, "Bea")] {
        let mut fed = patient(id, given);
        fed.identifier.clear();
        feeder
            .master(MasterChange::Create, MASTER, person(id), &fed, &context())
            .await
            .expect("created");
    }
}

/// Asks the pseudonym of the master identity `id`, which makes it.
async fn minted(harness: &Harness, id: &str) -> String {
    minted_of(harness, (MASTER, id)).await
}

/// Asks the pseudonym of the patient whose number `value` of `system` is, which makes it.
pub(super) async fn minted_of(harness: &Harness, (system, value): (&str, &str)) -> String {
    let answer = harness
        .send(
            Method::GET,
            &pix_uri(system, value, &[NAMESPACE]),
            Some(&bearer(&harness.issuer.token(BRIDGE, "system/Patient.rs"))),
            &[(header::ACCEPT, "application/fhir+json")],
            None,
        )
        .await;
    assert_eq!(StatusCode::OK, answer.status, "{}", answer.body);
    answer
        .identifiers()
        .iter()
        .find_map(|identifier| identifier.strip_prefix(&format!("{NAMESPACE}|")))
        .expect("a pseudonym")
        .to_owned()
}

/// Sends what waits until `count` rows are settled, and returns once the sender has ended, so
/// that it takes no step of a load that begins afterwards.
pub(super) async fn settled(harness: &Harness, count: usize) {
    let wake = &harness.store.feed().expect("the feed is on").wake;
    let stop = sender(&harness.store, wake, &harness.audit);
    until(&harness.store, |rows| {
        rows.len() == count && rows.iter().all(|row| row.2 || row.3)
    })
    .await;
    stop.send_replace(true);
    stop.closed().await;
}

/// Sends what waits until `count` rows are settled and each load found its end, so that none
/// goes on beside what follows.
pub(super) async fn loaded(harness: &Harness, count: usize) {
    settled(harness, count).await;
    while load::step(&harness.store).await.expect("the load goes on") {}
    settled(harness, count).await;
}

/// The bodies `stub` received on `route`, in order.
pub(super) async fn bodies(stub: &MockServer, route: &str) -> Vec<String> {
    stub.received_requests()
        .await
        .unwrap_or_default()
        .iter()
        .filter(|request| request.url.path() == route)
        .map(|request| String::from_utf8(request.body.clone()).expect("UTF-8"))
        .collect()
}

/// The pseudonyms each Patient of `body` carries, as `(patient, value, use)`.
pub(super) fn carried(body: &str) -> Vec<(String, String, Option<String>)> {
    let message: Value = serde_json::from_str(body).expect("a JSON message");
    let text = |value: &Value| value.as_str().map(str::to_owned);
    message["entry"][1]["resource"]["entry"]
        .as_array()
        .into_iter()
        .flatten()
        .flat_map(|entry| {
            let patient = &entry["resource"];
            let id = text(&patient["id"]).unwrap_or_default();
            patient["identifier"]
                .as_array()
                .into_iter()
                .flatten()
                .filter(|identifier| identifier["system"] == NAMESPACE)
                .map(move |identifier| {
                    let value = text(&identifier["value"]).unwrap_or_default();
                    (id.clone(), value, text(&identifier["use"]))
                })
                .collect::<Vec<_>>()
        })
        .collect()
}

/// `value` as the pseudonym of `id`, old or not.
pub(super) fn of(id: &str, value: &str, old: bool) -> (String, String, Option<String>) {
    (
        id.to_owned(),
        value.to_owned(),
        old.then(|| String::from("old")),
    )
}

#[tokio::test]
async fn a_new_pseudonym_is_told_to_its_subscriber_and_nobody_else_learns_of_it() {
    if !e2e_enabled() {
        return;
    }
    let (harness, stub) = started().await;
    for (route, client) in [
        ("/ehr", Some(EHR)),
        ("/other", Some(OTHER)),
        ("/none", None),
    ] {
        subscribe(&harness.store, &stub, route, client).await;
    }
    nothing_yet(&harness).await;
    both(&harness).await;
    let value = minted(&harness, FIRST).await;
    assert_eq!(value, minted(&harness, FIRST).await, "made once");
    settled(&harness, 7).await;

    let ehr = bodies(&stub, "/ehr").await;
    assert_eq!(3, ehr.len(), "two patients, then the pseudonym");
    assert!(carried(&ehr[0]).is_empty() && carried(&ehr[1]).is_empty());
    assert_eq!(vec![of(FIRST, &value, false)], carried(&ehr[2]));
    for route in ["/other", "/none"] {
        let heard = bodies(&stub, route).await;
        assert_eq!(2, heard.len(), "{route} hears of the two patients alone");
        assert!(
            heard
                .iter()
                .all(|body| !body.contains(NAMESPACE) && !body.contains(&value)),
            "{route} sees neither the domain nor the value"
        );
    }
}

/// Undoes the one merge of the store.
async fn undo(harness: &Harness) {
    let (merge, version) = {
        let mut connection = harness.store.pool().acquire().await.expect("a connection");
        let version = merging::version(&mut connection, person(FIRST))
            .await
            .expect("reads")
            .expect("a person");
        let merge: uuid::Uuid = sqlx::query_scalar("SELECT id FROM pix.merge")
            .fetch_one(&mut *connection)
            .await
            .expect("one merge");
        (merge, version)
    };
    let steward = Context {
        actor: String::from("synthetic-steward"),
        channel: Channel::Fhir,
        request_id: None,
        zone: None,
    };
    let (transaction, _change) = merging::revert(
        &harness.store,
        &merging::Undo {
            merge,
            read: version.clone(),
            reason: String::from("two patients"),
            whose: None,
        },
        &steward,
    )
    .await
    .expect("reverted");
    transaction.commit().await.expect("committed");
}

#[tokio::test]
async fn a_merged_persons_pseudonym_goes_as_old_and_an_undo_gives_each_its_own() {
    if !e2e_enabled() {
        return;
    }
    let (harness, stub) = started().await;
    both(&harness).await;
    let (first, second) = (
        minted(&harness, FIRST).await,
        minted(&harness, SECOND).await,
    );
    subscribe(&harness.store, &stub, "/ehr", Some(EHR)).await;
    settled(&harness, 1).await;
    let feeder = feeds::Fed::with(
        Feeder::new(harness.store.clone(), &harness.matching),
        &harness.store,
    );
    let duplicate = feeds::Patient::new(MASTER, SECOND, "Zandvoortje", "Bea");
    feeder
        .resolve_duplicate(&duplicate.subsumed_by(FIRST), &context())
        .await
        .expect("the Source's merge");
    undo(&harness).await;
    settled(&harness, 3).await;

    let ehr = bodies(&stub, "/ehr").await;
    let each = vec![of(FIRST, &first, false), of(SECOND, &second, false)];
    assert_eq!(each, carried(&ehr[0]), "those that existed");
    assert_eq!(
        vec![
            of(SECOND, &second, true),
            of(FIRST, &first, false),
            of(FIRST, &second, true),
        ],
        carried(&ehr[1]),
        "the merge"
    );
    assert_eq!(each, carried(&ehr[2]), "the undo");
}

#[tokio::test]
async fn a_pseudonym_given_back_is_told_as_a_new_one_is_and_its_undo_too() {
    if !e2e_enabled() {
        return;
    }
    let (harness, stub) = started().await;
    subscribe(&harness.store, &stub, "/ehr", Some(EHR)).await;
    nothing_yet(&harness).await;
    both(&harness).await;
    let value = uuid::Uuid::from_u128(0x5f0c_2a9e_0000_4000_8000_0000_0000_1280);
    let asked = Asked {
        namespace: NAMESPACE.to_owned(),
        value,
        system: MASTER.to_owned(),
        number: FIRST.to_owned(),
        reason: String::from("the index was restored"),
    };
    let (transaction, _given) = returned::give(&harness.store, &asked, &context())
        .await
        .expect("it is given back");
    transaction.commit().await.expect("committed");
    undo(&harness).await;
    settled(&harness, 4).await;

    let ehr = bodies(&stub, "/ehr").await;
    assert_eq!(
        vec![of(FIRST, &value.to_string(), false)],
        carried(&ehr[2]),
        "it is the patient's current one"
    );
    assert!(
        ehr[3].contains(FIRST) && !ehr[3].contains(&value.to_string()),
        "the undo tells of the patient without it, and of nobody else"
    );
}

#[tokio::test]
async fn a_pseudonym_taken_away_again_is_left_out_of_a_full_send() {
    if !e2e_enabled() {
        return;
    }
    let (harness, stub) = started().await;
    both(&harness).await;
    let asked = Asked {
        namespace: NAMESPACE.to_owned(),
        value: uuid::Uuid::from_u128(0x5f0c_2a9e_0000_4000_8000_0000_0000_1280),
        system: MASTER.to_owned(),
        number: FIRST.to_owned(),
        reason: String::from("the index was restored"),
    };
    let (transaction, _given) = returned::give(&harness.store, &asked, &context())
        .await
        .expect("it is given back");
    transaction.commit().await.expect("committed");
    undo(&harness).await;
    subscribe(&harness.store, &stub, "/ehr", Some(EHR)).await;
    nothing_yet(&harness).await;
}

#[tokio::test]
async fn a_full_send_tells_of_a_person_a_record_joined_after_the_undo() {
    if !e2e_enabled() {
        return;
    }
    let (harness, stub) = started().await;
    both(&harness).await;
    let value = uuid::Uuid::from_u128(0x5f0c_2a9e_0000_4000_8000_0000_0000_1280);
    let asked = Asked {
        namespace: NAMESPACE.to_owned(),
        value,
        system: MASTER.to_owned(),
        number: FIRST.to_owned(),
        reason: String::from("the index was restored"),
    };
    let (transaction, _given) = returned::give(&harness.store, &asked, &context())
        .await
        .expect("it is given back");
    transaction.commit().await.expect("committed");
    undo(&harness).await;
    let holder = holder_with_a_record(&harness).await;
    // The patient whose merge was undone has one of their own at once (#1466).
    let (ada, own): (String, String) = sqlx::query_as(
        "SELECT s.person_id::text, s.value::text FROM pix.pseudonym s
         JOIN pix.link l ON l.person_id = s.person_id AND upper_inf(l.valid)
         JOIN pix.source_record r ON r.id = l.record_id
         WHERE r.identifier_value = 'H-1'",
    )
    .fetch_one(harness.store.pool())
    .await
    .expect("one pseudonym");
    subscribe(&harness.store, &stub, "/ehr", Some(EHR)).await;
    settled(&harness, 1).await;
    let ehr = bodies(&stub, "/ehr").await;
    assert_eq!(
        vec![
            of(&holder, &value.to_string(), false),
            of(&ada, &own, false)
        ],
        carried(&ehr[0])
    );
}

#[tokio::test]
async fn a_client_taken_off_the_list_gets_no_pseudonym_that_waited() {
    if !e2e_enabled() {
        return;
    }
    let (harness, stub) = started().await;
    subscribe(&harness.store, &stub, "/ehr", Some(EHR)).await;
    nothing_yet(&harness).await;
    both(&harness).await;
    let value = minted(&harness, FIRST).await;
    let feeder = feeds::Fed::with(
        Feeder::new(harness.store.clone(), &harness.matching),
        &harness.store,
    );
    let mut again = patient(FIRST, "Annie");
    again.identifier.clear();
    feeder
        .master(
            MasterChange::Update,
            MASTER,
            person(FIRST),
            &again,
            &context(),
        )
        .await
        .expect("updated");
    let sealed: Vec<Vec<u8>> = sqlx::query_scalar("SELECT payload_sealed FROM pix.outbox")
        .fetch_all(harness.store.pool())
        .await
        .expect("the outbox reads");
    assert!(
        sealed
            .iter()
            .all(|payload| !String::from_utf8_lossy(payload).contains(&value)),
        "a pseudonym that waits is sealed"
    );
    sqlx::query("UPDATE pix.pseudonym_domain SET reader_client_ids = '{}'")
        .execute(harness.store.pool())
        .await
        .expect("the client reads no more");
    settled(&harness, 4).await;

    let ehr = bodies(&stub, "/ehr").await;
    assert_eq!(
        3,
        ehr.len(),
        "the message about the pseudonym alone is not sent"
    );
    assert!(ehr[2].contains("Annie"), "the change it waited with is");
    assert!(ehr.iter().all(|body| !body.contains(NAMESPACE)));
    assert_eq!(
        1,
        rows(&harness.store)
            .await
            .iter()
            .filter(|row| row.3)
            .count(),
        "it is settled unsent"
    );
}

/// Sends `body` to `uri` as the administrator.
async fn administered(harness: &Harness, method: Method, uri: &str, body: Value) -> Answer {
    harness
        .send(
            method,
            uri,
            Some(&harness.admin()),
            &[(header::CONTENT_TYPE, "application/json")],
            Some(body.to_string()),
        )
        .await
}

#[tokio::test]
async fn the_pseudonyms_that_exist_are_sent_once_and_again_when_asked() {
    if !e2e_enabled() {
        return;
    }
    let (harness, stub) = started().await;
    both(&harness).await;
    let value = minted(&harness, FIRST).await;
    subscribe(&harness.store, &stub, "/ehr", Some(EHR)).await;
    subscribe(&harness.store, &stub, "/other", Some(OTHER)).await;
    settled(&harness, 1).await;
    let ehr = bodies(&stub, "/ehr").await;
    assert_eq!(vec![of(FIRST, &value, false)], carried(&ehr[0]));
    assert!(
        !ehr[0].contains(SECOND),
        "a patient without one is not sent"
    );
    let made: i64 = sqlx::query_scalar("SELECT count(*) FROM pix.pseudonym")
        .fetch_one(harness.store.pool())
        .await
        .expect("the pseudonyms count");
    assert_eq!(1, made, "no message makes one");

    let domain: String = sqlx::query_scalar("SELECT id::text FROM pix.pseudonym_domain")
        .fetch_one(harness.store.pool())
        .await
        .expect("one domain");
    let uri = format!("/operator/pseudonym-domains/{domain}/send");
    let blank = administered(
        &harness,
        Method::POST,
        &uri,
        serde_json::json!({"reason": " "}),
    );
    assert!(blank.await.status.is_client_error(), "it states a reason");
    let asked = administered(
        &harness,
        Method::POST,
        &uri,
        serde_json::json!({"reason": "the record store was restored"}),
    )
    .await;
    assert_eq!(StatusCode::ACCEPTED, asked.status, "{}", asked.body);
    settled(&harness, 2).await;
    assert_eq!(2, bodies(&stub, "/ehr").await.len());
    assert_eq!(0, bodies(&stub, "/other").await.len());
}

#[tokio::test]
async fn a_subscriber_reads_the_domain_and_is_one_in_no_other() {
    if !e2e_enabled() {
        return;
    }
    let (harness, _stub) = started().await;
    let domain = |namespace: &str, readers: &[&str], subscribers: &[&str]| {
        serde_json::json!({
            "namespace": namespace, "name": "Research domain",
            "reader_client_ids": readers, "subscriber_client_ids": subscribers,
        })
    };
    let uri = "/operator/pseudonym-domains";
    for refused in [
        domain("urn:oid:2.999.7.2", &[], &[OTHER]),
        domain("urn:oid:2.999.7.2", &[EHR], &[EHR]),
    ] {
        let answer = administered(&harness, Method::POST, uri, refused).await;
        assert_eq!(StatusCode::BAD_REQUEST, answer.status, "{}", answer.body);
    }
    let taken = domain("urn:oid:2.999.7.2", &[OTHER], &[OTHER]);
    let answer = administered(&harness, Method::POST, uri, taken).await;
    assert_eq!(StatusCode::CREATED, answer.status, "{}", answer.body);
    assert_eq!(OTHER, answer.json()["subscriber_client_ids"][0]);
}
