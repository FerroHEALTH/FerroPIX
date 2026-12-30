// SPDX-FileCopyrightText: Cadasto B.V.
// SPDX-License-Identifier: BUSL-1.1

//! What every operator route shares on the wire: the JSON answer, the
//! refusals, the posted body, the query, the caller and the audit record.
//!
//! A refusal is an RFC 9457 problem of a [`crate::problem::Kind`] with a
//! fixed detail. A body or a query that does not read is refused without
//! the parser's message, which can quote the value it stopped at (RFC 9457
//! §5). No specification governs the operator API's documents: our own
//! design.

use axum::body::Body;
use axum::extract::MatchedPath;
use axum::response::Response;
use ferrohealth_smart::resource::Access;
use http::request::Parts;
use http::{StatusCode, header};
use ihe_atna::balp::{Exchange, Outcome};
use secrecy::SecretString;
use serde::de::DeserializeOwned;

use crate::audit::records::operator::StewardAction;
use crate::audit::reserve::{Pending, UNAUDITED};
use crate::audit::{Unrecorded, records};
use crate::operator::{Operator, OperatorError};
use crate::outcome;
use crate::problem::{self, Kind};
use ferrohealth_telemetry::request_log::RequestId;

/// The media type of every document the operator API reads and writes.
pub const JSON: &str = "application/json";

/// The detail of a body that is not the route's JSON document.
pub const NOT_THE_DOCUMENT: &str = "the request body is not the JSON document this route reads";

/// The detail of a query that does not read.
pub const NOT_THE_QUERY: &str =
    "the request query names a parameter or a value this route does not read";

/// The detail of a person id that names no person.
pub const NO_SUCH_PERSON: &str = "no person has this id";

/// Returns the answer of a route the store could not serve: `503` when the
/// store could not be read, `500` otherwise, the cause logged by its chain.
#[must_use]
pub fn failed(error: &OperatorError) -> Response {
    tracing::error!(error = %ferrohealth_server::run::chain(error), "an operator request could not be answered");
    match error {
        OperatorError::Store(_) => {
            problem::refuse(Kind::StoreUnavailable, "the store could not be read")
        }
        _ => problem::blank(
            StatusCode::INTERNAL_SERVER_ERROR,
            "the request could not be answered",
        ),
    }
}

/// Returns the `503` of a request whose audit record could not be stored.
#[must_use]
pub fn unaudited(error: &Unrecorded) -> Response {
    tracing::error!(error = %ferrohealth_server::run::chain(error), "an operator answer was withheld: its audit record could not be stored");
    problem::refuse(Kind::AuditUnavailable, UNAUDITED)
}

/// Reads the JSON document `T` a request posts with the bytes it was read
/// from, or the refusal: `415` for another media type, `413` above the body
/// ceiling and `400` for a body that is not the document.
///
/// # Errors
///
/// Returns the refusal's response.
pub async fn posted<T: DeserializeOwned>(
    parts: &Parts,
    body: Body,
) -> Result<(T, Vec<u8>), Box<Response>> {
    let essence = parts
        .headers
        .get(header::CONTENT_TYPE)
        .and_then(|value| value.to_str().ok())
        .and_then(|value| value.split(';').next())
        .map(str::trim);
    if !essence.is_some_and(|essence| essence.eq_ignore_ascii_case(JSON)) {
        return Err(Box::new(problem::blank(
            StatusCode::UNSUPPORTED_MEDIA_TYPE,
            "the operator API reads a body as application/json",
        )));
    }
    let Ok(bytes) = axum::body::to_bytes(body, usize::MAX).await else {
        return Err(Box::new(problem::blank(
            StatusCode::PAYLOAD_TOO_LARGE,
            "the request body is larger than this server reads",
        )));
    };
    // NOTE: no specification governs this: our own design; serde's message
    // can quote the value it stopped at, so a refusal says only that it failed.
    serde_json::from_slice(&bytes)
        .map(|document| (document, bytes.to_vec()))
        .map_err(|_unread| Box::new(problem::refuse(Kind::InvalidRequest, NOT_THE_DOCUMENT)))
}

/// Reads the query of `parts` as `T`, or the `400` of a query that does
/// not read.
///
/// # Errors
///
/// Returns the refusal's response.
pub fn query<T: DeserializeOwned + Default>(parts: &Parts) -> Result<T, Box<Response>> {
    if parts.uri.query().is_none() {
        return Ok(T::default());
    }
    axum::extract::Query::try_from_uri(&parts.uri)
        .map(|axum::extract::Query(read)| read)
        .map_err(|_unread| Box::new(problem::refuse(Kind::InvalidRequest, NOT_THE_QUERY)))
}

/// Returns the actor a steward action records: the subject of the caller's
/// token, or the Basic user-id.
#[must_use]
pub fn actor(parts: &Parts) -> String {
    access(parts).caller().map_or_else(
        || String::from("anonymous"),
        |caller| caller.subject().to_owned(),
    )
}

/// Returns the request id the request carries.
#[must_use]
pub fn request_id(parts: &Parts) -> Option<String> {
    parts
        .extensions
        .get::<RequestId>()
        .map(RequestId::id)
        .map(str::to_owned)
}

/// Returns the access the guard left on the request.
fn access(parts: &Parts) -> Access {
    parts
        .extensions
        .get::<Access>()
        .cloned()
        .unwrap_or(Access::Open)
}

/// Stores the records of a read, `exchanges`, as one batch, the first in
/// the request's reserved place, or the records of the read refused when
/// they are late.
///
/// # Errors
///
/// Returns [`Unrecorded`] when a record cannot be written or stored.
pub async fn record(
    operator: &Operator,
    parts: &Parts,
    exchanges: Vec<Exchange>,
) -> Result<(), Unrecorded> {
    match parts.extensions.get::<Pending>() {
        Some(pending) => pending.record(&operator.audit, &exchanges).await,
        None => operator.audit.record(&exchanges).await,
    }
}

/// Inserts the records of a write, `exchanges`, into the audit outbox in its
/// `transaction` and commits both (#742), waking the forwarder.
///
/// # Errors
///
/// Returns the `503` of a record that could not be kept, the change rolled
/// back with it, and the answer of a commit the store refused.
pub async fn commit(
    operator: &Operator,
    mut transaction: sqlx::Transaction<'static, sqlx::Postgres>,
    exchanges: &[Exchange],
) -> Result<(), Box<Response>> {
    operator
        .audit
        .enlist(&mut transaction, exchanges)
        .await
        .map_err(|error| Box::new(unaudited(&error)))?;
    transaction
        .commit()
        .await
        .map_err(|error| Box::new(failed(&error.into())))?;
    operator.audit.committed();
    Ok(())
}

/// Returns the uuid `text` names, or `None` for text that names none.
#[must_use]
pub fn uuid(text: &str) -> Option<uuid::Uuid> {
    // NOTE: no specification governs this: our own design; an id that is no
    // uuid names nothing the store holds, so it is answered as not found.
    uuid::Uuid::try_parse(text).ok()
}

/// Returns the uuid the `{id}` of the matched route names in the request's
/// path, or `None` when it names none.
#[must_use]
pub fn path_id(parts: &Parts) -> Option<uuid::Uuid> {
    let template = parts.extensions.get::<MatchedPath>()?.as_str();
    let position = template.split('/').position(|segment| segment == "{id}")?;
    let path = parts.uri.path();
    if path.split('/').count() != template.split('/').count() {
        return None;
    }
    path.split('/').nth(position).and_then(uuid)
}

/// Answers the document `read` returned with the persons it shows, once each is recorded as shown.
pub async fn shown<T: serde::Serialize, P: std::fmt::Display>(
    operator: &Operator,
    parts: &Parts,
    read: Result<(T, Vec<P>), OperatorError>,
) -> Response {
    let (document, persons) = match read {
        Ok(read) => read,
        Err(error) => return failed(&error),
    };
    if let Err(refused) = record_shown(operator, parts, None, &persons).await {
        return *refused;
    }
    outcome::body(StatusCode::OK, &document, JSON)
}

/// Records a list read that showed `persons`.
///
/// It writes a `view` steward action per person, then one BALP Patient Query
/// record per person, or one Query record when it showed none, each carrying
/// the raw request with the posted `body` (BALP 1.1.4 §1:52.4.1.4,
/// §1:52.4.1.6).
///
/// # Errors
///
/// Returns the answer of a read whose actions or records could not be
/// stored.
pub async fn record_shown<T: std::fmt::Display>(
    operator: &Operator,
    parts: &Parts,
    body: Option<&[u8]>,
    persons: &[T],
) -> Result<(), Box<Response>> {
    record_views(operator, parts, persons)
        .await
        .map_err(|error| Box::new(failed(&error)))?;
    let references: Vec<String> = persons
        .iter()
        .map(|person| format!("Patient/{person}"))
        .collect();
    let call = records::Call::of_request(parts, &operator.endpoint);
    let exchanges = records::operator::steward_search(
        &call,
        &raw(operator, parts, body),
        &references,
        Outcome::Success,
    );
    record(operator, parts, exchanges)
        .await
        .map_err(|error| Box::new(unaudited(&error)))
}

/// Records a read of one document that shows each of `persons`: a `view` steward action and
/// one BALP Patient Read a person.
///
/// # Errors
///
/// Returns the answer of a read whose actions or records could not be stored.
pub async fn record_read<T: std::fmt::Display>(
    operator: &Operator,
    parts: &Parts,
    persons: &[T],
) -> Result<(), Box<Response>> {
    record_views(operator, parts, persons)
        .await
        .map_err(|error| Box::new(failed(&error)))?;
    let call = records::Call::of_request(parts, &operator.endpoint);
    let read = |person: &T| {
        let patient = format!("Patient/{person}");
        records::operator::steward(&call, StewardAction::View, &patient, Outcome::Success)
    };
    record(operator, parts, persons.iter().map(read).collect())
        .await
        .map_err(|error| Box::new(unaudited(&error)))
}

/// The raw request of a read, for its audit record: the request line under
/// the operator API's base, and the media type and the `body` it posted.
fn raw(operator: &Operator, parts: &Parts, body: Option<&[u8]>) -> SecretString {
    let base = operator.endpoint.as_str().trim_end_matches('/');
    let rest = parts
        .uri
        .path_and_query()
        .map_or("", |path| path.as_str())
        .trim_start_matches("/operator");
    let url =
        url::Url::parse(&format!("{base}{rest}")).unwrap_or_else(|_| operator.endpoint.clone());
    let body = body.map(|bytes| SecretString::from(String::from_utf8_lossy(bytes).into_owned()));
    records::raw_request(&url, body.as_ref().map(|body| (JSON, body)))
}

/// Writes one steward action of kind `view` per person of `persons` a read
/// shows, each its id, by the caller of `parts`, in one statement; an empty
/// `persons` writes none.
///
/// # Errors
///
/// Returns [`OperatorError::Unadmitted`] when a person id is no uuid, and
/// [`OperatorError::Store`] when the statement fails.
pub async fn record_views<T: std::fmt::Display>(
    operator: &Operator,
    parts: &Parts,
    persons: &[T],
) -> Result<(), OperatorError> {
    if persons.is_empty() {
        return Ok(());
    }
    let persons = persons
        .iter()
        .map(|person| uuid(&person.to_string()))
        .collect::<Option<Vec<uuid::Uuid>>>()
        .ok_or(OperatorError::Unadmitted("person id"))?;
    // NOTE: docs/architecture.md §12.1, a page that shows a person records a
    // `view` steward action, one per person as BALP 1.1.4 §1:52.4.1.6 records.
    sqlx::query(
        "WITH held AS MATERIALIZED (
             SELECT id FROM pix.person WHERE id = ANY($3) ORDER BY id FOR KEY SHARE
         )
         INSERT INTO pix.steward_action (kind, actor, person_id, request_id)
         SELECT 'view', $1, held.id, $2
         FROM (SELECT DISTINCT unnest($3::uuid[]) AS person) AS shown
         LEFT JOIN held ON held.id = shown.person",
    )
    .bind(actor(parts))
    .bind(request_id(parts))
    .bind(persons)
    .execute(operator.store.pool())
    .await?;
    Ok(())
}
