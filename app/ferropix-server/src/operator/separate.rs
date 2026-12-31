// SPDX-FileCopyrightText: Cadasto B.V.
// SPDX-License-Identifier: BUSL-1.1

//! A steward takes one record out of a person.
//!
//! `POST {base}/operator/persons/{id}/separate` gives the record a person of its
//! own, and no message joins the two again ([`crate::feed::apart`]). It carries
//! the version of the record the steward read and a reason, and writes one
//! steward action and a BALP Patient Update of each of the two persons before
//! the transaction commits. A record that is all one side of the latest merge brought
//! is taken out by the undo of that merge, so both get their pseudonym back. The answer names
//! the questions it leaves about whose a pseudonym is ([`crate::feed::belonging`]). No
//! specification governs it: our own design (PMIR 1.6.0 §2:3.93.4.1.3 leaves the undo to local
//! policy).

use axum::extract::Request;
use axum::response::Response;
use ferropix_operator_api::person::{Separate, Separated};
use http::StatusCode;
use ihe_atna::balp::Outcome;
use uuid::Uuid;

use crate::audit::records::{self, operator::StewardAction};
use crate::feed::apart::{self, SeparateError, Separation};
use crate::feed::minted_records;
use crate::operator::merges::{NOT_LATEST, context, reasoned, refused};
use crate::operator::{Operator, wire};
use crate::outcome;
use crate::problem::{self, Kind};
use crate::store::record::{PersonId, RecordId};

/// The refusal of a path that names no person.
const NO_PERSON: &str = "no person has this id";

/// The refusal of a body whose record is no id or whose version is none.
const NOT_A_RECORD: &str = "a separation names one record of the person and its version";

/// The refusal of the person's only record.
const ALONE: &str = "the person holds no other record, so there is nothing to keep apart";

/// The refusal of a master identity's own record.
const MASTER: &str = "this record is the master identity's own, which only its source moves";

/// Takes the record the body names out of the person the path names.
pub async fn answer(operator: &Operator, request: Request) -> Response {
    let stated = |posted: &Separate| posted.reason.clone();
    let (parts, person, posted, reason) = match reasoned(request, NO_PERSON, stated).await {
        Ok(asked) => asked,
        Err(refused) => return *refused,
    };
    let (Some(record), Ok(version)) = (wire::uuid(&posted.record), i32::try_from(posted.version))
    else {
        return problem::refuse(Kind::InvalidRequest, NOT_A_RECORD);
    };
    let asked = Separation {
        person: PersonId::from_uuid(person),
        record: RecordId::from_uuid(record),
        version,
        reason,
    };
    let made = apart::separate(&operator.store, &asked, &context(&parts)).await;
    let (transaction, separated) = match made {
        Ok(made) => made,
        Err(SeparateError::Alone) => return problem::refuse(Kind::InvalidRequest, ALONE),
        Err(SeparateError::Master) => return problem::refuse(Kind::InvalidRequest, MASTER),
        Err(SeparateError::NotLatest) => return problem::refuse(Kind::LaterMerge, NOT_LATEST),
        Err(SeparateError::Decide(error)) => return refused(&error),
    };
    let call = records::Call::of_request(&parts, &operator.endpoint);
    let mut exchanges = separated
        .persons
        .map(|person| {
            records::operator::steward(
                &call,
                StewardAction::Decide,
                &format!("Patient/{}", person.uuid()),
                Outcome::Success,
            )
        })
        .to_vec();
    exchanges.extend(minted_records(&call, &separated.minted));
    if let Err(refused) = wire::commit(operator, transaction, &exchanges).await {
        return *refused;
    }
    operator.store.announced();
    tracing::info!("a steward took a record out of a person");
    let answer = Separated {
        action: separated.action.to_string(),
        person: separated.person.uuid().to_string(),
        questions: separated.questions.iter().map(Uuid::to_string).collect(),
    };
    outcome::body(StatusCode::OK, &answer, wire::JSON)
}
