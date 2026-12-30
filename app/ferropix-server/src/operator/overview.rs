// SPDX-FileCopyrightText: Cadasto B.V.
// SPDX-License-Identifier: BUSL-1.1

//! `GET {base}/operator/overview`: the dashboard, read in one snapshot.
//!
//! The counts and the two series are read from the store as it is: the
//! queue from `candidate`, the feeds from `source_record_version`, the links
//! from `link`, the subscriptions from `subscription`, the sources fed from
//! `steward_action` and `v2_receipt`, the merges from `merge` and the
//! backlog from `outbox`. The ports and the HTTP request rate are the
//! running server's. A backlog names its destination by an endpoint's host
//! or a consumer's configured name, never a full address. Every day and hour
//! is UTC. The oldest pairs carry their records' persons as the review queue
//! lists them, so reading the document is a read of those persons and
//! writes the queue's records: a `view` action and a BALP query record per
//! person shown. What the dashboard counts is our own design: no
//! specification governs it.

use crate::outcome;
use axum::extract::Request;
use axum::response::Response;
use ferropix_operator_api::candidate::CandidateRow;
use ferropix_operator_api::overview::{
    Asked, Backlog, Behind, DayCount, FEED_HOURS, HourFeeds, HttpListener, Listeners, MERGE_DAYS,
    Merges, MllpListener, NotificationChannel, OLDEST, Overview, QUEUE_DAYS, Queue, Quiet,
};
use ferropix_operator_api::patient::Channel;
use ferropix_operator_api::source::{SLOW_LAG_SECONDS, is_quiet};
use http::StatusCode;
use sqlx::PgConnection;
use std::collections::BTreeMap;
use uuid::Uuid;

use crate::feed::waiting::watch;
use crate::operator::candidates::{IN_QUEUE, QueueRow, queue_rows, shown_persons};
use crate::operator::person::UTC;
use crate::operator::sources::{FEED_KINDS, admitted, days_sent, lags};
use crate::operator::{Operator, OperatorError, count, snapshot, wire};

/// The counts of the dashboard's stat cards: open, waiting over a week,
/// deferred, created, linked, fed today, subscriptions in error.
type Counts = (i64, i64, i64, i64, i64, i64, i64);

/// Answers the dashboard, and records the persons its oldest pairs show.
pub async fn answer(operator: &Operator, request: Request) -> Response {
    let (parts, _body) = request.into_parts();
    let (overview, persons) = match read(operator).await {
        Ok(read) => read,
        Err(error) => return wire::failed(&error),
    };
    if let Err(refused) = wire::record_shown(operator, &parts, None, &persons).await {
        return *refused;
    }
    outcome::body(StatusCode::OK, &overview, wire::JSON)
}

/// Reads the dashboard, and the persons its oldest pairs show.
async fn read(operator: &Operator) -> Result<(Overview, Vec<Uuid>), OperatorError> {
    let mut snapshot = snapshot(&operator.store).await?;
    let (open, waiting, deferred, created, linked, fed, in_error): Counts = sqlx::query_as(sqlx::AssertSqlSafe(format!(
        "SELECT
             (SELECT count(*) FROM pix.candidate c WHERE {IN_QUEUE}),
             (SELECT count(*) FROM pix.candidate c
              WHERE {IN_QUEUE} AND c.created_at < now() - interval '7 days'),
             (SELECT count(*) FROM pix.candidate WHERE status = 'deferred' AND deferred_until > now()),
             (SELECT count(*) FROM pix.source_record
              WHERE created_at >= now() - interval '24 hours'),
             (SELECT count(DISTINCT l.record_id) FROM pix.link l
              JOIN pix.source_record r ON r.id = l.record_id
              WHERE l.kind = 'probabilistic'
                AND lower(l.valid) >= now() - interval '24 hours'
                AND r.created_at >= now() - interval '24 hours'),
             (SELECT count(*) FROM pix.source_record_version
              WHERE received_at >= date_trunc('day', now() AT TIME ZONE 'UTC') AT TIME ZONE 'UTC'),
             (SELECT count(*) FROM pix.subscription WHERE status = 'error' AND deleted_at IS NULL)"
    )))
    .fetch_one(&mut *snapshot)
    .await?;
    let asked = watch::open(&mut snapshot).await?;
    let activity = activity(operator, &mut snapshot).await?;
    let notifications = notifications(&mut snapshot).await?;
    let queue_depth = queue_depth(&mut snapshot).await?;
    let feeds_per_hour = feeds_per_hour(&mut snapshot).await?;
    let (oldest, persons) = oldest(&mut snapshot).await?;
    snapshot.commit().await?;
    let overview = Overview {
        queue: Queue {
            open: count(open),
            waiting_over_week: count(waiting),
            deferred: count(deferred),
        },
        questions: Asked {
            open: asked.questions,
            deaths: asked.deaths,
            oldest_seconds: asked.oldest_seconds,
        },
        records_created_24h: count(created),
        records_linked_24h: count(linked),
        versions_fed_today: count(fed),
        sources_fed_today: activity.sources_fed_today,
        sources: activity.sources,
        v2_refused_today: activity.v2_refused_today,
        sources_behind: activity.sources_behind,
        sources_quiet: activity.sources_quiet,
        merges: activity.merges,
        subscriptions_in_error: count(in_error),
        notifications,
        listeners: Listeners {
            http: HttpListener {
                port: operator.configured.http_port,
                requests_last_minute: operator.configured.rate.last_minute(),
            },
            mllp: operator.configured.mllp_port.map(|port| MllpListener {
                port,
                last_message: activity.last_message,
                senders_seen_today: activity.senders_seen_today,
                senders: activity.senders,
            }),
        },
        queue_depth,
        feeds_per_hour,
        oldest,
    };
    Ok((overview, persons))
}

/// What the sources, the HL7 v2 receipts and the merges add to the
/// dashboard.
struct Activity {
    /// The admitted sources that fed since midnight UTC.
    sources_fed_today: u64,
    /// The sources the configuration admits.
    sources: u64,
    /// The HL7 v2 messages refused since midnight UTC.
    v2_refused_today: u64,
    /// The HL7 v2 senders behind.
    sources_behind: Vec<Behind>,
    /// The sources silent for longer than usual.
    sources_quiet: Vec<Quiet>,
    /// The merges of the last [`MERGE_DAYS`] days.
    merges: Merges,
    /// When the last HL7 v2 message arrived, RFC 3339 UTC.
    last_message: Option<String>,
    /// The admitted HL7 v2 senders seen since midnight UTC.
    senders_seen_today: u64,
    /// The HL7 v2 senders the configuration admits.
    senders: u64,
}

/// The counts [`activity`] reads: the FHIR clients fed today, the senders
/// seen today, the messages refused today, the last message, the merges
/// made, their stewards and the merges undone.
type ActivityRow = (i64, i64, i64, Option<String>, i64, i64, i64);

/// Reads the sources fed, the HL7 v2 messages refused and the merges, each
/// source counted only while the configuration admits it.
async fn activity(
    operator: &Operator,
    connection: &mut PgConnection,
) -> Result<Activity, OperatorError> {
    let admitted = admitted(operator);
    let names = |channel: Channel| -> Vec<String> {
        admitted
            .values()
            .filter(|source| source.channel == channel)
            .map(|source| source.name.clone())
            .collect()
    };
    let (clients, senders) = (names(Channel::Fhir), names(Channel::V2));
    let (clients_fed, senders_seen, refused, last_message, made, stewards, undone): ActivityRow =
        sqlx::query_as(
            "SELECT
                 (SELECT count(DISTINCT actor) FROM pix.steward_action
                  WHERE kind = ANY($1) AND actor = ANY($2)
                    AND at >= date_trunc('day', now() AT TIME ZONE 'UTC') AT TIME ZONE 'UTC'),
                 (SELECT count(DISTINCT sending_facility) FROM pix.v2_receipt
                  WHERE sending_facility = ANY($3)
                    AND received_at >= date_trunc('day', now() AT TIME ZONE 'UTC') AT TIME ZONE 'UTC'),
                 (SELECT count(*) FROM pix.v2_receipt
                  WHERE ack_code IN ('AE', 'AR', 'CE', 'CR')
                    AND received_at >= date_trunc('day', now() AT TIME ZONE 'UTC') AT TIME ZONE 'UTC'),
                 (SELECT to_char(max(received_at) AT TIME ZONE 'UTC', 'YYYY-MM-DD\"T\"HH24:MI:SS\"Z\"')
                  FROM pix.v2_receipt),
                 (SELECT count(*) FROM pix.merge WHERE made_at >= now() - make_interval(days => $4)),
                 (SELECT count(DISTINCT made_by) FROM pix.merge
                  WHERE kind = 'steward' AND made_at >= now() - make_interval(days => $4)),
                 (SELECT count(*) FROM pix.merge WHERE reverted_at >= now() - make_interval(days => $4))",
        )
        .bind(FEED_KINDS.as_slice())
        .bind(&clients)
        .bind(&senders)
        .bind(i32::try_from(MERGE_DAYS).map_err(|_overflow| OperatorError::Unadmitted("day count"))?)
        .fetch_one(&mut *connection)
        .await?;
    let sources_behind = lags(&mut *connection, &senders)
        .await?
        .into_iter()
        .filter(|(_, lag)| *lag > SLOW_LAG_SECONDS)
        .filter_map(|(name, lag_seconds)| {
            let source = admitted.values().find(|source| source.name == name)?;
            Some(Behind {
                source: source.id.clone(),
                name,
                lag_seconds,
            })
        })
        .collect();
    let days = days_sent(&mut *connection, &clients, &senders).await?;
    let mut sources_quiet: Vec<Quiet> = admitted
        .values()
        .filter_map(|source| {
            let ages = days
                .get(&(source.channel == Channel::V2, source.name.clone()))
                .map_or(&[][..], Vec::as_slice);
            let unheard = ages.is_empty();
            (unheard || is_quiet(ages) == Some(true)).then(|| Quiet {
                source: source.id.clone(),
                name: source.name.clone(),
                silent_days: ages.first().map(|latest| latest.saturating_sub(1)),
            })
        })
        .collect();
    sources_quiet.sort_by(|one, other| one.name.cmp(&other.name));
    Ok(Activity {
        sources_fed_today: count(clients_fed).saturating_add(count(senders_seen)),
        sources: u64::try_from(admitted.len()).unwrap_or(u64::MAX),
        v2_refused_today: count(refused),
        sources_behind,
        sources_quiet,
        merges: Merges {
            made: count(made),
            stewards: count(stewards),
            undone: count(undone),
        },
        last_message,
        senders_seen_today: count(senders_seen),
        senders: u64::try_from(senders.len()).unwrap_or(u64::MAX),
    })
}

/// Reads the notifications not yet delivered and those abandoned in the
/// last 24 hours, per channel and destination.
async fn notifications(connection: &mut PgConnection) -> Result<Vec<Backlog>, OperatorError> {
    let rows: Vec<(String, String, i64, i64, i64, Option<String>)> = sqlx::query_as(
        "SELECT channel, destination,
                count(*) FILTER (WHERE delivered_at IS NULL AND abandoned_at IS NULL),
                count(*) FILTER (WHERE delivered_at IS NULL AND abandoned_at IS NULL
                                   AND last_failure IS NOT NULL),
                count(*) FILTER (WHERE abandoned_at >= now() - interval '24 hours'),
                to_char(min(created_at) FILTER (WHERE delivered_at IS NULL AND abandoned_at IS NULL)
                        AT TIME ZONE 'UTC', 'YYYY-MM-DD\"T\"HH24:MI:SS\"Z\"')
         FROM pix.outbox
         WHERE (delivered_at IS NULL AND abandoned_at IS NULL)
            OR abandoned_at >= now() - interval '24 hours'
         GROUP BY channel, destination",
    )
    .fetch_all(&mut *connection)
    .await?;
    let mut backlog = BTreeMap::<(NotificationChannel, String), Backlog>::new();
    for (stored, destination, waiting, failing, abandoned, oldest) in rows {
        let channel = notification_channel(&stored)?;
        let destination = destination_name(channel, &destination)?;
        let entry = backlog
            .entry((channel, destination.clone()))
            .or_insert_with(|| Backlog {
                channel,
                destination,
                waiting: 0,
                failing: 0,
                abandoned_24h: 0,
                oldest: None,
            });
        entry.waiting = entry.waiting.saturating_add(count(waiting));
        entry.failing = entry.failing.saturating_add(count(failing));
        entry.abandoned_24h = entry.abandoned_24h.saturating_add(count(abandoned));
        entry.oldest = match (entry.oldest.take(), oldest) {
            (Some(held), Some(read)) => Some(held.min(read)),
            (held, read) => held.or(read),
        };
    }
    Ok(backlog.into_values().collect())
}

/// Returns the channel the outbox spells `stored`.
pub(super) fn notification_channel(stored: &str) -> Result<NotificationChannel, OperatorError> {
    match stored {
        "xcpd" => Ok(NotificationChannel::Xcpd),
        "pmir" => Ok(NotificationChannel::Pmir),
        "hl7v2" => Ok(NotificationChannel::Hl7v2),
        _ => Err(OperatorError::Unadmitted("notification channel")),
    }
}

/// Returns the name the dashboard shows a destination by: the host of an
/// HTTP endpoint, or the configured name of an HL7 v2 consumer.
fn destination_name(
    channel: NotificationChannel,
    destination: &str,
) -> Result<String, OperatorError> {
    match channel {
        NotificationChannel::Hl7v2 => Ok(destination.to_owned()),
        NotificationChannel::Xcpd | NotificationChannel::Pmir => url::Url::parse(destination)
            .ok()
            .and_then(|url| url.host_str().map(str::to_owned))
            .ok_or(OperatorError::Unadmitted("notification destination")),
    }
}

/// Reads the open candidates at the end of each of the last
/// [`QUEUE_DAYS`] days.
async fn queue_depth(connection: &mut PgConnection) -> Result<Vec<DayCount>, OperatorError> {
    let days = i32::try_from(QUEUE_DAYS)
        .map_err(|_overflow| OperatorError::Unadmitted("day count"))?
        .saturating_sub(1);
    let rows: Vec<(String, i64)> = sqlx::query_as(
        "SELECT to_char(d, 'YYYY-MM-DD'),
                (SELECT count(*) FROM pix.candidate c
                 WHERE c.created_at < (d + interval '1 day') AT TIME ZONE 'UTC'
                   AND (c.decided_at IS NULL
                        OR c.decided_at >= (d + interval '1 day') AT TIME ZONE 'UTC'))
         FROM generate_series(
                  ((now() AT TIME ZONE 'UTC')::date - $1)::timestamp,
                  (now() AT TIME ZONE 'UTC')::date::timestamp,
                  interval '1 day'
              ) AS d
         ORDER BY d",
    )
    .bind(days)
    .fetch_all(&mut *connection)
    .await?;
    Ok(rows
        .into_iter()
        .map(|(day, open)| DayCount {
            day,
            open: count(open),
        })
        .collect())
}

/// Reads the versions received in each of the last [`FEED_HOURS`] hours,
/// by channel.
async fn feeds_per_hour(connection: &mut PgConnection) -> Result<Vec<HourFeeds>, OperatorError> {
    let hours = i32::try_from(FEED_HOURS)
        .map_err(|_overflow| OperatorError::Unadmitted("hour count"))?
        .saturating_sub(1);
    let rows: Vec<(String, i64, i64, i64)> = sqlx::query_as(
        "SELECT to_char(h, 'YYYY-MM-DD\"T\"HH24:00:00\"Z\"'),
                count(v.id) FILTER (WHERE v.channel = 'fhir'),
                count(v.id) FILTER (WHERE v.channel = 'v2'),
                count(v.id) FILTER (WHERE v.channel = 'pmir')
         FROM generate_series(
                  date_trunc('hour', now() AT TIME ZONE 'UTC') - make_interval(hours => $1),
                  date_trunc('hour', now() AT TIME ZONE 'UTC'),
                  interval '1 hour'
              ) AS h
         LEFT JOIN pix.source_record_version v
                ON v.received_at >= h AT TIME ZONE 'UTC'
               AND v.received_at < (h + interval '1 hour') AT TIME ZONE 'UTC'
         GROUP BY h
         ORDER BY h",
    )
    .bind(hours)
    .fetch_all(&mut *connection)
    .await?;
    Ok(rows
        .into_iter()
        .map(|(hour, fhir, v2, pmir)| HourFeeds {
            hour,
            fhir: count(fhir),
            v2: count(v2),
            pmir: count(pmir),
        })
        .collect())
}

/// Reads the candidates in the queue waiting longest, at most [`OLDEST`], as the
/// review queue lists them, and the persons they show.
async fn oldest(
    connection: &mut PgConnection,
) -> Result<(Vec<CandidateRow>, Vec<Uuid>), OperatorError> {
    let limit = i64::try_from(OLDEST).map_err(|_overflow| OperatorError::Unadmitted("limit"))?;
    let rows: Vec<QueueRow> = sqlx::query_as(sqlx::AssertSqlSafe(format!(
        concat!(
            queue_rows!(),
            "WHERE {IN_QUEUE} ORDER BY c.created_at, c.id LIMIT $1"
        ),
        IN_QUEUE = IN_QUEUE,
        UTC = UTC,
    )))
    .bind(limit)
    .fetch_all(&mut *connection)
    .await?;
    let persons = shown_persons(connection, &rows).await?;
    let rows = rows
        .into_iter()
        .map(CandidateRow::try_from)
        .collect::<Result<Vec<_>, _>>()?;
    Ok((rows, persons))
}
