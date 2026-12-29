// SPDX-FileCopyrightText: Cadasto B.V.
// SPDX-License-Identifier: BUSL-1.1

//! The delivery of one ITI-93 message to its subscriber, and what the
//! subscriber's answer says of it.
//!
//! A subscriber answers with an error status, or with a `2xx` and a message
//! `Bundle` whose `MessageHeader` "reports the outcome of processing" (PMIR 1.6.0
//! §2:3.93.4.2.2), so a `200` may refuse the message too.

use fhir_types::codec::Value;
use ihe_iti::exchange::{self, Unanswered};
use ihe_iti::outcome::IssueType;
use ihe_iti::server::format::Format;
use secrecy::ExposeSecret as _;

use super::{Failure, PmirChannel, answered, post, unanswered};
use crate::config::section::profiles::consumer_of;
use crate::store::Store;
use crate::store::outbox::Claimed;

/// The most of an answer that is read, 1 MiB: it holds one `MessageHeader` with
/// its outcome.
const ANSWER_LIMIT: usize = 1 << 20;

/// The headers the row's subscription asks each message to carry (FHIR R4
/// `Subscription.channel.header`, each `name: value`), marked sensitive, as
/// one may carry the subscriber's credential; none for another channel.
async fn headers(store: &Store, row: &Claimed) -> Result<http::HeaderMap, String> {
    let Some(subscription) = row.subscription else {
        return Ok(http::HeaderMap::new());
    };
    crate::store::subscription::headers(store, subscription)
        .await
        .map_err(|_error| String::from("the subscription's headers could not be read"))?
        .fields()
        .map_err(|_no_value| String::from("a channel header is no `name: value` field"))
}

/// Delivers the row's ITI-93 message with its subscription's headers:
/// through the client of the Consumer whose prefix serves its endpoint,
/// with that Consumer's credential in place of any `Authorization` header
/// the subscription names, or with no credential under no prefix.
pub(super) async fn feed(
    store: &Store,
    channel: &PmirChannel,
    row: &Claimed,
) -> Result<(), Failure> {
    let mut headers = headers(store, row).await?;
    let destination = url::Url::parse(&row.destination)
        .map_err(|_error| String::from("the endpoint is no URL"))?;
    let Some(consumer) = consumer_of(&channel.consumers, &destination) else {
        return taken(post(&channel.client, row, headers).await?).await;
    };
    // NOTE: PMIR 1.6.0 §2:3.94.5: no credential travels in the subscription, so the Consumer's own one replaces it.
    headers.remove(http::header::AUTHORIZATION);
    let body = row.payload.expose_secret();
    let sent = consumer
        .client
        .send(&http::Method::POST, &destination, |request| {
            request
                .headers(headers.clone())
                .header(http::header::CONTENT_TYPE, row.media_type.as_str())
                .body(body.to_owned())
        })
        .await;
    let response = match sent {
        Ok(response) if refuses_credential(response.status()) => Err(format!(
            "the consumer refused the credential: {}",
            response.status()
        )),
        Ok(response) => answered(response),
        Err(ferrohealth_smart::client::outbound::SendError::Transport(error)) => {
            Err(unanswered(&error))
        }
        Err(_) => Err(String::from(
            "no credential could be obtained for the consumer",
        )),
    };
    taken(response?).await
}

/// Why the body of an answer was not read.
enum Unread {
    /// It runs past [`ANSWER_LIMIT`].
    TooLarge,
    /// It broke off.
    Broken(&'static str),
}

impl Unanswered for Unread {
    fn timeout() -> Self {
        Self::Broken("the answer timed out")
    }

    fn transport(_source: reqwest::Error) -> Self {
        Self::Broken("the answer broke off")
    }
}

/// Reads whether the subscriber of a `2xx` took the message.
///
/// An answer that broke off says nothing, so the message goes out again. One
/// without a body, or whose body names no outcome, counts as taken: the status
/// is all it says.
async fn taken(response: reqwest::Response) -> Result<(), Failure> {
    let answer = match exchange::read(response, ANSWER_LIMIT, |_status| Unread::TooLarge).await {
        Ok(answer) => answer,
        Err(Unread::Broken(why)) => return Err(Failure::Again(why.to_owned())),
        Err(Unread::TooLarge) => {
            tracing::warn!(
                limit = ANSWER_LIMIT,
                "the answer of a subscriber is too long to read; its status counts"
            );
            return Ok(());
        }
    };
    Format::of_content_type(answer.media.as_deref())
        .and_then(|format| document(format, &answer.body))
        .map_or(Ok(()), |answer| outcome(&answer))
}

/// The resource `body` holds, `None` for one that is none.
fn document(format: Format, body: &[u8]) -> Option<Value> {
    match format {
        Format::Json => serde_json::from_slice(body).ok(),
        Format::Xml => {
            let text = std::str::from_utf8(body).ok()?;
            fhir_types::xml::from_xml(&fhir_types::r4::schema::SCHEMAS, text)
                .ok()
                .map(Value::Object)
        }
        _ => None,
    }
}

/// The outcome the `MessageHeader` of `answer` reports.
fn outcome(answer: &Value) -> Result<(), Failure> {
    // NOTE: FHIR R4 response-code: `transient-error` is "wait and try again", and of
    // `fatal-error` "there is no point in re-sending without change".
    let header = member(answer, "entry")
        .and_then(Value::as_array)
        .and_then(|entries| entries.first())
        .and_then(|entry| member(entry, "resource"));
    let code = header
        .and_then(|header| member(header, "response"))
        .and_then(|response| text(response, "code"));
    let refusal = |code: &str| {
        let issues = header.map_or_default(errors);
        if issues.is_empty() {
            format!("the subscriber answered {code}")
        } else {
            format!("the subscriber answered {code}: {}", issues.join(", "))
        }
    };
    match code {
        Some(code @ "transient-error") => Err(Failure::Again(refusal(code))),
        Some(code @ "fatal-error") => Err(Failure::Refused(refusal(code))),
        _ => Ok(()),
    }
}

/// The issue types of the errors `header` contains, each once and in their order,
/// and none of its text, which may name a patient.
fn errors(header: &Value) -> Vec<String> {
    let mut types = Vec::new();
    let issues = member(header, "contained")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(|contained| member(contained, "issue").and_then(Value::as_array))
        .flatten()
        .filter(|issue| matches!(text(issue, "severity"), Some("error" | "fatal")));
    for issue in issues {
        let named = IssueType::from_code(text(issue, "code").unwrap_or_default()).to_string();
        if !types.contains(&named) {
            types.push(named);
        }
    }
    types
}

/// The member `name` of `value`.
fn member<'v>(value: &'v Value, name: &str) -> Option<&'v Value> {
    value.as_object().and_then(|object| object.get(name))
}

/// The text of the member `name` of `value`.
fn text<'v>(value: &'v Value, name: &str) -> Option<&'v str> {
    member(value, name).and_then(Value::as_str)
}

/// Whether `status` refuses the credential a request presented: `401`
/// after the renewal the client already made once (RFC 6750 §3.1), or
/// `403`.
fn refuses_credential(status: http::StatusCode) -> bool {
    status == http::StatusCode::UNAUTHORIZED || status == http::StatusCode::FORBIDDEN
}

#[cfg(test)]
mod tests {
    use ihe_iti::server::format::Format;

    use super::{Failure, document, outcome};

    /// The answer whose `MessageHeader` states `code`, with an outcome of one
    /// `error` and one `warning`.
    fn answer(code: &str) -> String {
        format!(
            r##"{{"resourceType":"Bundle","type":"message","entry":[{{"resource":{{
            "resourceType":"MessageHeader","eventUri":"urn:ihe:iti:pmir:2019:patient-feed-response",
            "source":{{"endpoint":"https://subscriber.example.org/fhir"}},
            "contained":[{{"resourceType":"OperationOutcome","id":"o","issue":[
                {{"severity":"error","code":"not-found","diagnostics":"Zandvoortje is unknown"}},
                {{"severity":"error","code":"Zandvoortje"}},
                {{"severity":"error","code":"not-found"}},
                {{"severity":"warning","code":"code-invalid"}}]}}],
            "response":{{"identifier":"m-1","code":"{code}","details":{{"reference":"#o"}}}}}}}}]}}"##
        )
    }

    /// What the JSON answer `body` says.
    fn said(body: &str) -> Result<(), Failure> {
        outcome(&document(Format::Json, body.as_bytes()).expect("a document"))
    }

    // NOTE: FHIR R4 response-code, transient-error: "wait and try again".
    #[test]
    fn a_transient_error_is_tried_again() {
        assert_eq!(
            Err(Failure::Again(String::from(
                "the subscriber answered transient-error: not-found, unrecognized"
            ))),
            said(&answer("transient-error"))
        );
    }

    // NOTE: FHIR R4 response-code, fatal-error: "There is no point in re-sending without change."
    #[test]
    fn a_fatal_error_is_a_refusal_and_none_of_its_text_is_kept() {
        assert_eq!(
            Err(Failure::Refused(String::from(
                "the subscriber answered fatal-error: not-found, unrecognized"
            ))),
            said(&answer("fatal-error"))
        );
    }

    #[test]
    fn a_fatal_error_in_xml_is_a_refusal() {
        let body = br#"<Bundle xmlns="http://hl7.org/fhir"><type value="message"/><entry><resource><MessageHeader><eventUri value="urn:ihe:iti:pmir:2019:patient-feed-response"/><source><endpoint value="https://subscriber.example.org/fhir"/></source><response><identifier value="m-1"/><code value="fatal-error"/></response></MessageHeader></resource></entry></Bundle>"#;
        assert_eq!(
            Err(Failure::Refused(String::from(
                "the subscriber answered fatal-error"
            ))),
            outcome(&document(Format::Xml, body).expect("a document"))
        );
    }

    #[test]
    fn an_ok_is_taken() {
        assert_eq!(Ok(()), said(&answer("ok")));
    }

    #[test]
    fn a_body_that_names_no_outcome_is_taken() {
        for body in [
            "{}",
            "[]",
            r#"{"resourceType":"Bundle","type":"message","entry":[]}"#,
            r#"{"status":"fatal-error"}"#,
        ] {
            assert_eq!(Ok(()), said(body), "{body}");
        }
    }

    #[test]
    fn a_body_that_is_no_document_is_none() {
        assert!(document(Format::Json, b"").is_none());
        assert!(document(Format::Xml, b"<html>").is_none());
    }
}
