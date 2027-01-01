// SPDX-FileCopyrightText: Cadasto B.V.
// SPDX-License-Identifier: BUSL-1.1

//! The holders an identifier had before its present one, and what was stored of them. No
//! specification governs this: our own design.

use std::collections::BTreeSet;

use sqlx::PgConnection;
use uuid::Uuid;

use super::periods::{Periods, start};
use super::{Holder, common};
use crate::feed::write::dead;
use crate::feed::{FeedError, store};
use crate::matching::conflict;
use crate::matching::subject::Subject;
use crate::store::demographics;
use crate::store::record::{Domain, RecordId};

/// A former holder.
#[derive(sqlx::FromRow)]
pub(super) struct Former {
    /// The record.
    pub(super) id: Uuid,
    /// Its head version.
    pub(super) head: i32,
    /// Its person.
    pub(super) person: Option<Uuid>,
    /// When it began, as [`crate::store::record::began`] reads it.
    pub(super) began: i64,
    /// The period held of it, `None` for a record that was removed.
    pub(super) period: Option<String>,
    /// Its demographics.
    pub(super) demographics: String,
    /// Whether an answer keeps a death on it.
    pub(super) death_kept: bool,
    /// Whether their patient died.
    pub(super) dead: bool,
}

impl Former {
    /// Returns what `fed`, which states `periods`, has in common with the holder.
    pub(super) fn in_common(
        &self,
        fed: &Subject,
        periods: Option<&Periods>,
    ) -> Result<Holder, FeedError> {
        let period = self.period.as_deref();
        let proves = period.is_some_and(|held| !start(held).is_empty());
        common(fed, periods, (&self.demographics, period), proves)
    }
}

/// Reads and locks the former holders of the identifier `own` in `domain`, the last one first.
pub(super) async fn former_holders(
    connection: &mut PgConnection,
    domain: &Domain,
    own: &[u8; 32],
) -> Result<Vec<Former>, FeedError> {
    sqlx::query_as(concat!(
        "SELECT r.id, r.head_version AS head,
                (SELECT l.person_id FROM pix.link l
                 WHERE l.record_id = r.id AND upper_inf(l.valid)) AS person,
                extract(epoch FROM r.created_at)::bigint AS began,
                CASE WHEN r.removed_at IS NULL THEN r.own_period END AS period,
                v.demographics::text, r.death_kept, ",
        dead!("v"),
        " AS dead
         FROM pix.source_record r
         JOIN pix.source_record_version v ON v.record_id = r.id AND v.version = r.head_version
         WHERE r.domain_id = $1 AND r.identifier_hmac = $2 AND r.former > 0
           AND r.active
         ORDER BY r.former
         FOR UPDATE OF r",
    ))
    .bind(domain.id.uuid())
    .bind(own.as_slice())
    .fetch_all(connection)
    .await
    .map_err(store)
}

/// Whether `fed` agrees with a stored version of one of the `former` holders, those of a
/// removed record too: it is then an earlier message about them that came late.
///
/// One without a full birth date agrees with nobody by itself, so its name decides: it is one of theirs
/// when it has their name and not that of the `present` holder (#1431).
pub(super) async fn was_said(
    connection: &mut PgConnection,
    former: &[Former],
    (fed, present): (&Subject, &str),
) -> Result<bool, FeedError> {
    if former.is_empty() {
        return Ok(false);
    }
    let present = Subject::from_patient(&demographics::patient(present)?, BTreeSet::new());
    let by_name = undated(fed) && !conflict::may_be_named(&present, fed);
    let records = former.iter().map(|one| one.id).collect();
    said_by(connection, records, (fed, by_name)).await
}

/// Whether `fed` states no full birth date.
pub(super) fn undated(fed: &Subject) -> bool {
    fed.birth.is_none_or(|birth| birth.day.is_none())
}

/// Whether `fed` agrees with a stored version of one of `records`, or, when it goes `by_name`,
/// has the name of one.
pub(super) async fn said_by(
    connection: &mut PgConnection,
    records: Vec<Uuid>,
    (fed, by_name): (&Subject, bool),
) -> Result<bool, FeedError> {
    for (_, theirs) in versions(connection, records).await? {
        if conflict::may_link_alone(&theirs, fed)
            || (by_name && conflict::may_be_named(&theirs, fed))
        {
            return Ok(true);
        }
    }
    Ok(false)
}

/// Returns the patient of each stored version of `records`, with the record.
pub(in crate::feed) async fn versions(
    connection: &mut PgConnection,
    records: Vec<Uuid>,
) -> Result<Vec<(RecordId, Subject)>, FeedError> {
    let versions: Vec<(Uuid, String)> = sqlx::query_as(
        "SELECT DISTINCT record_id, demographics::text FROM pix.source_record_version
         WHERE record_id = ANY($1)",
    )
    .bind(records)
    .fetch_all(connection)
    .await
    .map_err(store)?;
    let mut patients = Vec::with_capacity(versions.len());
    for (record, version) in versions {
        let patient = demographics::patient(&version)?;
        let subject = Subject::from_patient(&patient, BTreeSet::new());
        patients.push((RecordId::from_uuid(record), subject));
    }
    Ok(patients)
}
