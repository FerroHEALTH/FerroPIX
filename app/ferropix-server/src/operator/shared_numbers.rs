// SPDX-FileCopyrightText: Cadasto B.V.
// SPDX-License-Identifier: BUSL-1.1

//! The numbers more persons hold than one number can belong to.
//!
//! `GET {base}/operator/persons/shared-numbers` lists them, each masked with
//! how many persons hold it, and the persons list filters on one. Such a number
//! joins nobody and queues no pair (`docs/architecture.md` §5.1), so this is
//! where a steward learns of it. The list names no person, so it records no
//! view. No specification governs it: our own design.

use axum::extract::Request;
use axum::response::Response;
use ferropix_operator_api::patient::Masked;
use ferropix_operator_api::persons::{SharedNumber, SharedNumberQuery, SharedNumbers};
use http::StatusCode;
use sqlx::{Postgres, QueryBuilder};
use uuid::Uuid;

use crate::operator::listing::Page;
use crate::operator::person::UTC;
use crate::operator::{Operator, OperatorError, domain_ref, opened, snapshot, wire};
use crate::outcome;
use crate::store::shared_number::holders;

/// Answers `GET {base}/operator/persons/shared-numbers`.
pub async fn list(operator: &Operator, request: Request) -> Response {
    let (parts, _body) = request.into_parts();
    let query: SharedNumberQuery = match wire::query(&parts) {
        Ok(query) => query,
        Err(refused) => return *refused,
    };
    match read(operator, Page::of(query.offset, query.limit)).await {
        Ok(numbers) => outcome::body(StatusCode::OK, &numbers, wire::JSON),
        Err(error) => wire::failed(&error),
    }
}

/// One number as the store holds it.
#[derive(sqlx::FromRow)]
struct Row {
    id: Uuid,
    domain_id: Uuid,
    system: String,
    name: String,
    kind: String,
    sealed: Option<Vec<u8>>,
    plain: Option<String>,
    persons: i64,
    noted_at: String,
}

/// Reads the page, the number the most persons hold first.
async fn read(operator: &Operator, page: Page) -> Result<SharedNumbers, OperatorError> {
    let mut snapshot = snapshot(&operator.store).await?;
    let total: i64 = sqlx::query_scalar("SELECT count(*) FROM pix.shared_number")
        .fetch_one(&mut *snapshot)
        .await?;
    let rows: Vec<Row> = sqlx::query_as(sqlx::AssertSqlSafe(format!(
        "SELECT s.id, d.id AS domain_id, d.system, d.name, d.kind,
                s.identifier_sealed AS sealed, s.identifier_value AS plain,
                (SELECT count(DISTINCT b.person_id) FROM {holders}
                 WHERE c.domain_id = s.domain_id
                   AND c.identifier_hmac = s.identifier_hmac) AS persons,
                to_char(s.noted_at AT TIME ZONE 'UTC', '{UTC}') AS noted_at
         FROM pix.shared_number s
         JOIN pix.identifier_domain d ON d.id = s.domain_id
         ORDER BY persons DESC, s.id LIMIT $1 OFFSET $2",
        holders = holders!()
    )))
    .bind(i64::from(page.limit))
    .bind(i64::from(page.offset))
    .fetch_all(&mut *snapshot)
    .await?;
    snapshot.commit().await?;
    let total = crate::operator::count(total);
    let next = page.next(rows.len(), total);
    let sealer = operator.store.sealer();
    let rows = rows
        .into_iter()
        .map(|row| {
            let value = opened(
                sealer,
                row.domain_id,
                row.sealed.as_deref(),
                row.plain.as_deref(),
            )?;
            Ok(SharedNumber {
                id: row.id.to_string(),
                domain: domain_ref(row.domain_id, row.system, row.name, &row.kind)?,
                last: Masked::of(value.expose()),
                persons: crate::operator::count(row.persons),
                noted_at: row.noted_at,
            })
        })
        .collect::<Result<_, OperatorError>>()?;
    Ok(SharedNumbers {
        total,
        offset: page.offset,
        next,
        rows,
    })
}

/// Pushes the subquery of the persons that hold the number `number`.
pub(super) fn push_holders(query: &mut QueryBuilder<Postgres>, number: Uuid) {
    query.push(concat!(
        "SELECT b.person_id FROM ",
        holders!(),
        "
         JOIN pix.shared_number s
             ON s.domain_id = c.domain_id AND s.identifier_hmac = c.identifier_hmac
         WHERE s.id = "
    ));
    query.push_bind(number);
}
