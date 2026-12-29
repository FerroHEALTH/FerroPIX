// SPDX-FileCopyrightText: Cadasto B.V.
// SPDX-License-Identifier: BUSL-1.1

//! A subscription that stops while its message is with the sender already (#1363): the
//! sender takes a batch at once and sends it one by one, and what is not sent yet is not
//! sent any more (PMIR 1.6.0 §2:3.94.4.4 and §2:3.94.4.5). No case looks at a clock.

use std::sync::Arc;

use axum::Router;
use axum::extract::Path;
use axum::routing::post;
use ferropix_server::feed::Feeder;
use ferropix_server::feed::master::MasterChange;
use ferropix_server::store::Store;
use ferropix_server::store::outbox::Wake;
use ferropix_server::store::subscription::{self, Ender};
use ferropix_testkit::containers::e2e_enabled;
use http::StatusCode;
use tokio::sync::{Notify, mpsc};
use uuid::Uuid;

use super::super::pixm::Harness;
use super::{FIRST, MASTER, context, feeding, patient, person, sender, subscribe, with_master};

/// Subscribers that say who is sent a message, and answer the first when they are let go.
struct Subscribers {
    /// The names of those a message came to, in their order.
    sent: mpsc::UnboundedReceiver<String>,
    /// What lets the first answer go.
    go: Arc<Notify>,
    /// The address they listen at.
    base: String,
}

impl Subscribers {
    async fn start() -> Self {
        let (said, sent) = mpsc::unbounded_channel();
        let go = Arc::new(Notify::new());
        let let_go = Arc::clone(&go);
        let app = Router::new().route(
            "/{name}",
            post(move |Path(name): Path<String>| {
                let (said, let_go) = (said.clone(), Arc::clone(&let_go));
                async move {
                    let first = name == "0";
                    said.send(name).expect("the case listens");
                    if first {
                        let_go.notified().await;
                    }
                    StatusCode::OK
                }
            }),
        );
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
            .await
            .expect("a loopback port");
        let base = format!("http://{}", listener.local_addr().expect("the address"));
        tokio::spawn(async move { axum::serve(listener, app).await });
        Self { sent, go, base }
    }
}

/// Has the sender take a message for each of three subscribers, stops the subscription of
/// the second by `stop` while the first has not answered, and returns who was sent one.
async fn sent_after(stop: impl AsyncFnOnce(&Store, Uuid)) -> Vec<String> {
    let harness = Harness::start(with_master()).await;
    let wake = Wake::default();
    let store = feeding(&harness, 3, &wake);
    let mut subscribers = Subscribers::start().await;
    for _ in 0..3 {
        subscribe(&store, "Patient", "http://127.0.0.1:9/unnamed").await;
    }
    super::super::feeds::Fed::with(Feeder::new(store.clone(), &harness.matching), &store)
        .master(
            MasterChange::Create,
            MASTER,
            person(FIRST),
            &patient(FIRST, "Anna"),
            &context(),
        )
        .await
        .expect("created");
    let order: Vec<Uuid> = sqlx::query_scalar("SELECT subscription_id FROM pix.outbox ORDER BY id")
        .fetch_all(store.pool())
        .await
        .expect("the outbox reads");
    assert_eq!(3, order.len(), "each has its message");
    for (at, subscription) in order.iter().enumerate() {
        sqlx::query("UPDATE pix.outbox SET destination = $2 WHERE subscription_id = $1")
            .bind(subscription)
            .bind(format!("{}/{at}", subscribers.base))
            .execute(store.pool())
            .await
            .expect("it goes there");
    }
    let _stop = sender(&store, &wake);
    let mut names = vec![subscribers.sent.recv().await.expect("the first is sent")];
    stop(&store, order[1]).await;
    subscribers.go.notify_one();
    while names.last().is_some_and(|name| name != "2") {
        names.push(subscribers.sent.recv().await.expect("the last is sent"));
    }
    names
}

#[tokio::test]
async fn a_message_under_way_is_not_sent_once_its_subscription_ended() {
    if !e2e_enabled() {
        return;
    }
    let sent = sent_after(async |store, id| {
        let mut connection = store.pool().acquire().await.expect("a connection");
        subscription::delete(&mut connection, id, Ender::Administrator)
            .await
            .expect("it ends");
    })
    .await;
    assert_eq!(vec!["0", "2"], sent, "the ended one is sent nothing");
}

#[tokio::test]
async fn a_message_under_way_is_not_sent_once_its_subscription_is_off() {
    if !e2e_enabled() {
        return;
    }
    let sent = sent_after(async |store, id| {
        sqlx::query("UPDATE pix.subscription SET status = 'off' WHERE id = $1")
            .bind(id)
            .execute(store.pool())
            .await
            .expect("the subscriber disables it");
    })
    .await;
    assert_eq!(vec!["0", "2"], sent, "the disabled one is sent nothing");
}
