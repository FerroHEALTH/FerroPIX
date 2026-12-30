// SPDX-FileCopyrightText: Cadasto B.V.
// SPDX-License-Identifier: BUSL-1.1

//! The end of a PMIR subscription, and the messages of an erasure that wait for it then.
//!
//! A subscriber that ends its own is sent nothing from that moment on (PMIR 1.6.0
//! §2:3.94.4.5). When an administrator or an erasure ends one, the messages that tell of
//! an erasure go out first, since the subscriber holds a copy of what was erased (GDPR
//! Art. 19), and within seven days. They are deletions, which hold no demographics: the news
//! of a person who stays with other records is not sent to it, nor that of anybody else. One
//! that is `off` asked to be sent nothing, so it is sent nothing then either. Whoever is not told by a message is named to the administrator, who
//! tells them. No specification governs an end by anyone but the subscriber: our own design.

use std::collections::BTreeSet;
use std::time::Duration;

use sqlx::PgConnection;
use uuid::Uuid;

use crate::store::StoreError;

/// How long the messages of an erasure go on after somebody else ended the subscription: a
/// subscriber that is down over some free days is told still, and the administrator has the
/// time to tell one that is gone within the month of GDPR Art. 12(3).
const TIME: Duration = Duration::from_hours(7 * 24);

/// Who ends a subscription.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Ender<'a> {
    /// The client it belongs to, by its id.
    Client(&'a str),
    /// An administrator or an erasure, which end any.
    Administrator,
}

/// A subscription that was ended.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Ended {
    /// Its id.
    pub id: Uuid,
    /// The client it belonged to, when one was on record.
    pub client: Option<String>,
    /// Its channel endpoint, which can hold a credential.
    pub endpoint: String,
    /// The acts of erasure whose deletions go out to it still.
    pub telling: BTreeSet<Uuid>,
    /// Until when those go out, RFC 3339 UTC; `None` when there are none.
    pub until: Option<String>,
    /// The acts of erasure whose messages waited for it and are not sent, so that somebody
    /// has to tell it.
    pub untold: BTreeSet<Uuid>,
}

/// Ends the live subscription `id` for `by`, and returns `None` when there is none that is
/// `by`'s to end.
///
/// What waited for it is settled as abandoned, so its retention ends it, and its headers
/// go at once. When the deletions of an erasure go out first, they and the headers go at the
/// end of that ([`over`]).
///
/// # Errors
/// Returns [`StoreError::Query`] when a statement fails.
pub async fn end(
    connection: &mut PgConnection,
    id: Uuid,
    by: Ender<'_>,
) -> Result<Option<Ended>, StoreError> {
    let (any, client) = match by {
        Ender::Client(client) => (false, Some(client)),
        Ender::Administrator => (true, None),
    };
    let held: Option<(Option<String>, String, bool)> = sqlx::query_as(
        "SELECT client_id, endpoint, status IN ('active', 'error') FROM pix.subscription
         WHERE id = $1 AND deleted_at IS NULL AND ($2 OR client_id = $3) FOR UPDATE",
    )
    .bind(id)
    .bind(any)
    .bind(client)
    .fetch_optional(&mut *connection)
    .await?;
    let Some((client, endpoint, sent)) = held else {
        return Ok(None);
    };
    let acts: Vec<(Uuid, bool)> = sqlx::query_as(
        "SELECT DISTINCT erasure, news = 'deletion' FROM pix.outbox
         WHERE subscription_id = $1 AND erasure IS NOT NULL
           AND news <> 'other' AND delivered_at IS NULL AND abandoned_at IS NULL",
    )
    .bind(id)
    .fetch_all(&mut *connection)
    .await?;
    let (telling, untold): (Vec<_>, Vec<_>) = acts
        .into_iter()
        .partition(|(_, deletion)| any && sent && *deletion);
    // A message the subscriber refused for good is tried once more, as an enable does.
    sqlx::query(
        "UPDATE pix.outbox
         SET abandoned_at = CASE WHEN $2 AND erasure IS NOT NULL AND news = 'deletion'
                 THEN NULL ELSE now() END,
             next_at = CASE WHEN isfinite(next_at) THEN next_at ELSE now() END
         WHERE subscription_id = $1 AND delivered_at IS NULL AND abandoned_at IS NULL",
    )
    .bind(id)
    .bind(!telling.is_empty())
    .execute(&mut *connection)
    .await?;
    let until: Option<String> = sqlx::query_scalar(
        "UPDATE pix.subscription
         SET deleted_at = now(), status = 'off',
             headers_sealed = CASE WHEN $2 THEN headers_sealed END,
             key_id = CASE WHEN $2 THEN key_id END,
             ending_until = CASE WHEN $2 THEN now() + make_interval(secs => $3) END
         WHERE id = $1
         RETURNING to_char(ending_until AT TIME ZONE 'UTC', 'YYYY-MM-DD\"T\"HH24:MI:SS\"Z\"')",
    )
    .bind(id)
    .bind(!telling.is_empty())
    .bind(TIME.as_secs_f64())
    .fetch_one(connection)
    .await?;
    Ok(Some(Ended {
        id,
        client,
        endpoint,
        telling: telling.into_iter().map(|(act, _)| act).collect(),
        until,
        untold: untold.into_iter().map(|(act, _)| act).collect(),
    }))
}

/// The ended subscriptions whose sending is over, as `FROM` and `WHERE` over `s`: each
/// took all it was to be told, or its time is over.
pub(crate) const OVER: &str = "FROM pix.subscription s
     WHERE s.ending_until IS NOT NULL
       AND (s.ending_until <= now() OR NOT EXISTS (
            SELECT 1 FROM pix.outbox o WHERE o.subscription_id = s.id
              AND o.delivered_at IS NULL AND o.abandoned_at IS NULL))";

/// Stops the sending to one ended subscription that took all it was to be told, or whose
/// time is over, and returns it with the acts it was not told of; `None` when none is due.
///
/// Its headers go, and what still waits is abandoned. The caller records it in the same
/// transaction and asks again.
///
/// # Errors
/// Returns [`StoreError::Query`] when a statement fails.
pub async fn over(connection: &mut PgConnection) -> Result<Option<Ended>, StoreError> {
    let due: Option<(Uuid, Option<String>, String)> = sqlx::query_as(sqlx::AssertSqlSafe(format!(
        "SELECT s.id, s.client_id, s.endpoint {OVER}
         ORDER BY s.ending_until, s.id LIMIT 1 FOR UPDATE OF s SKIP LOCKED"
    )))
    .fetch_optional(&mut *connection)
    .await?;
    let Some((id, client, endpoint)) = due else {
        return Ok(None);
    };
    let left: Vec<Option<Uuid>> = sqlx::query_scalar(
        "UPDATE pix.outbox SET abandoned_at = now()
         WHERE subscription_id = $1 AND delivered_at IS NULL AND abandoned_at IS NULL
         RETURNING erasure",
    )
    .bind(id)
    .fetch_all(&mut *connection)
    .await?;
    sqlx::query(
        "UPDATE pix.subscription SET ending_until = NULL, headers_sealed = NULL, key_id = NULL
         WHERE id = $1",
    )
    .bind(id)
    .execute(connection)
    .await?;
    Ok(Some(Ended {
        id,
        client,
        endpoint,
        telling: BTreeSet::new(),
        until: None,
        untold: left.into_iter().flatten().collect(),
    }))
}
