// SPDX-FileCopyrightText: Cadasto B.V.
// SPDX-License-Identifier: BUSL-1.1

//! The recipients that did not take a message about who a person is.
//!
//! Such a message waits until its recipient takes it, and every later one of
//! that recipient waits behind it (`docs/architecture.md` §6.3). `GET
//! {base}/operator/deliveries` says who is behind, since when, with how many
//! messages and why. An administrator has the first message tried at once, or
//! passes over it with a reason when the recipient refuses that one message for
//! good. The recipient then never learns of that change, so the trail keeps who
//! decided it and why. The answers name no person. No specification governs
//! these routes: our own design.

use std::sync::Arc;

use axum::extract::Request;
use axum::response::{IntoResponse as _, Response};
use axum::routing::{MethodFilter, MethodRouter, on};
use ferropix_operator_api::delivery::{Deliveries, Delivery, Skip};
use http::{Method, StatusCode};
use uuid::Uuid;

use crate::auth::table::Route;
use crate::operator::overview::notification_channel;
use crate::operator::{Operator, OperatorError, Recorded, count, record_action, wire};
use crate::outcome;
use crate::problem::{self, Kind};
use crate::store::outbox;

/// The refusal of an id that holds no recipient back.
const NOT_WAITING: &str = "no message that a recipient did not take has this id";

/// The refusal of a skip that gives no reason.
const NO_REASON: &str = "passing over a message states its reason";

/// Returns the handler of `route` when it is one of the deliveries, under
/// `filter`.
#[must_use]
pub fn handler(
    route: &Route,
    filter: MethodFilter,
    operator: &Arc<Operator>,
) -> Option<MethodRouter> {
    let operator = Arc::clone(operator);
    let handler = match (route.method.clone(), route.path) {
        (Method::GET, "/operator/deliveries") => on(filter, move || {
            let operator = Arc::clone(&operator);
            async move { list(&operator).await }
        }),
        (Method::POST, "/operator/deliveries/{id}/retry") => on(filter, move |request: Request| {
            let operator = Arc::clone(&operator);
            async move { retry(&operator, request).await }
        }),
        (Method::POST, "/operator/deliveries/{id}/skip") => on(filter, move |request: Request| {
            let operator = Arc::clone(&operator);
            async move { skip(&operator, request).await }
        }),
        _ => return None,
    };
    Some(handler)
}

/// Answers the recipients that are behind.
pub async fn list(operator: &Operator) -> Response {
    let read = async {
        outbox::behind(operator.store.pool())
            .await?
            .into_iter()
            .map(|behind| {
                Ok(Delivery {
                    id: behind.message.to_string(),
                    channel: notification_channel(&behind.channel)?,
                    recipient: crate::outbox::recipient(&behind),
                    subscription: behind.subscription.map(|id| id.to_string()),
                    waiting: count(behind.waiting),
                    since: behind.since,
                    attempts: count(behind.attempts.into()),
                    failure: behind.failure,
                    next_attempt_at: behind.next_attempt_at,
                })
            })
            .collect::<Result<Vec<_>, OperatorError>>()
    };
    match read.await {
        Ok(behind) => outcome::body(StatusCode::OK, &Deliveries { behind }, wire::JSON),
        Err(error) => wire::failed(&error),
    }
}

/// Has the message the path names tried at once.
pub async fn retry(operator: &Operator, request: Request) -> Response {
    let (parts, _body) = request.into_parts();
    decided(operator, &parts, Decision::Retry).await
}

/// Passes over the message the path names, for the reason posted.
pub async fn skip(operator: &Operator, request: Request) -> Response {
    let (parts, body) = request.into_parts();
    let (asked, _bytes) = match wire::posted::<Skip>(&parts, body).await {
        Ok(asked) => asked,
        Err(refused) => return *refused,
    };
    let reason = asked.reason.trim();
    if reason.is_empty() {
        return problem::refuse(Kind::ReasonRequired, NO_REASON);
    }
    decided(operator, &parts, Decision::Skip(reason.to_owned())).await
}

/// What an administrator decides about a message.
enum Decision {
    /// Try it now.
    Retry,
    /// Pass over it, for the reason given.
    Skip(String),
}

/// Writes `decision` on the message the path names with its action in one
/// transaction, and wakes the sender.
async fn decided(
    operator: &Operator,
    parts: &http::request::Parts,
    decision: Decision,
) -> Response {
    let Some(id) = wire::path_id(parts) else {
        return problem::refuse(Kind::NotFound, NOT_WAITING);
    };
    match write(operator, parts, id, decision).await {
        Ok(true) => {
            operator.store.announced();
            StatusCode::NO_CONTENT.into_response()
        }
        Ok(false) => problem::refuse(Kind::NotFound, NOT_WAITING),
        Err(error) => wire::failed(&error),
    }
}

/// Writes `decision` on the message `id`, and returns whether it holds a
/// recipient back.
async fn write(
    operator: &Operator,
    parts: &http::request::Parts,
    id: Uuid,
    decision: Decision,
) -> Result<bool, OperatorError> {
    let mut transaction = operator.store.pool().begin().await?;
    let (kind, held, reason) = match decision {
        Decision::Retry => (
            "retry-delivery",
            outbox::retry_now(&mut transaction, id).await?,
            None,
        ),
        Decision::Skip(reason) => (
            "skip-delivery",
            outbox::skip(&mut transaction, id).await?,
            Some(reason),
        ),
    };
    if held {
        let recorded = Recorded {
            kind,
            actor: wire::actor(parts),
            reason,
            request_id: wire::request_id(parts),
            ..Recorded::default()
        };
        record_action(&mut *transaction, &recorded).await?;
        transaction.commit().await?;
        tracing::info!(row = %id, kind, "an operator decided on a waiting message");
    }
    Ok(held)
}
