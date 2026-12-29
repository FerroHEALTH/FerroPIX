// SPDX-FileCopyrightText: Cadasto B.V.
// SPDX-License-Identifier: BUSL-1.1

//! A steward or an administrator has an erased number taken again (#1352).
//!
//! `POST {base}/operator/erased-numbers/accept` says whom the number is for now and why.
//! The number is in the body, so that it never stands in a URL. The acceptance commits with
//! its action, its audit record, which names the number, and its line in the journal of
//! erasures ([`crate::feed::erase::accept`]). No specification governs the route: our own
//! design.

use axum::extract::Request;
use axum::response::Response;
use ferropix_operator_api::erasure::{AcceptNumber, NumberAccepted, NumberFor};
use http::StatusCode;
use http::request::Parts;

use crate::audit::records::{self, Call};
use crate::feed::erase::accept::{self, Whom};
use crate::feed::erase::stated;
use crate::operator::erasures::{NO_JOURNAL, refused};
use crate::operator::merges::{context, reason};
use crate::operator::{Operator, Recorded, record_action, wire};
use crate::outcome;
use crate::problem::{self, Kind};

/// The kind of the action.
const ACCEPT: &str = "erased-number-accept";

/// The refusal of a reason that holds the number.
const NAMES_NUMBER: &str =
    "the reason holds the number, and it stays in the store: say it in words that name nobody";

impl From<NumberFor> for Whom {
    fn from(posted: NumberFor) -> Self {
        match posted {
            NumberFor::AnotherPerson => Self::Another,
            NumberFor::SamePatient => Self::Same,
        }
    }
}

/// Has the number the body names taken again.
pub async fn accept(operator: &Operator, request: Request) -> Response {
    let (parts, body) = request.into_parts();
    let (asked, _bytes) = match wire::posted::<AcceptNumber>(&parts, body).await {
        Ok(asked) => asked,
        Err(refused) => return *refused,
    };
    match accepted(operator, &parts, &asked).await {
        Ok(answer) => outcome::body(StatusCode::OK, &answer, wire::JSON),
        Err(refused) => *refused,
    }
}

/// Accepts as `asked`, with the action and the audit record in the same commit.
async fn accepted(
    operator: &Operator,
    parts: &Parts,
    asked: &AcceptNumber,
) -> Result<NumberAccepted, Box<Response>> {
    let reason = reason(&asked.reason)?;
    if stated::holds(&reason, &asked.value) {
        return Err(Box::new(problem::refuse(
            Kind::InvalidRequest,
            NAMES_NUMBER,
        )));
    }
    let store = &operator.store;
    let Some(journal) = store.journal() else {
        return Err(Box::new(problem::refuse(
            Kind::JournalUnavailable,
            NO_JOURNAL,
        )));
    };
    let whom = Whom::from(asked.taken_for);
    let number = (asked.system.as_str(), asked.value.as_str());
    let mut accepting = accept::accept(store, journal, number, whom, &context(parts))
        .await
        .map_err(|error| Box::new(refused(&error)))?;
    let line = accepting.line();
    let recorded = Recorded {
        kind: ACCEPT,
        actor: wire::actor(parts),
        reason: Some(reason.clone()),
        request_id: wire::request_id(parts),
        ..Recorded::default()
    };
    record_action(accepting.connection(), &recorded)
        .await
        .map_err(|error| Box::new(wire::failed(&error)))?;
    let call = Call::of_request(parts, &operator.endpoint);
    let details = [
        ("system", asked.system.clone()),
        ("value", asked.value.clone()),
        ("for", whom.as_str().to_owned()),
        ("line", line.to_string()),
        ("reason", reason),
    ];
    let exchange = records::operator::erased_number(&call, &details);
    let audited = operator
        .audit
        .enlist(accepting.connection(), &[exchange])
        .await;
    audited.map_err(|error| Box::new(wire::unaudited(&error)))?;
    let line_safe = accepting.commit().await;
    let line_safe = line_safe.map_err(|error| Box::new(refused(&error)))?;
    operator.audit.committed();
    tracing::info!(line, line_safe, "an erased number is taken again");
    Ok(NumberAccepted { line, line_safe })
}
