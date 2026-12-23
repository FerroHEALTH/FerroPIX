// SPDX-FileCopyrightText: Cadasto B.V.
// SPDX-License-Identifier: BUSL-1.1

//! `GET {base}/operator/sources` and `GET {base}/operator/sources/{id}`: the
//! systems allowed to feed records.
//!
//! A source is a FHIR client a `[[trust.issuer]]` lists in its `clients` or
//! an `[[hl7v2.senders]]` entry, so its admission is configuration and is
//! read from the file, never kept twice: FerroPIX keeps no configuration
//! store (FerroUI 0.3.7 `design/COMPONENTS.md` rule 13, file mode), and a
//! source is added or retired in the file. A Basic user is a person's
//! credential, never a source's. The domains a source feeds are read from the
//! domains (one Source per domain, PIXm 3.1.0 §2:3.104.4.1.3), its FHIR
//! activity from the steward actions its feeds recorded and its HL7 v2
//! activity from the receipts of its messages, each row a time, a channel,
//! an action, an outcome and the person it moved, never a value. A sender's
//! lag is the time from its last message's MSH-7 to its receipt, and its
//! day is read hour by hour from midnight UTC. No specification governs the
//! API: our own design.

use crate::outcome::body;
use http::StatusCode;
use std::collections::BTreeMap;

use axum::extract::{MatchedPath, Request};
use axum::response::Response;
use ferropix_operator_api::configuration::Setting;
use ferropix_operator_api::patient::Channel;
use ferropix_operator_api::source::{
    Admission, EventCount, Health, HourMessages, MESSAGES, Message, Source, SourcePage, Sources,
    Today, USUAL_DAYS,
};
use sqlx::PgConnection;

use crate::config::section::hl7v2::Sender;
use crate::operator::configuration::origin_of;
use crate::operator::{Operator, OperatorError, count, snapshot, wire};
use crate::problem::{self, Kind};

/// The detail of an id that names no source.
pub const NO_SUCH_SOURCE: &str = "no source has this id";

/// The steward action kinds a FHIR feed records.
pub const FEED_KINDS: [&str; 3] = ["feed", "resolve-duplicate", "remove"];

/// Answers every source.
pub async fn list(operator: &Operator) -> Response {
    let read = async {
        let mut snapshot = snapshot(&operator.store).await?;
        let sources = read_all(operator, &mut snapshot).await?;
        snapshot.commit().await?;
        Ok::<_, OperatorError>(sources)
    };
    match read.await {
        Ok(sources) => body(
            StatusCode::OK,
            &Sources {
                sources,
                file: crate::operator::configuration::file_name(&operator.configured.provenance),
            },
            wire::JSON,
        ),
        Err(error) => wire::failed(&error),
    }
}

/// Answers one source with its day, its admission and its last messages.
pub async fn one(operator: &Operator, request: Request) -> Response {
    let (parts, _body) = request.into_parts();
    let Some(id) = source_id(&parts) else {
        return problem::refuse(Kind::NotFound, NO_SUCH_SOURCE);
    };
    match page(operator, &id).await {
        Ok(Some(page)) => body(StatusCode::OK, &page, wire::JSON),
        Ok(None) => problem::refuse(Kind::NotFound, NO_SUCH_SOURCE),
        Err(error) => wire::failed(&error),
    }
}

/// Reads the page of the source `id`, `None` when no source has it.
async fn page(operator: &Operator, id: &str) -> Result<Option<SourcePage>, OperatorError> {
    let mut snapshot = snapshot(&operator.store).await?;
    let sources = read_all(operator, &mut snapshot).await?;
    let Some(source) = sources.into_iter().find(|source| source.id == id) else {
        return Ok(None);
    };
    let today = today(&source, &mut snapshot).await?;
    let messages = messages(&source, &mut snapshot).await?;
    snapshot.commit().await?;
    let admission = admission(operator, &source);
    Ok(Some(SourcePage {
        source,
        today,
        admission,
        messages,
    }))
}
/// Returns the `{id}` of the route, read from the path by its template.
fn source_id(parts: &http::request::Parts) -> Option<String> {
    let template = parts.extensions.get::<MatchedPath>()?.as_str();
    let position = template.split('/').position(|segment| segment == "{id}")?;
    let path = parts.uri.path();
    if path.split('/').count() != template.split('/').count() {
        return None;
    }
    let id = path.split('/').nth(position)?;
    let decoded = url::form_urlencoded::parse(format!("id={id}").as_bytes())
        .next()
        .map(|(_, value)| value.into_owned())?;
    (!decoded.is_empty()).then_some(decoded)
}

/// Returns the id of the HL7 v2 `sender`: its facility and application
/// joined by `.`.
#[must_use]
pub fn sender_id(sender: &Sender) -> String {
    format!("{}.{}", sender.facility, sender.application)
}

/// Returns the name the face records `sender`'s messages under: its
/// facility and application joined by `|` (ITI TF-2 §3.8.5.1.2).
#[must_use]
pub fn sender_name(sender: &Sender) -> String {
    format!("{}|{}", sender.facility, sender.application)
}

/// Returns every source the configuration admits, by id, with no activity.
#[must_use]
pub fn admitted(operator: &Operator) -> BTreeMap<String, Source> {
    let domains = operator.sources.domains();
    let fed_by = |client: &str| -> Vec<String> {
        domains
            .iter()
            .filter(|(_, source)| source.as_str() == client)
            .map(|(system, _)| system.clone())
            .collect()
    };
    let mut sources: BTreeMap<String, Source> = BTreeMap::new();
    for (issuer, clients) in operator.sources.clients() {
        for client in clients {
            sources.entry(client.clone()).or_insert_with(|| Source {
                id: client.clone(),
                name: client.clone(),
                channel: Channel::Fhir,
                admission: Admission::IdentityProvider {
                    issuer: issuer.clone(),
                },
                domains: fed_by(client),
                last_activity: None,
                messages_today: 0,
                rejected_today: None,
                lag_seconds: None,
                health: Health::NoMessages,
            });
        }
    }
    for sender in &operator.configured.senders {
        let id = sender_id(sender);
        sources.entry(id.clone()).or_insert_with(|| Source {
            id,
            name: sender_name(sender),
            channel: Channel::V2,
            admission: Admission::RegisteredSender {
                application: sender.application.clone(),
                facility: sender.facility.clone(),
            },
            domains: sender.feeds().map(str::to_owned).into_iter().collect(),
            last_activity: None,
            messages_today: 0,
            rejected_today: Some(0),
            lag_seconds: None,
            health: Health::NoMessages,
        });
    }
    sources
}

/// What [`read_all`] reads of each source: its name, its last message, its
/// messages today and, for an HL7 v2 sender, those refused.
type Activity = (String, Option<String>, i64, Option<i64>);

/// Reads every source, ordered by id, with its activity and its health.
///
/// # Errors
///
/// Returns [`OperatorError`] when the store cannot be read.
pub async fn read_all(
    operator: &Operator,
    connection: &mut PgConnection,
) -> Result<Vec<Source>, OperatorError> {
    let mut sources = admitted(operator);
    let names = |channel: Channel| -> Vec<String> {
        sources
            .values()
            .filter(|source| source.channel == channel)
            .map(|source| source.name.clone())
            .collect()
    };
    let (clients, senders) = (names(Channel::Fhir), names(Channel::V2));
    let fhir: Vec<Activity> = sqlx::query_as(
        "SELECT actor, to_char(max(at) AT TIME ZONE 'UTC', 'YYYY-MM-DD\"T\"HH24:MI:SS\"Z\"'),
                count(*) FILTER (WHERE at >= date_trunc('day', now() AT TIME ZONE 'UTC') AT TIME ZONE 'UTC'), NULL::bigint
         FROM pix.steward_action WHERE kind = ANY($1) AND actor = ANY($2) GROUP BY actor",
        )
    .bind(FEED_KINDS.as_slice())
    .bind(&clients)
    .fetch_all(&mut *connection)
    .await?;
    let v2: Vec<Activity> = sqlx::query_as(
        "SELECT s,
                (SELECT to_char(max(received_at) AT TIME ZONE 'UTC', 'YYYY-MM-DD\"T\"HH24:MI:SS\"Z\"')
                 FROM pix.v2_receipt WHERE sending_facility = s),
                (SELECT count(*) FROM pix.v2_receipt
                 WHERE sending_facility = s AND received_at >= date_trunc('day', now() AT TIME ZONE 'UTC') AT TIME ZONE 'UTC'),
                (SELECT count(*) FROM pix.v2_receipt
                 WHERE sending_facility = s AND received_at >= date_trunc('day', now() AT TIME ZONE 'UTC') AT TIME ZONE 'UTC'
                   AND ack_code IN ('AE', 'AR', 'CE', 'CR'))
         FROM unnest($1::text[]) AS s",
        )
    .bind(&senders)
    .fetch_all(&mut *connection)
    .await?;
    let lags = lags(&mut *connection, &senders).await?;
    let days = days_sent(&mut *connection, &clients, &senders).await?;
    let read: BTreeMap<(bool, String), Activity> = fhir
        .into_iter()
        .map(|row| ((false, row.0.clone()), row))
        .chain(v2.into_iter().map(|row| ((true, row.0.clone()), row)))
        .collect();
    for source in sources.values_mut() {
        let v2 = source.channel == Channel::V2;
        let key = (v2, source.name.clone());
        if let Some((_, last, today, rejected)) = read.get(&key) {
            source.last_activity.clone_from(last);
            source.messages_today = count(*today);
            source.rejected_today = rejected.map(count);
        }
        if v2 {
            source.lag_seconds = lags.get(&source.name).copied();
        }
        source.health = Health::of(
            days.get(&key).map_or(&[], Vec::as_slice),
            source.lag_seconds,
        );
    }
    Ok(sources.into_values().collect())
}

/// The days each source sent on, by whether it is an HL7 v2 sender and its
/// name, as [`is_quiet`] reads them.
///
/// [`is_quiet`]: ferropix_operator_api::source::is_quiet
pub type DaysSent = BTreeMap<(bool, String), Vec<u32>>;

/// Reads the [`DaysSent`] of the FHIR clients `clients` and the HL7 v2
/// senders `senders`, a source that sent on none left out.
///
/// The days are those of twice [`USUAL_DAYS`], which hold every receipt kept.
/// A client that sent on fewer than two of them has all its days read.
///
/// # Errors
///
/// Returns [`OperatorError`] when the store cannot be read.
pub async fn days_sent(
    connection: &mut PgConnection,
    clients: &[String],
    senders: &[String],
) -> Result<DaysSent, OperatorError> {
    let window = i32::try_from(USUAL_DAYS.saturating_mul(2))
        .map_err(|_overflow| OperatorError::Unadmitted("day count"))?;
    let mut days = days_since(connection, clients, senders, Some(window)).await?;
    let rare: Vec<String> = clients
        .iter()
        .filter(|client| {
            days.get(&(false, (*client).clone()))
                .is_none_or(|ages| ages.len() < 2)
        })
        .cloned()
        .collect();
    if !rare.is_empty() {
        days.extend(days_since(connection, &rare, &[], None).await?);
    }
    Ok(days)
}

/// Reads the [`DaysSent`] of `clients` and `senders` in the last `window`
/// days, or in all the store holds.
async fn days_since(
    connection: &mut PgConnection,
    clients: &[String],
    senders: &[String],
    window: Option<i32>,
) -> Result<DaysSent, OperatorError> {
    let rows: Vec<(bool, String, i32)> = sqlx::query_as(
        "WITH read AS (
             SELECT (now() AT TIME ZONE 'UTC')::date AS today,
                    COALESCE(((now() AT TIME ZONE 'UTC')::date - $4::integer)::timestamp
                             AT TIME ZONE 'UTC', '-infinity') AS since)
         SELECT false, a.actor, read.today - (a.at AT TIME ZONE 'UTC')::date AS age
         FROM pix.steward_action a CROSS JOIN read
         WHERE a.kind = ANY($1) AND a.actor = ANY($2) AND a.at >= read.since
         GROUP BY a.actor, age
         UNION ALL
         SELECT true, r.sending_facility, read.today - (r.received_at AT TIME ZONE 'UTC')::date AS age
         FROM pix.v2_receipt r CROSS JOIN read
         WHERE r.sending_facility = ANY($3) AND r.received_at >= read.since
         GROUP BY r.sending_facility, age
         ORDER BY 1, 2, 3",
    )
    .bind(FEED_KINDS.as_slice())
    .bind(clients)
    .bind(senders)
    .bind(window)
    .fetch_all(&mut *connection)
    .await?;
    let mut days = DaysSent::new();
    for (v2, name, age) in rows {
        // NOTE: a message stamped after midnight by a clock ahead of the store's counts as today's.
        days.entry((v2, name))
            .or_default()
            .push(u32::try_from(age).unwrap_or(0));
    }
    Ok(days)
}

/// Reads the lag of the last message of each HL7 v2 sender in `senders`,
/// by name, leaving out a sender none of whose messages named the time it
/// was sent.
///
/// # Errors
///
/// Returns [`OperatorError`] when the store cannot be read.
pub async fn lags(
    connection: &mut PgConnection,
    senders: &[String],
) -> Result<BTreeMap<String, u64>, OperatorError> {
    let rows: Vec<(String, Option<i64>)> = sqlx::query_as(
        "SELECT s,
                (SELECT lag_seconds::bigint
                 FROM pix.v2_receipt WHERE sending_facility = s AND lag_seconds IS NOT NULL
                 ORDER BY received_at DESC LIMIT 1)
         FROM unnest($1::text[]) AS s",
    )
    .bind(senders)
    .fetch_all(&mut *connection)
    .await?;
    Ok(rows
        .into_iter()
        .filter_map(|(sender, lag)| Some((sender, count(lag?))))
        .collect())
}

/// Reads the day of `source`: its hours, its trigger events, its usual lag
/// and its refusals.
async fn today(source: &Source, connection: &mut PgConnection) -> Result<Today, OperatorError> {
    let v2 = source.channel == Channel::V2;
    let hours: Vec<(String, i64, i64)> = if v2 {
        sqlx::query_as(
            "SELECT to_char(h, 'YYYY-MM-DD\"T\"HH24:00:00\"Z\"'),
                    count(r.control_id) FILTER (WHERE r.ack_code NOT IN ('AE', 'AR', 'CE', 'CR')),
                    count(r.control_id) FILTER (WHERE r.ack_code IN ('AE', 'AR', 'CE', 'CR'))
             FROM generate_series(
                      date_trunc('day', now() AT TIME ZONE 'UTC'),
                      date_trunc('hour', now() AT TIME ZONE 'UTC'),
                      interval '1 hour'
                  ) AS h
             LEFT JOIN pix.v2_receipt r
                    ON r.sending_facility = $1
                   AND r.received_at >= h AT TIME ZONE 'UTC'
                   AND r.received_at < (h + interval '1 hour') AT TIME ZONE 'UTC'
             GROUP BY h ORDER BY h",
        )
        .bind(&source.name)
        .fetch_all(&mut *connection)
        .await?
    } else {
        sqlx::query_as(
            "SELECT to_char(h, 'YYYY-MM-DD\"T\"HH24:00:00\"Z\"'), count(a.id), 0::bigint
             FROM generate_series(
                      date_trunc('day', now() AT TIME ZONE 'UTC'),
                      date_trunc('hour', now() AT TIME ZONE 'UTC'),
                      interval '1 hour'
                  ) AS h
             LEFT JOIN pix.steward_action a
                    ON a.actor = $1 AND a.kind = ANY($2)
                   AND a.at >= h AT TIME ZONE 'UTC'
                   AND a.at < (h + interval '1 hour') AT TIME ZONE 'UTC'
             GROUP BY h ORDER BY h",
        )
        .bind(&source.name)
        .bind(FEED_KINDS.as_slice())
        .fetch_all(&mut *connection)
        .await?
    };
    let hours = hours
        .into_iter()
        .map(|(hour, accepted, rejected)| HourMessages {
            hour,
            accepted: count(accepted),
            rejected: v2.then_some(count(rejected)),
        })
        .collect();
    if !v2 {
        return Ok(Today {
            hours,
            events: Vec::new(),
            usual_lag_seconds: None,
            last_rejected: None,
            unknown_identifiers: None,
        });
    }
    let events: Vec<(String, i64)> = sqlx::query_as(
        "SELECT event, count(*) FROM pix.v2_receipt
         WHERE sending_facility = $1 AND received_at >= date_trunc('day', now() AT TIME ZONE 'UTC') AT TIME ZONE 'UTC' AND event IS NOT NULL
         GROUP BY event ORDER BY count(*) DESC, event",
        )
    .bind(&source.name)
    .fetch_all(&mut *connection)
    .await?;
    let (usual, last_rejected, unknown): (Option<i64>, Option<String>, i64) =
        sqlx::query_as(
            "SELECT round(percentile_cont(0.5) WITHIN GROUP (ORDER BY lag_seconds))::bigint,
                    to_char(max(received_at) FILTER (WHERE ack_code IN ('AE', 'AR', 'CE', 'CR'))
                            AT TIME ZONE 'UTC', 'YYYY-MM-DD\"T\"HH24:MI:SS\"Z\"'),
                    count(*) FILTER (WHERE error_code = '204')
             FROM pix.v2_receipt WHERE sending_facility = $1 AND received_at >= date_trunc('day', now() AT TIME ZONE 'UTC') AT TIME ZONE 'UTC'",
            )
        .bind(&source.name)
        .fetch_one(&mut *connection)
        .await?;
    Ok(Today {
        hours,
        events: events
            .into_iter()
            .map(|(event, messages)| EventCount {
                event,
                messages: count(messages),
            })
            .collect(),
        usual_lag_seconds: usual.map(count),
        last_rejected,
        unknown_identifiers: Some(count(unknown)),
    })
}

/// Returns the settings that admit `source` and decide what its records
/// do, each with where its value came from.
fn admission(operator: &Operator, source: &Source) -> Vec<Setting> {
    let provenance = &operator.configured.provenance;
    let setting = |key: &str, value: String| Setting {
        key: key.to_owned(),
        value,
        origin: origin_of(provenance.source(key)),
    };
    let mut settings = match &source.admission {
        Admission::IdentityProvider { issuer } => vec![setting("trust.issuer", issuer.clone())],
        Admission::RegisteredSender { .. } => {
            let mut settings = vec![setting("hl7v2.senders", source.name.clone())];
            if let Some(port) = operator.configured.mllp_port {
                settings.push(setting("hl7v2.listen", port.to_string()));
            }
            settings
        }
    };
    settings.push(setting(
        "matching.auto_link",
        operator.matching.auto_link.to_string(),
    ));
    settings
}

/// Reads the last messages of `source`, newest first.
async fn messages(
    source: &Source,
    connection: &mut PgConnection,
) -> Result<Vec<Message>, OperatorError> {
    let limit = i64::try_from(MESSAGES).map_err(|_overflow| OperatorError::Unadmitted("limit"))?;
    if source.channel == Channel::V2 {
        let rows: Vec<V2Row> = sqlx::query_as(
            "SELECT to_char(received_at AT TIME ZONE 'UTC', 'YYYY-MM-DD\"T\"HH24:MI:SS\"Z\"'), ack_code, control_id,
                    event, person_id, error_code,
                    lag_seconds::bigint
             FROM pix.v2_receipt WHERE sending_facility = $1
             ORDER BY received_at DESC, control_id LIMIT $2",
            )
        .bind(&source.name)
        .bind(limit)
        .fetch_all(&mut *connection)
        .await?;
        return Ok(rows
            .into_iter()
            .map(
                |(at, outcome, control_id, event, person, error, lag)| Message {
                    at,
                    channel: Channel::V2,
                    action: String::from("message"),
                    outcome,
                    control_id: Some(control_id),
                    event,
                    person: person.map(|id| id.to_string()),
                    error,
                    lag_seconds: lag.map(count),
                },
            )
            .collect());
    }
    let rows: Vec<(String, String, Option<uuid::Uuid>)> = sqlx::query_as(
        "SELECT to_char(at AT TIME ZONE 'UTC', 'YYYY-MM-DD\"T\"HH24:MI:SS\"Z\"'), kind, person_id
         FROM pix.steward_action WHERE actor = $1 AND kind = ANY($2)
         ORDER BY at DESC, id DESC LIMIT $3",
    )
    .bind(&source.name)
    .bind(FEED_KINDS.as_slice())
    .bind(limit)
    .fetch_all(&mut *connection)
    .await?;
    Ok(rows
        .into_iter()
        .map(|(at, action, person)| Message {
            at,
            channel: source.channel,
            action,
            outcome: String::from("applied"),
            control_id: None,
            event: None,
            person: person.map(|id| id.to_string()),
            error: None,
            lag_seconds: None,
        })
        .collect())
}

/// What [`messages`] reads of an HL7 v2 message: its time, its code, its
/// control id, its event, its person, its error code and its lag.
type V2Row = (
    String,
    String,
    String,
    Option<String>,
    Option<uuid::Uuid>,
    Option<String>,
    Option<i64>,
);
