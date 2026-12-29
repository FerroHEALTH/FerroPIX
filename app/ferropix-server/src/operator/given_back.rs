// SPDX-FileCopyrightText: Cadasto B.V.
// SPDX-License-Identifier: BUSL-1.1

//! `POST {base}/operator/pseudonyms/return`: a pseudonym a restored store no
//! longer holds, given back to its patient with the steward's reason
//! ([`crate::feed::returned`]).
//!
//! A return is a `pseudonym-return` action and a BALP Create record, and the
//! answer names the person and the merge to undo. Two answers write no
//! pseudonym and still say whether it is this patient's: that they have it
//! already, and that another person does. Each is recorded as the reverse
//! resolution is, before it leaves. No specification governs
//! the route: our own design.

use axum::extract::Request;
use axum::response::Response;
use ferropix_operator_api::pseudonym::{GivenBack, Return};
use http::StatusCode;
use http::request::Parts;
use ihe_atna::balp::Outcome;
use sqlx::{Postgres, Transaction};

use crate::audit::records;
use crate::feed::returned::{self, Asked, ReturnError, Returned};
use crate::operator::merges::context;
use crate::operator::pseudonyms::{Learnt, NO_REASON, RETIRED, disclose, reasoned};
use crate::operator::{Operator, OperatorError, wire};
use crate::outcome;
use crate::problem::{self, Kind};

/// The detail of a pseudonym given back that is none.
pub const NOT_A_PSEUDONYM: &str = "a pseudonym is a version 4 UUID, as FerroPIX makes them";

/// The detail of a namespace that names no pseudonymisation domain.
pub const NO_SUCH_NAMESPACE: &str = "no pseudonymisation domain has this namespace";

/// The refusal of the pseudonym of an erased patient.
const ERASED: &str = "the pseudonym is of an erased patient, and nobody else has it";

/// The detail of an identifier no patient has.
pub const NO_PATIENT: &str = "no patient has this identifier";

/// The detail of an identifier several persons carry.
pub const SEVERAL_PERSONS: &str =
    "more than one person carries this identifier, so it does not say whose the pseudonym is";

/// The detail of a pseudonym another person has, or another domain.
pub const HELD: &str =
    "the pseudonym belongs to another person or stands in another domain, and it stays there";

/// The detail of a patient that changed while the pseudonym was given back.
pub const MOVED: &str = "the patient changed meanwhile, so nothing was given back";

/// Answers `POST {base}/operator/pseudonyms/return`.
pub async fn give_back(operator: &Operator, request: Request) -> Response {
    let (parts, body) = request.into_parts();
    let (posted, _bytes) = match wire::posted::<Return>(&parts, body).await {
        Ok(read) => read,
        Err(refused) => return *refused,
    };
    if !reasoned(&posted.reason) {
        return problem::refuse(Kind::ReasonRequired, NO_REASON);
    }
    let Some(value) = wire::uuid(&posted.pseudonym) else {
        return problem::refuse(Kind::InvalidRequest, NOT_A_PSEUDONYM);
    };
    let asked = Asked {
        namespace: posted.namespace,
        value,
        system: posted.system,
        number: posted.value,
        reason: posted.reason.trim().to_owned(),
    };
    let (transaction, given) = match returned::give(&operator.store, &asked, &context(&parts)).await
    {
        Ok(given) => given,
        Err(error) => return not_given(operator, &parts, &asked, &error).await,
    };
    if let Err(refused) = recorded(operator, &parts, &asked, (transaction, given)).await {
        return *refused;
    }
    outcome::body(
        StatusCode::OK,
        &GivenBack {
            person: given.person.uuid().to_string(),
            merge: given.merge.map(|merge| merge.to_string()),
        },
        wire::JSON,
    )
}

/// Commits what `asked` came to with its audit record: a mint's for a pseudonym
/// given back, a disclosure's for one the patient had already.
async fn recorded(
    operator: &Operator,
    parts: &Parts,
    asked: &Asked,
    (transaction, given): (Transaction<'static, Postgres>, Returned),
) -> Result<(), Box<Response>> {
    if given.merge.is_none() {
        let learnt = Learnt {
            person: given.person,
            domain: Some(given.domain),
            namespace: &asked.namespace,
            reason: &asked.reason,
        };
        disclose(operator, parts, transaction, &learnt).await?;
        return Ok(());
    }
    let exchange = records::pseudonym_minted(
        &records::Call::of_request(parts, &operator.endpoint),
        &format!("Patient/{}", given.person.uuid()),
        &asked.namespace,
        Outcome::Success,
    );
    wire::commit(operator, transaction, &[exchange]).await?;
    operator.store.announced();
    Ok(())
}

/// Answers a pseudonym that was not given back, and records that the steward
/// was told it is not this patient's when that is why.
async fn not_given(
    operator: &Operator,
    parts: &Parts,
    asked: &Asked,
    error: &ReturnError,
) -> Response {
    let (kind, detail) = match error {
        ReturnError::NotAPseudonym => (Kind::InvalidRequest, NOT_A_PSEUDONYM),
        ReturnError::NoDomain => (Kind::NotFound, NO_SUCH_NAMESPACE),
        ReturnError::Retired => (Kind::Retired, RETIRED),
        ReturnError::Erased => (Kind::PseudonymHeld, ERASED),
        ReturnError::NoPatient => (Kind::NotFound, NO_PATIENT),
        ReturnError::SeveralPatients => (Kind::SeveralPersons, SEVERAL_PERSONS),
        ReturnError::Another { person, domain } => {
            // The action names the patient asked about: naming the holder would tell whose it is.
            let learnt = Learnt {
                person: *person,
                domain: Some(*domain),
                namespace: &asked.namespace,
                reason: &asked.reason,
            };
            let transaction = match operator.store.pool().begin().await {
                Ok(transaction) => transaction,
                Err(error) => return wire::failed(&error.into()),
            };
            if let Err(refused) = disclose(operator, parts, transaction, &learnt).await {
                return *refused;
            }
            (Kind::PseudonymHeld, HELD)
        }
        ReturnError::Changed => (Kind::Stale, MOVED),
        ReturnError::Feed(error) if error.retryable() => (Kind::Stale, MOVED),
        ReturnError::Feed(error) => {
            tracing::error!(error = %ferrohealth_server::run::chain(error), "a pseudonym could not be given back");
            return wire::failed(&OperatorError::Unadmitted("pseudonym return"));
        }
    };
    problem::refuse(kind, detail)
}
