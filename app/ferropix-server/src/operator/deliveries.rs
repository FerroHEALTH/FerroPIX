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

use axum::extract::Request;
use axum::response::{IntoResponse as _, Response};
use ferropix_operator_api::delivery::{Deliveries, Delivery, Skip};
use http::StatusCode;
use ihe_atna::balp::Outcome;
use sqlx::{Postgres, Transaction};
use uuid::Uuid;

use crate::audit::records::{self, Call};
use crate::operator::overview::notification_channel;
use crate::operator::{Operator, OperatorError, Recorded, count, record_action, wire};
use crate::outcome;
use crate::problem::{self, Kind};
use crate::store::outbox::{self, Decision};

/// The refusal of an id that holds no recipient back.
const NOT_WAITING: &str = "no message that a recipient did not take has this id";

/// The refusal of a skip that gives no reason.
const NO_REASON: &str = "passing over a message states its reason";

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
    decided(operator, &parts, Decision::TryNow, None).await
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
    decided(operator, &parts, Decision::PassOver, Some(reason)).await
}

/// Writes `decision` on the message the path names, with its action, the
/// `reason` given and its BALP record in one transaction, and wakes the sender.
async fn decided(
    operator: &Operator,
    parts: &http::request::Parts,
    decision: Decision,
    reason: Option<&str>,
) -> Response {
    let Some(id) = wire::path_id(parts) else {
        return problem::refuse(Kind::NotFound, NOT_WAITING);
    };
    let recorded = Recorded {
        kind: match decision {
            Decision::TryNow => "retry-delivery",
            Decision::PassOver => "skip-delivery",
        },
        actor: wire::actor(parts),
        reason: reason.map(str::to_owned),
        request_id: wire::request_id(parts),
        ..Recorded::default()
    };
    let transaction = match write(operator, id, decision, &recorded).await {
        Ok(Some(transaction)) => transaction,
        Ok(None) => return problem::refuse(Kind::NotFound, NOT_WAITING),
        Err(error) => return wire::failed(&error),
    };
    let exchange = records::operator::delivery_decision(
        &Call::of_request(parts, &operator.endpoint),
        id,
        recorded.kind,
        reason,
        Outcome::Success,
    );
    if let Err(refused) = wire::commit(operator, transaction, &[exchange]).await {
        return *refused;
    }
    tracing::info!(row = %id, kind = recorded.kind, "an operator decided on a waiting message");
    operator.store.announced();
    StatusCode::NO_CONTENT.into_response()
}

/// Writes `decision` on the message `id` with the action `recorded`, and
/// returns the open transaction, `None` when the message holds nobody back.
async fn write(
    operator: &Operator,
    id: Uuid,
    decision: Decision,
    recorded: &Recorded,
) -> Result<Option<Transaction<'static, Postgres>>, OperatorError> {
    let mut transaction = operator.store.pool().begin().await?;
    let held = outbox::decide(&mut transaction, id, decision).await?;
    if !held {
        return Ok(None);
    }
    record_action(&mut *transaction, recorded).await?;
    Ok(Some(transaction))
}
