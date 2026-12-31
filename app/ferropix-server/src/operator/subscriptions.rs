// SPDX-FileCopyrightText: Cadasto B.V.
// SPDX-License-Identifier: BUSL-1.1

//! The PMIR subscriptions, for the administrator who says whose one is.
//!
//! A subscription belongs to the client that made it. One made before that was
//! on record, or whose client got another id, is given to a client here; one
//! whose subscriber is gone is ended here, and the message of an erasure that waits
//! for it goes out first ([`crate::store::ending`]). Each decision takes a reason and
//! leaves its steward action and its BALP record. The answers show the names of
//! the headers and never a value, and no criteria, which may name a patient. No
//! specification governs these routes: our own design.

use std::collections::BTreeSet;

use axum::extract::Request;
use axum::response::{IntoResponse as _, Response};
use ferropix_operator_api::subscription::{self as wired, Assign, End};
use http::StatusCode;
use http::request::Parts;
use ihe_atna::balp::{Exchange, Outcome};
use sqlx::{Postgres, Transaction};
use uuid::Uuid;

use crate::audit::records::Call;
use crate::audit::records::operator::{Owning, subscription_decision, subscription_end};
use crate::operator::{Operator, OperatorError, Recorded, record_action, wire};
use crate::outcome;
use crate::problem::{self, Kind};
use crate::store::StoreError;
use crate::store::ending::{self, Ender};
use crate::store::subscriber;
use crate::store::subscription::{self, Listed, address};

/// The refusal of an id that names no live subscription.
const NONE: &str = "no subscription has this id";

/// The refusal of a decision that gives no reason.
const NO_REASON: &str = "a decision on a subscription states its reason";

/// The refusal of an assignment that names no client.
const NO_CLIENT: &str = "the client a subscription belongs to is named by its id";

/// Answers the live subscriptions.
pub async fn list(operator: &Operator) -> Response {
    match subscription::list(&operator.store).await {
        Ok(listed) => {
            let subscriptions = listed.into_iter().map(shown).collect();
            let answer = wired::Subscriptions { subscriptions };
            outcome::body(StatusCode::OK, &answer, wire::JSON)
        }
        Err(error) => wire::failed(&error.into()),
    }
}

/// `listed` as the API shows it.
fn shown(listed: Listed) -> wired::Subscription {
    wired::Subscription {
        id: listed.id.to_string(),
        client_id: listed.client,
        claimable: listed.claimable,
        endpoint: address(&listed.endpoint),
        status: listed.status,
        headers: listed.headers,
        made_at: listed.made_at,
        pseudonyms_of: listed.told.carries.map(|domain| domain.namespace),
        pseudonyms_left_out: listed
            .told
            .left_out
            .into_iter()
            .map(|domain| domain.namespace)
            .collect(),
    }
}

/// Gives the subscription the path names to the client posted.
pub async fn assign(operator: &Operator, request: Request) -> Response {
    let (parts, body) = request.into_parts();
    let (asked, _bytes) = match wire::posted::<Assign>(&parts, body).await {
        Ok(asked) => asked,
        Err(refused) => return *refused,
    };
    let (client, reason) = (asked.client_id.trim(), asked.reason.trim());
    if client.is_empty() {
        return problem::refuse(Kind::InvalidRequest, NO_CLIENT);
    }
    decided(operator, &parts, Decision::Assign(client), reason).await
}

/// Ends the subscription the path names, for the reason posted.
pub async fn end(operator: &Operator, request: Request) -> Response {
    let (parts, body) = request.into_parts();
    let (asked, _bytes) = match wire::posted::<End>(&parts, body).await {
        Ok(asked) => asked,
        Err(refused) => return *refused,
    };
    decided(operator, &parts, Decision::End, asked.reason.trim()).await
}

/// What an administrator decides on a subscription.
#[derive(Debug, Clone, Copy)]
enum Decision<'a> {
    /// It is given to the client of this id.
    Assign(&'a str),
    /// It ends.
    End,
}

/// Writes `decision` on the subscription the path names, with its steward action, its
/// `reason` and its BALP record in one transaction. The answer has a body when a message
/// of an erasure waited for a subscription that ends.
async fn decided(
    operator: &Operator,
    parts: &Parts,
    decision: Decision<'_>,
    reason: &str,
) -> Response {
    if reason.is_empty() {
        return problem::refuse(Kind::ReasonRequired, NO_REASON);
    }
    let Some(id) = wire::path_id(parts) else {
        return problem::refuse(Kind::NotFound, NONE);
    };
    let kind = match decision {
        Decision::Assign(_) => "subscription-assign",
        Decision::End => "subscription-end",
    };
    let recorded = Recorded {
        kind,
        actor: wire::actor(parts),
        reason: Some(reason.to_owned()),
        request_id: wire::request_id(parts),
        ..Recorded::default()
    };
    let call = Call::of_request(parts, &operator.endpoint);
    let written = write(operator, (id, decision, reason), &recorded, &call).await;
    let (transaction, exchange, answer) = match written {
        Ok(Some(written)) => written,
        Ok(None) => return problem::refuse(Kind::NotFound, NONE),
        Err(error) => return wire::failed(&error),
    };
    if let Err(refused) = wire::commit(operator, transaction, &[exchange]).await {
        return *refused;
    }
    tracing::info!(subscription = %id, kind, "an administrator decided whose a subscription is");
    operator.store.announced();
    if let Decision::Assign(client) = decision {
        subscriber::warn_written(&operator.store, &[client]).await;
    }
    answer.map_or_else(
        || StatusCode::NO_CONTENT.into_response(),
        |answer| outcome::body(StatusCode::OK, &answer, wire::JSON),
    )
}

/// A decision that is written and not committed: its transaction, its BALP record, and
/// whom the end of a subscription leaves to be told of an erasure.
type Written = (
    Transaction<'static, Postgres>,
    Exchange,
    Option<wired::Ended>,
);

/// Writes the `decision` on the subscription `id` for `reason` with the action `recorded`,
/// as `call` asks, and returns `None` when no live subscription has the id.
async fn write(
    operator: &Operator,
    (id, decision, reason): (Uuid, Decision<'_>, &str),
    recorded: &Recorded,
    call: &Call,
) -> Result<Option<Written>, OperatorError> {
    let begun = operator.store.pool().begin().await;
    let mut transaction = begun.map_err(StoreError::from)?;
    let (exchange, answer) = match decision {
        Decision::Assign(client) => {
            if !subscription::assign(&mut transaction, id, client).await? {
                return Ok(None);
            }
            let owning = Owning::Assigned { client, reason };
            let exchange = subscription_decision(call, id, owning, Outcome::Success);
            (exchange, None)
        }
        Decision::End => {
            let ended = ending::end(&mut transaction, id, Ender::Administrator).await?;
            let Some(ended) = ended else {
                return Ok(None);
            };
            let texts = |acts: &BTreeSet<Uuid>| acts.iter().map(Uuid::to_string).collect();
            let concerned = !(ended.telling.is_empty() && ended.untold.is_empty());
            let answer = concerned.then(|| wired::Ended {
                erasures: texts(&ended.telling),
                sent_until: ended.until.clone(),
                not_told: texts(&ended.untold),
            });
            (subscription_end(call, &ended, reason), answer)
        }
    };
    record_action(&mut *transaction, recorded).await?;
    Ok(Some((transaction, exchange, answer)))
}
