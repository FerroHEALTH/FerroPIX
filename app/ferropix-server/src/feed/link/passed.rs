// SPDX-FileCopyrightText: Cadasto B.V.
// SPDX-License-Identifier: BUSL-1.1

//! The pair of the patient an identifier passed on to and the one who had it before
//! (#1374).
//!
//! A new name, sex or birth date makes one patient look like two, so the pair always
//! waits for a steward, whatever it scores. No specification governs this: our own
//! design.

use sqlx::PgConnection;
use uuid::Uuid;

use crate::feed::{Context, FeedError, Feeder, attempt};
use crate::matching::conflict::Conflict;
use crate::store::record::{self, RecordId};

use super::deterministic::held_for_review;
use super::merge::candidates;
use super::{Head, Linked, Me, Other, Own, open_person, store};

/// Returns the records of the other patients who have or had the identifier `record` is
/// fed under.
pub(in crate::feed) async fn holders(
    connection: &mut PgConnection,
    record: RecordId,
) -> Result<Vec<RecordId>, FeedError> {
    let holders: Vec<Uuid> = sqlx::query_scalar(
        "SELECT o.id FROM pix.source_record r
         JOIN pix.source_record o
           ON o.domain_id = r.domain_id AND o.identifier_hmac = r.identifier_hmac
         WHERE r.id = $1 AND o.id <> r.id",
    )
    .bind(record.uuid())
    .fetch_all(connection)
    .await
    .map_err(store)?;
    Ok(holders.into_iter().map(RecordId::from_uuid).collect())
}

/// Records that the identifier of `me`, a new record that is `linked`, was that of the
/// record `from`: whose record a later message means is asked
/// ([`crate::feed::whose`]), and the two are a pair for a steward, unless they are in one
/// person. Returns whether the record before is in one, which one that was removed is not.
pub(in crate::feed) async fn on(
    connection: &mut PgConnection,
    feeder: &Feeder,
    me: &Me<'_>,
    from: RecordId,
    (linked, context): (&mut Linked, &Context),
) -> Result<bool, FeedError> {
    sqlx::query("UPDATE pix.source_record SET reissued = true WHERE id = $1")
        .bind(me.record.uuid())
        .execute(&mut *connection)
        .await
        .map_err(store)?;
    let Some(person) = open_person(&mut *connection, from).await? else {
        return Ok(false);
    };
    if linked.person == Some(person) {
        return Ok(true);
    }
    let domains = record::domains(&mut *connection).await?;
    let keys = feeder.store.sealer();
    let (subject, _, version) = attempt::current(&mut *connection, keys, from, &domains).await?;
    let other = Other {
        record: from,
        head: Head::Read(version),
        person,
        subject,
        contradicts: false,
        shares: Vec::new(),
        own: Own::Unsaid,
    };
    let mut conflicts = other.conflicts(me);
    conflicts.insert(0, Conflict::NumberPassedOn);
    let scored = held_for_review(feeder, me, &other, conflicts);
    let written = candidates(connection, me, &[(&other, scored)], context).await?;
    linked.candidates.retain(|known| !written.contains(known));
    linked.candidates.extend(written);
    Ok(true)
}
