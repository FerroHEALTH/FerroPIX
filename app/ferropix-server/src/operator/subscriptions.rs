// SPDX-FileCopyrightText: Cadasto B.V.
// SPDX-License-Identifier: BUSL-1.1

//! The PMIR subscriptions, for the administrator who says whose one is.
//!
//! A subscription belongs to the client that made it. One made before that was
//! on record, or whose client got another id, is given to a client here; one
//! whose subscriber is gone is ended here. Each decision takes a reason and
//! leaves its steward action and its BALP record. The answers show the names of
//! the headers and never a value, and no criteria, which may name a patient. No
//! specification governs these routes: our own design.

use axum::extract::Request;
use axum::response::{IntoResponse as _, Response};
use ferropix_operator_api::subscription::{Assign, End, Subscription, Subscriptions};
use http::StatusCode;
use http::request::Parts;
use ihe_atna::balp::Outcome;
use uuid::Uuid;

use crate::audit::records::operator::Owning;
use crate::audit::records::{self, Call};
use crate::operator::{Operator, OperatorError, Recorded, record_action, wire};
use crate::outcome;
use crate::problem::{self, Kind};
use crate::store::StoreError;
use crate::store::subscription::{self, Ender, Listed};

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
            outcome::body(StatusCode::OK, &Subscriptions { subscriptions }, wire::JSON)
        }
        Err(error) => wire::failed(&error.into()),
    }
}

/// `listed` as the API shows it.
fn shown(listed: Listed) -> Subscription {
    Subscription {
        id: listed.id.to_string(),
        client_id: listed.client,
        claimable: listed.claimable,
        endpoint: address(&listed.endpoint),
        status: listed.status,
        headers: listed.headers,
        made_at: listed.made_at,
    }
}

/// `endpoint` without its user, its password and its query, each of which may
/// hold a credential; empty for a text that is no URL.
pub(super) fn address(endpoint: &str) -> String {
    let Ok(url) = url::Url::parse(endpoint) else {
        return String::new();
    };
    format!("{}{}", url.origin().ascii_serialization(), url.path())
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
    let decision = Owning::Assigned { client, reason };
    decided(operator, &parts, decision, ("subscription-assign", reason)).await
}

/// Ends the subscription the path names, for the reason posted.
pub async fn end(operator: &Operator, request: Request) -> Response {
    let (parts, body) = request.into_parts();
    let (asked, _bytes) = match wire::posted::<End>(&parts, body).await {
        Ok(asked) => asked,
        Err(refused) => return *refused,
    };
    let reason = asked.reason.trim();
    let decision = Owning::Ended { reason };
    decided(operator, &parts, decision, ("subscription-end", reason)).await
}

/// Writes `decision` on the subscription the path names, with the steward
/// action of `kind`, its `reason` and its BALP record in one transaction.
async fn decided(
    operator: &Operator,
    parts: &Parts,
    decision: Owning<'_>,
    (kind, reason): (&'static str, &str),
) -> Response {
    if reason.is_empty() {
        return problem::refuse(Kind::ReasonRequired, NO_REASON);
    }
    let Some(id) = wire::path_id(parts) else {
        return problem::refuse(Kind::NotFound, NONE);
    };
    let recorded = Recorded {
        kind,
        actor: wire::actor(parts),
        reason: Some(reason.to_owned()),
        request_id: wire::request_id(parts),
        ..Recorded::default()
    };
    let transaction = match write(operator, id, decision, &recorded).await {
        Ok(Some(transaction)) => transaction,
        Ok(None) => return problem::refuse(Kind::NotFound, NONE),
        Err(error) => return wire::failed(&error),
    };
    let call = Call::of_request(parts, &operator.endpoint);
    let exchange = records::operator::subscription_decision(&call, id, decision, Outcome::Success);
    if let Err(refused) = wire::commit(operator, transaction, &[exchange]).await {
        return *refused;
    }
    tracing::info!(subscription = %id, kind, "an administrator decided whose a subscription is");
    operator.store.announced();
    StatusCode::NO_CONTENT.into_response()
}

/// Writes `decision` on the subscription `id` with the action `recorded`, and
/// returns the open transaction, `None` when no live subscription has the id.
async fn write(
    operator: &Operator,
    id: Uuid,
    decision: Owning<'_>,
    recorded: &Recorded,
) -> Result<Option<sqlx::Transaction<'static, sqlx::Postgres>>, OperatorError> {
    let mut transaction = operator
        .store
        .pool()
        .begin()
        .await
        .map_err(StoreError::from)?;
    let found = match decision {
        Owning::Assigned { client, .. } | Owning::Claimed(client) => {
            subscription::assign(&mut transaction, id, client).await?
        }
        Owning::Ended { .. } => {
            subscription::delete(&mut transaction, id, Ender::Administrator).await?
        }
    };
    if !found {
        return Ok(None);
    }
    record_action(&mut *transaction, recorded).await?;
    Ok(Some(transaction))
}

#[cfg(test)]
mod tests {
    use super::address;

    #[test]
    fn an_address_shows_no_user_no_password_and_no_query() {
        assert_eq!(
            "https://lab.example.org:8443/pmir",
            address("https://user:s3cret@lab.example.org:8443/pmir?key=s3cret#s3cret")
        );
        assert_eq!("", address("no url"));
    }
}
