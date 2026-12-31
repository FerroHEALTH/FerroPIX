// SPDX-FileCopyrightText: Cadasto B.V.
// SPDX-License-Identifier: BUSL-1.1

//! The messages a steward merge and its revert queue, and the state of
//! every Patient they carry.

#![expect(
    clippy::disallowed_types,
    reason = "the test seam: the messages are read as JSON values"
)]

use ferropix_server::feed::master::MasterChange;
use ferropix_server::feed::merging::{self, MergeRequest};
use ferropix_server::feed::{Context, Feeder};
use ferropix_server::store::outbox::Wake;
use ferropix_server::store::record::Channel;
use ferropix_testkit::containers::e2e_enabled;
use serde_json::Value;
use wiremock::matchers::method;
use wiremock::{Mock, MockServer, ResponseTemplate};

use super::super::pixm::Harness;
use super::{
    FIRST, MASTER, SECOND, context, feeding, in_error, patient, person, rows, sender, subscribe,
    until, with_master,
};

#[tokio::test]
async fn a_steward_merge_and_its_revert_each_queue_one_message_per_matching_subscription() {
    if !e2e_enabled() {
        return;
    }
    let harness = Harness::start(with_master()).await;
    let wake = Wake::default();
    let store = feeding(&harness, 3, &wake);
    let feeder =
        super::super::feeds::Fed::with(Feeder::new(store.clone(), &harness.matching), &store);
    for (id, given) in [(FIRST, "Anna"), (SECOND, "Bea")] {
        let mut fed = patient(id, given);
        fed.identifier.clear();
        feeder
            .master(MasterChange::Create, MASTER, person(id), &fed, &context())
            .await
            .expect("created");
    }
    let every = subscribe(&store, "Patient", "https://subscriber.example.org/pmir").await;
    let _other = subscribe(
        &store,
        "Patient?_id=4a0c2a5e-0000-4000-8000-0000000000ff",
        "https://other.example.org/pmir",
    )
    .await;
    let version = |id: &'static str| {
        let store = store.clone();
        async move {
            let mut connection = store.pool().acquire().await.expect("a connection");
            merging::version(&mut connection, person(id))
                .await
                .expect("reads")
                .expect("a person")
        }
    };
    let request = MergeRequest {
        survivor: person(FIRST),
        survivor_version: version(FIRST).await,
        merged: person(SECOND),
        merged_version: version(SECOND).await,
        reason: String::from("one patient"),
    };
    let steward = Context {
        actor: String::from("synthetic-steward"),
        channel: Channel::Fhir,
        request_id: None,
        zone: None,
    };
    let (transaction, change) = merging::merge(&store, &request, &steward)
        .await
        .expect("merged");
    transaction.commit().await.expect("committed");
    assert_eq!(
        vec![every],
        rows(&store)
            .await
            .iter()
            .map(|row| row.0)
            .collect::<Vec<_>>(),
        "one message for the one matching subscription"
    );
    let (transaction, _reverted) = merging::revert(
        &store,
        &merging::Undo {
            merge: change.merge,
            read: version(FIRST).await,
            reason: String::from("two patients"),
            whose: None,
        },
        &steward,
    )
    .await
    .expect("reverted");
    transaction.commit().await.expect("committed");
    assert_eq!(2, rows(&store).await.len(), "and one for the revert");
}

/// The `(id, active, links)` of each Patient of each message `stub`
/// received on `route`, in order, each link as `type other`.
async fn states(stub: &MockServer, route: &str) -> Vec<Vec<(String, Option<bool>, Vec<String>)>> {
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
                    let patient = &entry["resource"];
                    let links = patient["link"]
                        .as_array()
                        .into_iter()
                        .flatten()
                        .map(|link| {
                            format!(
                                "{} {}",
                                link["type"].as_str().unwrap_or_default(),
                                link["other"]["reference"].as_str().unwrap_or_default()
                            )
                        })
                        .collect();
                    (
                        patient["id"].as_str().unwrap_or_default().to_owned(),
                        patient["active"].as_bool(),
                        links,
                    )
                })
                .collect()
        })
        .collect()
}

#[tokio::test]
async fn a_merge_and_its_revert_state_every_patients_active_and_links() {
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
    let feeder =
        super::super::feeds::Fed::with(Feeder::new(store.clone(), &harness.matching), &store);
    for (id, given) in [(FIRST, "Anna"), (SECOND, "Bea")] {
        let mut fed = patient(id, given);
        fed.identifier.clear();
        feeder
            .master(MasterChange::Create, MASTER, person(id), &fed, &context())
            .await
            .expect("created");
    }
    subscribe(&store, "Patient", &format!("{}/pmir", stub.uri())).await;
    let version = |id: &'static str| {
        let store = store.clone();
        async move {
            let mut connection = store.pool().acquire().await.expect("a connection");
            merging::version(&mut connection, person(id))
                .await
                .expect("reads")
                .expect("a person")
        }
    };
    let steward = Context {
        actor: String::from("synthetic-steward"),
        channel: Channel::Fhir,
        request_id: None,
        zone: None,
    };
    let request = MergeRequest {
        survivor: person(FIRST),
        survivor_version: version(FIRST).await,
        merged: person(SECOND),
        merged_version: version(SECOND).await,
        reason: String::from("one patient"),
    };
    let (transaction, change) = merging::merge(&store, &request, &steward)
        .await
        .expect("merged");
    transaction.commit().await.expect("committed");
    feeder
        .master(
            MasterChange::Update,
            MASTER,
            person(FIRST),
            &patient(FIRST, "Annie"),
            &context(),
        )
        .await
        .expect("the survivor updated");
    let (transaction, _reverted) = merging::revert(
        &store,
        &merging::Undo {
            merge: change.merge,
            read: version(FIRST).await,
            reason: String::from("two patients"),
            whose: None,
        },
        &steward,
    )
    .await
    .expect("reverted");
    transaction.commit().await.expect("committed");

    let _stop = sender(&store, &wake, &harness.audit);
    until(&store, |rows| {
        rows.len() == 3 && rows.iter().all(|row| row.2)
    })
    .await;
    let replaced_by = vec![format!("replaced-by Patient/{FIRST}")];
    assert_eq!(
        vec![
            vec![
                (SECOND.to_owned(), Some(false), replaced_by.clone()),
                (FIRST.to_owned(), Some(true), Vec::new()),
            ],
            vec![(FIRST.to_owned(), Some(true), Vec::new())],
            vec![
                (FIRST.to_owned(), Some(true), Vec::new()),
                (SECOND.to_owned(), Some(true), Vec::new()),
            ],
        ],
        states(&stub, "/pmir").await,
        "the merge, the survivor's update, then the revert reinstating both in one message"
    );
}

#[tokio::test]
async fn the_undo_of_a_sources_merge_tells_the_subscribers_both_persons_stand() {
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
    let feeder =
        super::super::feeds::Fed::with(Feeder::new(store.clone(), &harness.matching), &store);
    for (id, given) in [(FIRST, "Anna"), (SECOND, "Bea")] {
        let mut fed = patient(id, given);
        fed.identifier.clear();
        feeder
            .master(MasterChange::Create, MASTER, person(id), &fed, &context())
            .await
            .expect("created");
    }
    subscribe(&store, "Patient", &format!("{}/pmir", stub.uri())).await;
    let duplicate = super::super::feeds::Patient::new(MASTER, SECOND, "Zandvoortje", "Bea");
    feeder
        .resolve_duplicate(&duplicate.subsumed_by(FIRST), &context())
        .await
        .expect("the Source's merge");
    let (merge, version) = {
        let mut connection = store.pool().acquire().await.expect("a connection");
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
    let (transaction, reverted) = merging::revert(
        &store,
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
    assert_eq!(1, reverted.moved, "the number goes back");

    let _stop = sender(&store, &wake, &harness.audit);
    until(&store, |rows| {
        rows.len() == 2 && rows.iter().all(|row| row.2)
    })
    .await;
    assert_eq!(
        Some(&vec![
            (FIRST.to_owned(), Some(true), Vec::new()),
            (SECOND.to_owned(), Some(true), Vec::new()),
        ]),
        states(&stub, "/pmir").await.last(),
        "both stand, neither replaced"
    );
}

#[tokio::test]
async fn a_subscriber_away_during_a_merge_and_its_revert_ends_with_two_patients() {
    if !e2e_enabled() {
        return;
    }
    let harness = Harness::start(with_master()).await;
    let wake = Wake::default();
    let store = feeding(&harness, 1, &wake);
    let stub = MockServer::start().await;
    Mock::given(method("POST"))
        .respond_with(ResponseTemplate::new(503))
        .mount(&stub)
        .await;
    let feeder =
        super::super::feeds::Fed::with(Feeder::new(store.clone(), &harness.matching), &store);
    for (id, given) in [(FIRST, "Anna"), (SECOND, "Bea")] {
        let mut fed = patient(id, given);
        fed.identifier.clear();
        feeder
            .master(MasterChange::Create, MASTER, person(id), &fed, &context())
            .await
            .expect("created");
    }
    subscribe(&store, "Patient", &format!("{}/pmir", stub.uri())).await;
    let version = |id: &'static str| {
        let store = store.clone();
        async move {
            let mut connection = store.pool().acquire().await.expect("a connection");
            merging::version(&mut connection, person(id))
                .await
                .expect("reads")
                .expect("a person")
        }
    };
    let steward = Context {
        actor: String::from("synthetic-steward"),
        channel: Channel::Fhir,
        request_id: None,
        zone: None,
    };
    let request = MergeRequest {
        survivor: person(FIRST),
        survivor_version: version(FIRST).await,
        merged: person(SECOND),
        merged_version: version(SECOND).await,
        reason: String::from("one patient"),
    };
    let (transaction, change) = merging::merge(&store, &request, &steward)
        .await
        .expect("merged");
    transaction.commit().await.expect("committed");
    let _stop = sender(&store, &wake, &harness.audit);
    in_error(&store).await;
    let (transaction, _reverted) = merging::revert(
        &store,
        &merging::Undo {
            merge: change.merge,
            read: version(FIRST).await,
            reason: String::from("two patients"),
            whose: None,
        },
        &steward,
    )
    .await
    .expect("reverted");
    transaction.commit().await.expect("committed");
    stub.reset().await;
    Mock::given(method("POST"))
        .respond_with(ResponseTemplate::new(200))
        .mount(&stub)
        .await;
    until(&store, |rows| {
        rows.len() == 2 && rows.iter().all(|row| row.2)
    })
    .await;
    let received = states(&stub, "/pmir").await;
    let [merge, revert] = received.as_slice() else {
        panic!("the merge, then the revert: {received:?}");
    };
    assert!(
        merge
            .iter()
            .any(|(id, active, _)| id == SECOND && *active == Some(false)),
        "the merge comes first: {merge:?}"
    );
    assert!(
        [FIRST, SECOND].iter().all(|person| {
            revert.iter().any(|(id, active, links)| {
                id == person && *active == Some(true) && links.is_empty()
            })
        }),
        "the revert reinstates both: {revert:?}"
    );
}
