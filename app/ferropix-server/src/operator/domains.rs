// SPDX-FileCopyrightText: Cadasto B.V.
// SPDX-License-Identifier: BUSL-1.1

//! The identifier domains: `GET {base}/operator/domains`, a page of them by
//! system after a cursor, and `GET {base}/operator/domains/{id}`, one with
//! its last feeds.
//!
//! A domain is listed with its record count and its last feed, retired ones
//! included; a feed row names its time, its channel and whether it created
//! or revised the record, never a value. Neither read names a person, so
//! neither writes an audit record.
//!
//! Behind the administrator scope, `POST {base}/operator/domains` adds a
//! local or authoritative domain and `PATCH {base}/operator/domains/{id}`
//! renames one, gives it another Source, names its time zone or retires it. A Source must be a
//! client an issuer lists; a retired domain stays retired. Each write is one
//! transaction with its `domain-create` or `domain-update` steward action and
//! its BALP record, and the guard takes the store's Sources the moment it
//! commits (PIXm 3.1.0 §2:3.104.5). Our own design (`docs/architecture.md`
//! §12.3).

use crate::outcome;
use axum::extract::Request;
use axum::response::Response;
use ferropix_operator_api::domain::{
    DEFAULT_LIMIT, DayFeeds, Domain, DomainChange, DomainPage, DomainQuery, Domains, FED_DAYS,
    FEEDS, Feed, FeedOutcome, MAX_LIMIT, NewDomain, Unread,
};
use ferropix_operator_api::patient::{DomainKind, IdentifierType};
use http::StatusCode;
use ihe_atna::balp::Outcome;
use sqlx::PgConnection;
use uuid::Uuid;

use crate::audit::records;
use crate::config::section::domain::is_system;
use crate::operator::{
    Operator, OperatorError, change, channel, count, domain_kind, snapshot, wire,
};
use crate::problem::{self, Kind};
use crate::store::identifier::time_zone;
use crate::store::seed;

/// The detail of an id that names no domain.
pub const NO_SUCH_DOMAIN: &str = "no identifier domain has this id";

/// The columns of one domain row, each timestamp RFC 3339 UTC.
const COLUMNS: &str =
    "d.id, d.system, d.name, d.kind, d.identifier_type, d.sensitive, d.source_client_id,
     d.time_zone, d.answered_by,
     to_char(d.created_at AT TIME ZONE 'UTC', 'YYYY-MM-DD\"T\"HH24:MI:SS\"Z\"') AS created_at,
     to_char(d.retired_at AT TIME ZONE 'UTC', 'YYYY-MM-DD\"T\"HH24:MI:SS\"Z\"') AS retired_at,
     (SELECT count(*) FROM pix.source_record r WHERE r.domain_id = d.id) AS records,
     (SELECT to_char(max(v.received_at) AT TIME ZONE 'UTC', 'YYYY-MM-DD\"T\"HH24:MI:SS\"Z\"')
      FROM pix.source_record_version v JOIN pix.source_record r ON r.id = v.record_id
      WHERE r.domain_id = d.id) AS last_fed,
     (SELECT a.actor FROM pix.steward_action a
      WHERE a.domain_id = d.id AND a.kind = 'domain-create'
      ORDER BY a.at LIMIT 1) AS created_by";

/// One domain as the store holds it.
#[derive(sqlx::FromRow)]
struct DomainRow {
    id: Uuid,
    system: String,
    name: String,
    kind: String,
    identifier_type: String,
    sensitive: bool,
    source_client_id: String,
    time_zone: Option<String>,
    answered_by: Option<String>,
    created_at: String,
    retired_at: Option<String>,
    records: i64,
    last_fed: Option<String>,
    created_by: Option<String>,
}

impl DomainRow {
    /// Returns the document's domain.
    fn document(self) -> Result<Domain, OperatorError> {
        let kind = domain_kind(&self.kind)?;
        Ok(Domain {
            id: self.id.to_string(),
            system: self.system,
            name: self.name,
            kind,
            identifier_type: IdentifierType::from_code(&self.identifier_type)
                .ok_or(OperatorError::Unadmitted("identifier type"))?,
            sensitive: self.sensitive,
            source_client_id: self.source_client_id,
            time_zone: self.time_zone,
            answered_by: self.answered_by,
            created_at: self.created_at,
            created_by: self.created_by,
            match_exactly: kind == DomainKind::Authoritative,
            retired_at: self.retired_at,
            records: count(self.records),
            last_fed: self.last_fed,
            moments_kept: None,
        })
    }
}

/// Answers a page of domains.
pub async fn list(operator: &Operator, request: Request) -> Response {
    let (parts, _body) = request.into_parts();
    let query: DomainQuery = match wire::query(&parts) {
        Ok(query) => query,
        Err(refused) => return *refused,
    };
    match read_page(operator, &query).await {
        Ok(page) => outcome::body(StatusCode::OK, &page, wire::JSON),
        Err(error) => wire::failed(&error),
    }
}

/// Answers one domain with its last feeds.
pub async fn one(operator: &Operator, request: Request) -> Response {
    let (parts, _body) = request.into_parts();
    let Some(id) = wire::path_id(&parts) else {
        return problem::refuse(Kind::NotFound, NO_SUCH_DOMAIN);
    };
    match read_one(operator, id).await {
        Ok(Some(page)) => outcome::body(StatusCode::OK, &page, wire::JSON),
        Ok(None) => problem::refuse(Kind::NotFound, NO_SUCH_DOMAIN),
        Err(error) => wire::failed(&error),
    }
}

/// Reads the page of domains `query` asks for.
///
/// # Errors
///
/// Returns [`OperatorError`] when the store cannot be read.
pub async fn read_page(operator: &Operator, query: &DomainQuery) -> Result<Domains, OperatorError> {
    let limit = query.limit.unwrap_or(DEFAULT_LIMIT).clamp(1, MAX_LIMIT);
    let rows: Vec<DomainRow> = sqlx::query_as(sqlx::AssertSqlSafe(format!(
        "SELECT {COLUMNS} FROM pix.identifier_domain d
         WHERE $1::text IS NULL OR d.system > $1
         ORDER BY d.system
         LIMIT $2"
    )))
    .bind(query.after.as_deref())
    .bind(i64::from(limit).saturating_add(1))
    .fetch_all(operator.store.pool())
    .await?;
    let size = usize::try_from(limit).unwrap_or(usize::MAX);
    let more = rows.len() > size;
    let domains = rows
        .into_iter()
        .take(size)
        .map(DomainRow::document)
        .collect::<Result<Vec<_>, _>>()?;
    let next = more
        .then(|| domains.last().map(|domain| domain.system.clone()))
        .flatten();
    Ok(Domains { domains, next })
}

/// Reads the domain `id` with its last feeds, or `None` when the store
/// holds none.
///
/// # Errors
///
/// Returns [`OperatorError`] when the store cannot be read.
pub async fn read_one(operator: &Operator, id: Uuid) -> Result<Option<DomainPage>, OperatorError> {
    let mut snapshot = snapshot(&operator.store).await?;
    let row: Option<DomainRow> = sqlx::query_as(sqlx::AssertSqlSafe(format!(
        "SELECT {COLUMNS} FROM pix.identifier_domain d WHERE d.id = $1"
    )))
    .bind(id)
    .fetch_optional(&mut *snapshot)
    .await?;
    let Some(row) = row else {
        return Ok(None);
    };
    let feeds = feeds(&mut snapshot, id).await?;
    let fed_per_day = fed_per_day(&mut snapshot, id).await?;
    let unread = unread(&mut snapshot, id).await?;
    snapshot.commit().await?;
    Ok(Some(DomainPage {
        domain: row.document()?,
        feeds,
        fed_per_day,
        unread,
    }))
}

/// Reads the last [`FEEDS`] versions the domain `id` received.
async fn feeds(connection: &mut PgConnection, id: Uuid) -> Result<Vec<Feed>, OperatorError> {
    let limit = i64::try_from(FEEDS).map_err(|_overflow| OperatorError::Unadmitted("limit"))?;
    let rows: Vec<(String, String, i32, Option<Uuid>)> = sqlx::query_as(
        "SELECT to_char(v.received_at AT TIME ZONE 'UTC', 'YYYY-MM-DD\"T\"HH24:MI:SS\"Z\"'),
                v.channel, v.version,
                (SELECT l.person_id FROM pix.link l
                 WHERE l.record_id = r.id AND upper_inf(l.valid)) AS person
         FROM pix.source_record_version v
         JOIN pix.source_record r ON r.id = v.record_id
         WHERE r.domain_id = $1
         ORDER BY v.received_at DESC, v.id DESC
         LIMIT $2",
    )
    .bind(id)
    .bind(limit)
    .fetch_all(&mut *connection)
    .await?;
    rows.into_iter()
        .map(|(at, stored, version, person)| {
            Ok(Feed {
                at,
                channel: channel(&stored)?,
                outcome: if version == 1 {
                    FeedOutcome::Created
                } else {
                    FeedOutcome::Revised
                },
                person: person.map(|id| id.to_string()),
            })
        })
        .collect()
}

/// Counts the current records of the domain `id` that hold a multiple birth or an
/// administrative gender that is not read, off the front of their scoring features
/// ([`crate::matching::features`]).
async fn unread(connection: &mut PgConnection, id: Uuid) -> Result<Unread, OperatorError> {
    let (births, genders): (i64, i64) = sqlx::query_as(
        "SELECT count(*) FILTER (WHERE get_byte(b.features, 0) & 63 = 4),
                count(*) FILTER (WHERE get_byte(b.features, 0) & 64 = 64)
         FROM pix.record_block b
         WHERE b.domain_id = $1 AND b.active AND NOT b.removed AND b.features IS NOT NULL",
    )
    .bind(id)
    .fetch_one(&mut *connection)
    .await?;
    Ok(Unread {
        births: count(births),
        genders: count(genders),
    })
}

/// Reads the versions the domain `id` received on each of the last
/// [`FED_DAYS`] days.
async fn fed_per_day(
    connection: &mut PgConnection,
    id: Uuid,
) -> Result<Vec<DayFeeds>, OperatorError> {
    let days = i32::try_from(FED_DAYS)
        .map_err(|_overflow| OperatorError::Unadmitted("day count"))?
        .saturating_sub(1);
    let rows: Vec<(String, i64)> = sqlx::query_as(
        "SELECT to_char(d, 'YYYY-MM-DD'), count(v.id)
         FROM generate_series(
                  ((now() AT TIME ZONE 'UTC')::date - $2)::timestamp,
                  (now() AT TIME ZONE 'UTC')::date::timestamp,
                  interval '1 day'
              ) AS d
         LEFT JOIN (pix.source_record_version v
                    JOIN pix.source_record r ON r.id = v.record_id AND r.domain_id = $1)
                ON v.received_at >= d AT TIME ZONE 'UTC'
               AND v.received_at < (d + interval '1 day') AT TIME ZONE 'UTC'
         GROUP BY d ORDER BY d",
    )
    .bind(id)
    .bind(days)
    .fetch_all(&mut *connection)
    .await?;
    Ok(rows
        .into_iter()
        .map(|(day, versions)| DayFeeds {
            day,
            versions: count(versions),
        })
        .collect())
}

/// The detail of a domain write whose fields do not hold.
pub const NOT_A_DOMAIN: &str = "a domain names an absolute URI as its system, a name and a Source, and is local or authoritative";

/// The detail of a Source no issuer lists.
pub const SOURCE_NOT_ADMITTED: &str = "no [[trust.issuer]] lists this client among its clients";

/// The detail of a system another domain holds.
pub const SYSTEM_TAKEN: &str = "another identifier domain holds this system";

/// The detail of a change to a retired domain.
pub const RETIRED: &str = "a retired identifier domain stays as it was retired";

/// The detail of a change without a reason.
pub const NO_REASON: &str = "a change of an identifier domain states its reason";

/// The detail of a time zone that is no IANA name.
pub const NO_SUCH_TIME_ZONE: &str =
    "the time zone of a domain is an IANA name, such as Europe/Amsterdam";

/// Whether `name` is given and names no time zone.
fn unknown_zone(name: Option<&str>) -> bool {
    name.is_some_and(|name| time_zone(name).is_none())
}

/// Answers `POST {base}/operator/domains`: a new domain, its Source admitted
/// at once.
pub async fn create(operator: &Operator, request: Request) -> Response {
    let (parts, body) = request.into_parts();
    let (new, _bytes) = match wire::posted::<NewDomain>(&parts, body).await {
        Ok(read) => read,
        Err(refused) => return *refused,
    };
    let kind = match new.kind {
        DomainKind::Local => "local",
        DomainKind::Authoritative => "authoritative",
        DomainKind::Master => {
            return problem::refuse(Kind::InvalidRequest, NOT_A_DOMAIN);
        }
    };
    if !is_system(&new.system)
        || new.name.trim().is_empty()
        || new.source_client_id.trim().is_empty()
        || change::blank(new.answered_by.as_deref())
    {
        return problem::refuse(Kind::InvalidRequest, NOT_A_DOMAIN);
    }
    if unknown_zone(new.time_zone.as_deref()) {
        return problem::refuse(Kind::InvalidRequest, NO_SUCH_TIME_ZONE);
    }
    if !operator.sources.admits(new.source_client_id.trim()) {
        return problem::refuse(Kind::SourceNotAdmitted, SOURCE_NOT_ADMITTED);
    }
    let written = change::insert(
        operator,
        &IDENTIFIER_DOMAINS,
        sqlx::query_scalar(
            "INSERT INTO pix.identifier_domain
                 (system, name, kind, source_client_id, sensitive, identifier_type, time_zone,
                  answered_by)
             VALUES ($1, $2, $3, $4, $5, $6, $7, $8)
             ON CONFLICT (system) DO NOTHING
             RETURNING id",
        )
        .bind(&new.system)
        .bind(new.name.trim())
        .bind(kind)
        .bind(new.source_client_id.trim())
        .bind(new.sensitive.unwrap_or(true))
        .bind(new.identifier_type.code())
        .bind(new.time_zone.as_deref())
        .bind(new.answered_by.as_deref().map(str::trim)),
        (&new.system, new.reason.as_deref()),
    )
    .await;
    match finish(operator, &parts, written).await {
        Ok(page) => outcome::body(StatusCode::CREATED, &page.domain, wire::JSON),
        Err(refused) => *refused,
    }
}

/// Answers `PATCH {base}/operator/domains/{id}`: a new name, a new Source, its
/// time zone or the domain retired.
pub async fn update(operator: &Operator, request: Request) -> Response {
    let (parts, id, change) = match change::requested::<DomainChange>(request, NO_SUCH_DOMAIN).await
    {
        Ok(requested) => requested,
        Err(refused) => return *refused,
    };
    if change.reason.trim().is_empty() {
        return problem::refuse(Kind::ReasonRequired, NO_REASON);
    }
    if change::blank(change.name.as_deref())
        || change::blank(change.source_client_id.as_deref())
        || change::blank(change.answered_by.as_deref())
    {
        return problem::refuse(Kind::InvalidRequest, NOT_A_DOMAIN);
    }
    if unknown_zone(change.time_zone.name()) {
        return problem::refuse(Kind::InvalidRequest, NO_SUCH_TIME_ZONE);
    }
    if let Some(source) = &change.source_client_id
        && !operator.sources.admits(source.trim())
    {
        return problem::refuse(Kind::SourceNotAdmitted, SOURCE_NOT_ADMITTED);
    }
    let update = sqlx::query(
        "UPDATE pix.identifier_domain
         SET name = coalesce($2, name),
             source_client_id = coalesce($3, source_client_id),
             retired_at = CASE WHEN $4 THEN now() ELSE retired_at END,
             time_zone = CASE WHEN $5 THEN time_zone ELSE $6 END,
             answered_by = coalesce($7, answered_by)
         WHERE id = $1",
    )
    .bind(id)
    .bind(change.name.as_deref().map(str::trim))
    .bind(change.source_client_id.as_deref().map(str::trim))
    .bind(change.retire)
    .bind(change.time_zone.kept())
    .bind(change.time_zone.name())
    .bind(change.answered_by.as_deref().map(str::trim));
    let written = change::change(
        operator,
        &IDENTIFIER_DOMAINS,
        (id, change.reason.as_str()),
        update,
    )
    .await;
    let mut domain = match finish(operator, &parts, written).await {
        Ok(page) => page.domain,
        Err(refused) => return *refused,
    };
    if !change.time_zone.kept() {
        match moments_kept(operator, id).await {
            Ok(kept) => domain.moments_kept = Some(kept),
            Err(error) => return wire::failed(&error),
        }
    }
    outcome::body(StatusCode::OK, &domain, wire::JSON)
}

/// Reads how many numbers of the domain `id` have a first or a last day to come, whose
/// moment a change of the time zone leaves as it was read.
async fn moments_kept(operator: &Operator, id: Uuid) -> Result<u64, OperatorError> {
    let kept: i64 = sqlx::query_scalar(
        "SELECT (SELECT count(*) FROM pix.identifier_period p
                 JOIN pix.carried_identifier c ON c.id = p.carried_id
                 JOIN pix.source_record r ON r.id = p.record_id AND r.head_version = p.version
                 WHERE p.due_at IS NOT NULL AND p.over_at > now() AND c.domain_id = $1)
              + (SELECT count(*) FROM pix.identifier_ahead a
                 JOIN pix.source_record r ON r.id = a.record_id
                 WHERE a.due_at IS NOT NULL AND a.domain_id = $1
                   AND pix.still_ahead(a.record_id, a.version, r.head_version))
              + (SELECT count(*) FROM pix.source_record r
                 WHERE r.domain_id = $1 AND r.own_over_at > now())",
    )
    .bind(id)
    .fetch_one(operator.store.pool())
    .await?;
    Ok(count(kept))
}

/// The statements and the refusals of a write of an identifier domain.
const IDENTIFIER_DOMAINS: change::Domains = change::Domains {
    lock: "SELECT system, retired_at IS NOT NULL FROM pix.identifier_domain
             WHERE id = $1 FOR UPDATE",
    taken: SYSTEM_TAKEN,
    missing: NO_SUCH_DOMAIN,
    retired: RETIRED,
    actions: ("domain-create", "domain-update"),
};

/// Writes the steward action and the BALP record of `write` in its open
/// `transaction` and commits it; then gives the guard the store's Sources
/// and reads the domain back.
async fn finish(
    operator: &Operator,
    parts: &http::request::Parts,
    written: change::Written<'_>,
) -> Result<DomainPage, Box<Response>> {
    let failed = |error: OperatorError| Box::new(wire::failed(&error));
    let write = change::commit(
        (operator, parts),
        &IDENTIFIER_DOMAINS,
        written,
        |recorded, write| recorded.domain = Some(write.id),
        |call, write| {
            records::operator::domain_write(call, write.created, &write.key, Outcome::Success)
        },
    )
    .await?;
    let stored = seed::stored(&operator.store)
        .await
        .map_err(|error| failed(error.into()))?;
    operator.sources.replace(&stored);
    tracing::info!(
        system = &write.key,
        created = write.created,
        "an identifier domain is written"
    );
    match read_one(operator, write.id).await {
        Ok(Some(page)) => Ok(page),
        Ok(None) => Err(failed(OperatorError::Unadmitted("identifier domain"))),
        Err(error) => Err(failed(error)),
    }
}
