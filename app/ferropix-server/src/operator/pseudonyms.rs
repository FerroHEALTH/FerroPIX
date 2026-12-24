// SPDX-FileCopyrightText: Cadasto B.V.
// SPDX-License-Identifier: BUSL-1.1

//! The pseudonymisation domains and the pseudonyms.
//!
//! - `GET {base}/operator/pseudonym-domains` lists every domain with its
//!   counts, retired ones included, and `GET
//!   {base}/operator/pseudonym-domains/{id}` is one with the pseudonyms
//!   minted and re-pointed by a merge this month and its latest
//!   resolutions; neither names a person or a pseudonym, so neither writes
//!   an audit record.
//! - Behind the administrator scope, `POST {base}/operator/pseudonym-domains`
//!   adds a domain whose namespace no identifier domain holds, and `PATCH
//!   {base}/operator/pseudonym-domains/{id}` renames one, names another
//!   consumer or retires it; a retired domain stays retired. Each write is a
//!   `pseudonym-domain-create` or `pseudonym-domain-update` steward action
//!   with its record, in one transaction.
//! - `POST {base}/operator/pseudonyms` mints a person's pseudonym in a
//!   domain when its survivor has none: a `pseudonym-mint` action and a BALP
//!   Create record, and the answer says whether it minted, never the value.
//! - `POST {base}/operator/pseudonyms/resolve` answers the person a
//!   pseudonym resolves to, through the merge chain, with the steward's
//!   reason: a `pseudonym-resolve` action and a BALP disclosure record
//!   (BALP 1.1.4 §3:5.7.7), committed before the answer leaves.
//!
//! No log line, span or error carries a pseudonym or a reason. No
//! specification governs these routes: our own design.

use crate::outcome;
use std::sync::Arc;

use axum::extract::Request;
use axum::response::Response;
use axum::routing::{MethodFilter, MethodRouter, on};
use ferropix_operator_api::pseudonym::{
    LATEST, MAX_REASON, Mint, Minted, NewPseudonymDomain, PseudonymDomain, PseudonymDomainChange,
    PseudonymDomainPage, PseudonymDomains, Resolution, ResolutionEntry, Resolve,
};
use http::{Method, StatusCode};
use ihe_atna::balp::Outcome;
use sqlx::{Postgres, Transaction};
use uuid::Uuid;

use crate::audit::records::{self, operator::Disclosed};
use crate::auth::table::Route;
use crate::config::section::domain::is_system;
use crate::config::section::pseudonym::Clients;
use crate::operator::{
    Operator, OperatorError, Recorded, change, count, record_action, snapshot, wire,
};
use crate::problem::{self, Kind};
use crate::store::pseudonym;
use crate::store::record::PersonId;

/// The detail of an id that names no pseudonymisation domain.
pub const NO_SUCH_DOMAIN: &str = "no pseudonymisation domain has this id";

/// The detail of a domain write whose fields do not hold.
pub const NOT_A_DOMAIN: &str = "a pseudonymisation domain names an absolute URI as its namespace and a name, and each consumer once, none blank";

/// The detail of a change that gives one of the two lists of clients.
pub const ONE_LIST: &str = "a change gives consumer_client_ids and reader_client_ids together, since they take the place of both";

/// The detail of a namespace another domain holds.
pub const NAMESPACE_TAKEN: &str =
    "another pseudonymisation domain or an identifier domain holds this namespace";

/// The detail of a change to, or a mint in, a retired domain.
pub const RETIRED: &str = "the pseudonymisation domain is retired: it mints nothing";

/// The detail of a write or a resolution without a reason.
pub const NO_REASON: &str = "the request states its reason, in at most 500 characters";

/// The detail of a person id that names no person.
pub const NO_SUCH_PERSON: &str = "no person has this id";

/// The detail of a pseudonym that resolves to no person.
pub const NOT_RESOLVED: &str = "no unretired pseudonymisation domain holds this pseudonym";

/// The columns of one domain row, each timestamp RFC 3339 UTC.
const COLUMNS: &str = "d.id, d.namespace, d.name, d.consumer_client_ids, d.reader_client_ids,
     to_char(d.created_at AT TIME ZONE 'UTC', 'YYYY-MM-DD\"T\"HH24:MI:SS\"Z\"') AS created_at,
     to_char(d.retired_at AT TIME ZONE 'UTC', 'YYYY-MM-DD\"T\"HH24:MI:SS\"Z\"') AS retired_at,
     (SELECT count(*) FROM pix.pseudonym p WHERE p.domain_id = d.id) AS pseudonyms,
     (SELECT count(*) FROM pix.steward_action a
      WHERE a.pseudonym_domain_id = d.id AND a.kind = 'pseudonym-resolve'
        AND a.at >= now() - interval '30 days') AS resolutions,
     (SELECT a.actor FROM pix.steward_action a
      WHERE a.pseudonym_domain_id = d.id AND a.kind = 'pseudonym-domain-create'
      ORDER BY a.at LIMIT 1) AS created_by";

/// One domain as the store holds it.
#[derive(sqlx::FromRow)]
struct DomainRow {
    id: Uuid,
    namespace: String,
    name: String,
    consumer_client_ids: Vec<String>,
    reader_client_ids: Vec<String>,
    created_at: String,
    retired_at: Option<String>,
    pseudonyms: i64,
    resolutions: i64,
    created_by: Option<String>,
}

impl From<DomainRow> for PseudonymDomain {
    fn from(row: DomainRow) -> Self {
        Self {
            id: row.id.to_string(),
            namespace: row.namespace,
            name: row.name,
            consumer_client_ids: row.consumer_client_ids,
            reader_client_ids: row.reader_client_ids,
            created_at: row.created_at,
            retired_at: row.retired_at,
            pseudonyms: count(row.pseudonyms),
            resolutions_30d: count(row.resolutions),
            created_by: row.created_by,
        }
    }
}

/// Returns the handler of `route` when it is a route of this module, under
/// `filter`.
#[must_use]
pub fn handler(
    route: &Route,
    filter: MethodFilter,
    operator: &Arc<Operator>,
) -> Option<MethodRouter> {
    let operator = Arc::clone(operator);
    let handler = match (route.method.clone(), route.path) {
        (Method::GET, "/operator/pseudonym-domains") => on(filter, move || {
            let operator = Arc::clone(&operator);
            async move { list(&operator).await }
        }),
        (Method::GET, "/operator/pseudonym-domains/{id}") => on(filter, move |request: Request| {
            let operator = Arc::clone(&operator);
            async move { one(&operator, request).await }
        }),
        (Method::POST, "/operator/pseudonym-domains") => on(filter, move |request: Request| {
            let operator = Arc::clone(&operator);
            async move { create(&operator, request).await }
        }),
        (Method::PATCH, "/operator/pseudonym-domains/{id}") => {
            on(filter, move |request: Request| {
                let operator = Arc::clone(&operator);
                async move { update(&operator, request).await }
            })
        }
        (Method::POST, "/operator/pseudonyms") => on(filter, move |request: Request| {
            let operator = Arc::clone(&operator);
            async move { mint(&operator, request).await }
        }),
        (Method::POST, "/operator/pseudonyms/resolve") => on(filter, move |request: Request| {
            let operator = Arc::clone(&operator);
            async move { resolve(&operator, request).await }
        }),
        _ => return None,
    };
    Some(handler)
}

/// Answers the listing of the pseudonymisation domains.
pub async fn list(operator: &Operator) -> Response {
    let rows: Result<Vec<DomainRow>, sqlx::Error> = sqlx::query_as(sqlx::AssertSqlSafe(format!(
        "SELECT {COLUMNS} FROM pix.pseudonym_domain d ORDER BY d.namespace"
    )))
    .fetch_all(operator.store.pool())
    .await;
    match rows {
        Ok(rows) => outcome::body(
            StatusCode::OK,
            &PseudonymDomains {
                domains: rows.into_iter().map(PseudonymDomain::from).collect(),
            },
            wire::JSON,
        ),
        Err(error) => wire::failed(&error.into()),
    }
}

/// Answers one pseudonymisation domain with its month and its latest
/// resolutions.
pub async fn one(operator: &Operator, request: Request) -> Response {
    let (parts, _body) = request.into_parts();
    let Some(id) = wire::path_id(&parts) else {
        return problem::refuse(Kind::NotFound, NO_SUCH_DOMAIN);
    };
    match read_page(operator, id).await {
        Ok(Some(page)) => outcome::body(StatusCode::OK, &page, wire::JSON),
        Ok(None) => problem::refuse(Kind::NotFound, NO_SUCH_DOMAIN),
        Err(error) => wire::failed(&error),
    }
}

/// Reads the page of the domain `id` in one snapshot, `None` when the
/// store holds none.
async fn read_page(
    operator: &Operator,
    id: Uuid,
) -> Result<Option<PseudonymDomainPage>, OperatorError> {
    let mut snapshot = snapshot(&operator.store).await?;
    let row: Option<DomainRow> = sqlx::query_as(sqlx::AssertSqlSafe(format!(
        "SELECT {COLUMNS} FROM pix.pseudonym_domain d WHERE d.id = $1"
    )))
    .bind(id)
    .fetch_optional(&mut *snapshot)
    .await?;
    let Some(row) = row else {
        return Ok(None);
    };
    let (added, repointed): (i64, i64) = sqlx::query_as(
        "SELECT
             (SELECT count(*) FROM pix.pseudonym
              WHERE domain_id = $1
                AND minted_at >= date_trunc('month', now() AT TIME ZONE 'UTC') AT TIME ZONE 'UTC'),
             (SELECT count(*) FROM pix.pseudonym p JOIN pix.merge m ON m.merged_id = p.person_id
              WHERE p.domain_id = $1 AND m.reverted_at IS NULL
                AND m.made_at >= date_trunc('month', now() AT TIME ZONE 'UTC') AT TIME ZONE 'UTC')",
    )
    .bind(id)
    .fetch_one(&mut *snapshot)
    .await?;
    let limit = i64::try_from(LATEST).map_err(|_overflow| OperatorError::Unadmitted("limit"))?;
    let latest: Vec<(String, String, Option<String>)> = sqlx::query_as(
        "SELECT to_char(at AT TIME ZONE 'UTC', 'YYYY-MM-DD\"T\"HH24:MI:SS\"Z\"'), actor, reason
         FROM pix.steward_action
         WHERE pseudonym_domain_id = $1 AND kind = 'pseudonym-resolve'
         ORDER BY at DESC, id DESC LIMIT $2",
    )
    .bind(id)
    .bind(limit)
    .fetch_all(&mut *snapshot)
    .await?;
    snapshot.commit().await?;
    Ok(Some(PseudonymDomainPage {
        domain: PseudonymDomain::from(row),
        added_this_month: count(added),
        repointed_this_month: count(repointed),
        latest: latest
            .into_iter()
            .map(|(at, actor, reason)| {
                // NOTE: no specification governs this: our own design; a resolution is refused
                // without a reason, so a row without one is a store the API did not write.
                let reason = reason.ok_or(OperatorError::Unadmitted("resolution reason"))?;
                Ok(ResolutionEntry { at, actor, reason })
            })
            .collect::<Result<_, OperatorError>>()?,
    }))
}

/// Reads the domain `id`, `None` when the store holds none.
async fn read_one(operator: &Operator, id: Uuid) -> Result<Option<PseudonymDomain>, OperatorError> {
    let row: Option<DomainRow> = sqlx::query_as(sqlx::AssertSqlSafe(format!(
        "SELECT {COLUMNS} FROM pix.pseudonym_domain d WHERE d.id = $1"
    )))
    .bind(id)
    .fetch_optional(operator.store.pool())
    .await?;
    Ok(row.map(PseudonymDomain::from))
}

/// Returns whether `text` is a written reason within the bound.
fn reasoned(text: &str) -> bool {
    let text = text.trim();
    !text.is_empty() && text.chars().count() <= MAX_REASON
}

/// Answers `POST {base}/operator/pseudonym-domains`.
pub async fn create(operator: &Operator, request: Request) -> Response {
    let (parts, body) = request.into_parts();
    let (new, _bytes) = match wire::posted::<NewPseudonymDomain>(&parts, body).await {
        Ok(read) => read,
        Err(refused) => return *refused,
    };
    let clients = Clients::named(&new.consumer_client_ids, &new.reader_client_ids);
    let named = is_system(&new.namespace) && !new.name.trim().is_empty();
    let Some(clients) = clients.filter(|_| named) else {
        return problem::refuse(Kind::InvalidRequest, NOT_A_DOMAIN);
    };
    if new
        .reason
        .as_deref()
        .is_some_and(|reason| !reasoned(reason))
    {
        return problem::refuse(Kind::ReasonRequired, NO_REASON);
    }
    let written = change::insert(
        operator,
        &PSEUDONYM_DOMAINS,
        sqlx::query_scalar(
            "INSERT INTO pix.pseudonym_domain (namespace, name, consumer_client_ids, reader_client_ids)
             SELECT $1, $2, $3, $4
             WHERE NOT EXISTS (SELECT 1 FROM pix.identifier_domain WHERE system = $1)
             ON CONFLICT (namespace) DO NOTHING
             RETURNING id",
        )
        .bind(&new.namespace)
        .bind(new.name.trim())
        .bind(clients.consumers)
        .bind(clients.readers),
        (&new.namespace, new.reason.as_deref()),
    )
    .await;
    match finish(operator, &parts, written).await {
        Ok(domain) => outcome::body(StatusCode::CREATED, &domain, wire::JSON),
        Err(refused) => *refused,
    }
}

/// Answers `PATCH {base}/operator/pseudonym-domains/{id}`.
pub async fn update(operator: &Operator, request: Request) -> Response {
    let (parts, id, change) =
        match change::requested::<PseudonymDomainChange>(request, NO_SUCH_DOMAIN).await {
            Ok(requested) => requested,
            Err(refused) => return *refused,
        };
    if !reasoned(&change.reason) {
        return problem::refuse(Kind::ReasonRequired, NO_REASON);
    }
    // The two lists take the place of both, so no client is left in each.
    let clients = match (&change.consumer_client_ids, &change.reader_client_ids) {
        (None, None) => None,
        (Some(consumers), Some(readers)) => match Clients::named(consumers, readers) {
            Some(clients) => Some(clients),
            None => return problem::refuse(Kind::InvalidRequest, NOT_A_DOMAIN),
        },
        _ => return problem::refuse(Kind::InvalidRequest, ONE_LIST),
    };
    if change::blank(change.name.as_deref()) {
        return problem::refuse(Kind::InvalidRequest, NOT_A_DOMAIN);
    }
    let (consumers, readers) = clients
        .map(|clients| (clients.consumers, clients.readers))
        .unzip();
    let update = sqlx::query(
        "UPDATE pix.pseudonym_domain
         SET name = coalesce($2, name),
             consumer_client_ids = coalesce($3, consumer_client_ids),
             reader_client_ids = coalesce($4, reader_client_ids),
             retired_at = CASE WHEN $5 THEN now() ELSE retired_at END
         WHERE id = $1",
    )
    .bind(id)
    .bind(change.name.as_deref().map(str::trim))
    .bind(consumers)
    .bind(readers)
    .bind(change.retire);
    let written = change::change(
        operator,
        &PSEUDONYM_DOMAINS,
        (id, change.reason.as_str()),
        update,
    )
    .await;
    match finish(operator, &parts, written).await {
        Ok(domain) => outcome::body(StatusCode::OK, &domain, wire::JSON),
        Err(refused) => *refused,
    }
}

/// The statements and the refusals of a write of a pseudonymisation domain.
const PSEUDONYM_DOMAINS: change::Domains = change::Domains {
    lock: "SELECT namespace, retired_at IS NOT NULL FROM pix.pseudonym_domain
             WHERE id = $1 FOR UPDATE",
    taken: NAMESPACE_TAKEN,
    missing: NO_SUCH_DOMAIN,
    retired: RETIRED,
    actions: ("pseudonym-domain-create", "pseudonym-domain-update"),
};

/// Writes the steward action and the record of `write` in its open
/// `transaction`, commits it and reads the domain back.
async fn finish(
    operator: &Operator,
    parts: &http::request::Parts,
    written: change::Written<'_>,
) -> Result<PseudonymDomain, Box<Response>> {
    let failed = |error: OperatorError| Box::new(wire::failed(&error));
    let write = change::commit(
        (operator, parts),
        &PSEUDONYM_DOMAINS,
        written,
        |recorded, write| recorded.pseudonym_domain = Some(write.id),
        |call, write| {
            records::operator::pseudonym_domain_write(
                call,
                write.created,
                &write.key,
                Outcome::Success,
            )
        },
    )
    .await?;
    tracing::info!(
        namespace = &write.key,
        created = write.created,
        "a pseudonymisation domain is written"
    );
    match read_one(operator, write.id).await {
        Ok(Some(domain)) => Ok(domain),
        Ok(None) => Err(failed(OperatorError::Unadmitted("pseudonymisation domain"))),
        Err(error) => Err(failed(error)),
    }
}

/// Answers `POST {base}/operator/pseudonyms`: the survivor's pseudonym in
/// the domain, minted when it has none.
pub async fn mint(operator: &Operator, request: Request) -> Response {
    let (parts, body) = request.into_parts();
    let (asked, _bytes) = match wire::posted::<Mint>(&parts, body).await {
        Ok(read) => read,
        Err(refused) => return *refused,
    };
    let Some(domain) = wire::uuid(&asked.domain) else {
        return problem::refuse(Kind::NotFound, NO_SUCH_DOMAIN);
    };
    let Some(person) = wire::uuid(&asked.person) else {
        return problem::refuse(Kind::NotFound, NO_SUCH_PERSON);
    };
    let outcome = async {
        let mut transaction = operator.store.pool().begin().await?;
        let retired: Option<bool> = sqlx::query_scalar(
            "SELECT retired_at IS NOT NULL FROM pix.pseudonym_domain WHERE id = $1",
        )
        .bind(domain)
        .fetch_optional(&mut *transaction)
        .await?;
        let Some(retired) = retired else {
            return Ok(Minting::NoDomain);
        };
        if retired {
            return Ok(Minting::Retired);
        }
        let Some(survivor) = survivor(&mut transaction, person).await? else {
            return Ok(Minting::NoPerson);
        };
        let resolved = pseudonym::resolve(&mut transaction, survivor, domain, true).await?;
        let minted = resolved.is_some_and(|resolved| resolved.minted);
        Ok::<_, OperatorError>(Minting::Done(transaction, survivor, minted))
    }
    .await;
    let (mut transaction, survivor, minted) = match outcome {
        Ok(Minting::Done(transaction, survivor, minted)) => (transaction, survivor, minted),
        Ok(Minting::NoDomain) => return problem::refuse(Kind::NotFound, NO_SUCH_DOMAIN),
        Ok(Minting::Retired) => {
            return problem::refuse(Kind::Retired, RETIRED);
        }
        Ok(Minting::NoPerson) => {
            return problem::refuse(Kind::NotFound, NO_SUCH_PERSON);
        }
        Err(error) => return wire::failed(&error),
    };
    let mut exchanges = Vec::new();
    if minted {
        let recorded = Recorded {
            kind: "pseudonym-mint",
            actor: wire::actor(&parts),
            person: Some(survivor.uuid()),
            pseudonym_domain: Some(domain),
            request_id: wire::request_id(&parts),
            ..Recorded::default()
        };
        if let Err(error) = record_action(&mut *transaction, &recorded).await {
            return wire::failed(&error);
        }
        let namespace: Result<String, sqlx::Error> =
            sqlx::query_scalar("SELECT namespace FROM pix.pseudonym_domain WHERE id = $1")
                .bind(domain)
                .fetch_one(&mut *transaction)
                .await;
        let namespace = match namespace {
            Ok(namespace) => namespace,
            Err(error) => return wire::failed(&error.into()),
        };
        let call = records::Call::of_request(&parts, &operator.endpoint);
        let exchange = records::pseudonym_minted(
            &call,
            &format!("Patient/{}", survivor.uuid()),
            &namespace,
            Outcome::Success,
        );
        exchanges.push(exchange);
    }
    if let Err(refused) = wire::commit(operator, transaction, &exchanges).await {
        return *refused;
    }
    outcome::body(
        StatusCode::OK,
        &Minted {
            person: survivor.uuid().to_string(),
            domain: domain.to_string(),
            created: minted,
        },
        wire::JSON,
    )
}

/// What a mint found.
enum Minting {
    /// No domain has the id.
    NoDomain,
    /// The domain is retired.
    Retired,
    /// No person has the id.
    NoPerson,
    /// The survivor's pseudonym is held, minted by this request or not.
    Done(Transaction<'static, Postgres>, PersonId, bool),
}

/// Returns the active survivor of the person `person`, `None` when no person
/// has the id.
async fn survivor(
    transaction: &mut Transaction<'static, Postgres>,
    person: Uuid,
) -> Result<Option<PersonId>, OperatorError> {
    let found = crate::pdqm::patient::persons(&mut *transaction, &[person]).await?;
    Ok(found
        .get(&person)
        .map(|person| PersonId::from_uuid(person.survivor.unwrap_or(person.id))))
}

/// Answers `POST {base}/operator/pseudonyms/resolve`: the person a pseudonym
/// resolves to, disclosed with the steward's reason.
pub async fn resolve(operator: &Operator, request: Request) -> Response {
    let (parts, body) = request.into_parts();
    let (asked, _bytes) = match wire::posted::<Resolve>(&parts, body).await {
        Ok(read) => read,
        Err(refused) => return *refused,
    };
    if !reasoned(&asked.reason) {
        return problem::refuse(Kind::ReasonRequired, NO_REASON);
    }
    let Some(value) = wire::uuid(asked.pseudonym.trim()) else {
        return problem::refuse(Kind::NotFound, NOT_RESOLVED);
    };
    let outcome = async {
        let mut transaction = operator.store.pool().begin().await?;
        let found = pseudonym::reverse(&mut transaction, &asked.namespace, value).await?;
        let domain: Option<Uuid> =
            sqlx::query_scalar("SELECT id FROM pix.pseudonym_domain WHERE namespace = $1")
                .bind(&asked.namespace)
                .fetch_optional(&mut *transaction)
                .await?;
        Ok::<_, OperatorError>((transaction, found, domain))
    }
    .await;
    let (mut transaction, person, domain) = match outcome {
        Ok((transaction, Some(person), domain)) => (transaction, person, domain),
        Ok((_, None, _)) => return problem::refuse(Kind::NotFound, NOT_RESOLVED),
        Err(error) => return wire::failed(&error),
    };
    let reason = asked.reason.trim();
    let recorded = Recorded {
        kind: "pseudonym-resolve",
        actor: wire::actor(&parts),
        person: Some(person.uuid()),
        pseudonym_domain: domain,
        reason: Some(reason.to_owned()),
        request_id: wire::request_id(&parts),
        ..Recorded::default()
    };
    let action = match record_action(&mut *transaction, &recorded).await {
        Ok(action) => action,
        Err(error) => return wire::failed(&error),
    };
    let call = records::Call::of_request(&parts, &operator.endpoint);
    let exchange = records::operator::disclosure(
        &call,
        &format!("Patient/{}", person.uuid()),
        Disclosed {
            kind: "pseudonym-resolution",
            system: &asked.namespace,
            reason,
        },
        Outcome::Success,
    );
    if let Err(refused) = wire::commit(operator, transaction, &[exchange]).await {
        return *refused;
    }
    outcome::body(
        StatusCode::OK,
        &Resolution {
            person: person.uuid().to_string(),
            action: action.to_string(),
        },
        wire::JSON,
    )
}
