// SPDX-FileCopyrightText: Cadasto B.V.
// SPDX-License-Identifier: BUSL-1.1

//! What a merge took from the person merged, and how an undo gives it back
//! (`docs/architecture.md` §4.3).
//!
//! A merge takes each open record of the person with a link on the survivor,
//! and a Source's merge also the record it subsumed, which has no link while
//! it is replaced (PIXm 3.1.0 §2:3.104.4.2.3). An undo gives both back. The
//! message of a Source's merge is a version of the subsumed record, and an
//! ADT^A40 states the survivor in it (ITI TF-2 §3.8.4.2), so the undo writes
//! the version from before the merge again.
//!
//! What a Source stated after the merge stands: a record it removed, or
//! merged once more, is not given back. PMIR 1.6.0 §2:3.93.4.1.3 leaves the
//! undo to local policy: these rules are our own design.

use sqlx::PgConnection;
use uuid::Uuid;

use crate::feed::announce::{self, Change};
use crate::feed::attempt::current;
use crate::feed::write::{self, Subjects, packed};
use crate::feed::{Context, FeedError};
use crate::matching::blocking::Phonetic;
use crate::matching::features::FEATURES_VERSION;
use crate::store::record::{self, Blocks, Channel, PersonId, RecordId};
use crate::store::{Store, StoreError};

/// The actor of an undo the server completes on its own.
const SERVER: &str = "ferropix";

/// Whether an undo gives the record `r` of the effect `e` back.
macro_rules! returns {
    () => {
        "(r.removed_at IS NULL AND CASE WHEN e.replaced_by IS NULL THEN r.active
          ELSE r.replaced_by IS NOT DISTINCT FROM e.replaced_by END)"
    };
}

/// One record a merge took.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Effect {
    /// The record.
    record: RecordId,
    /// The person it was in.
    from: PersonId,
    /// For a record the Source subsumed, its version before the merge.
    before: Option<i32>,
}

/// Keeps that `merge` took the record `subsumed`, whose link the action
/// `action` closed, with its version `before` the merge message, `kept`
/// being the record that replaced it.
pub(super) async fn keep_subsumed(
    connection: &mut PgConnection,
    merge: Uuid,
    (subsumed, action, before): (RecordId, Uuid, i32),
    kept: RecordId,
) -> Result<(), FeedError> {
    let written = sqlx::query(
        "INSERT INTO pix.merge_effect
             (merge_id, record_id, from_person, link_closed, replaced_by, version_before)
         SELECT $1, l.record_id, l.person_id, l.id, $4, $5
         FROM pix.link l WHERE l.record_id = $2 AND l.ended_by_action = $3",
    )
    .bind(merge)
    .bind(subsumed.uuid())
    .bind(action)
    .bind(kept.uuid())
    .bind(before)
    .execute(&mut *connection)
    .await
    .map_err(StoreError::from)?;
    one(&written)
}

/// Refuses with [`FeedError::Contention`] a statement that did not change
/// exactly one row: a concurrent transaction moved what it names.
fn one(written: &sqlx::postgres::PgQueryResult) -> Result<(), FeedError> {
    if written.rows_affected() == 1 {
        Ok(())
    } else {
        Err(FeedError::Contention)
    }
}

/// Returns every record `merge` took, whether an undo gives it back or not.
pub(super) async fn taken(
    connection: &mut PgConnection,
    merge: Uuid,
) -> Result<Vec<Uuid>, sqlx::Error> {
    sqlx::query_scalar("SELECT record_id FROM pix.merge_effect WHERE merge_id = $1")
        .bind(merge)
        .fetch_all(&mut *connection)
        .await
}

/// Returns the records an undo of `merge` gives back, in id order.
pub(super) async fn returning(
    connection: &mut PgConnection,
    merge: Uuid,
) -> Result<Vec<Effect>, sqlx::Error> {
    let rows: Vec<(Uuid, Uuid, Option<i32>)> = sqlx::query_as(concat!(
        "SELECT e.record_id, e.from_person, e.version_before
         FROM pix.merge_effect e JOIN pix.source_record r ON r.id = e.record_id
         WHERE e.merge_id = $1 AND ",
        returns!(),
        " ORDER BY e.record_id"
    ))
    .bind(merge)
    .fetch_all(&mut *connection)
    .await?;
    Ok(rows
        .into_iter()
        .map(|(record, from, before)| Effect {
            record: RecordId::from_uuid(record),
            from: PersonId::from_uuid(from),
            before,
        })
        .collect())
}

/// Returns the merge that took `record` last and stands, or `None` when none
/// did.
pub(super) async fn standing(
    connection: &mut PgConnection,
    record: RecordId,
) -> Result<Option<Uuid>, StoreError> {
    Ok(sqlx::query_scalar(
        "SELECT m.id FROM pix.merge_effect e JOIN pix.merge m ON m.id = e.merge_id
         WHERE e.record_id = $1 AND m.reverted_at IS NULL
         ORDER BY m.made_at DESC, m.id DESC LIMIT 1",
    )
    .bind(record.uuid())
    .fetch_optional(&mut *connection)
    .await?)
}

/// What a Source is told when it feeds a number that `merge` holds: which
/// merge it is and who can undo it, since the feed cannot.
pub(crate) fn advice(merge: Uuid) -> String {
    format!(
        "the identifier was merged into another and takes no revision; \
         a data steward can undo the merge {merge}"
    )
}

/// The records an undo of a merge moves and the ones it leaves.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Records {
    /// The records given back to the person merged.
    pub back: Vec<Uuid>,
    /// The records that stay: those that joined the survivor since the
    /// merge, and those the Source merged once more since.
    pub stay: Vec<Uuid>,
}

/// Reads which records an undo of `merge` moves and which it leaves.
///
/// # Errors
///
/// Returns the driver's error when a statement fails.
pub async fn records(connection: &mut PgConnection, merge: Uuid) -> Result<Records, sqlx::Error> {
    let back = returning(connection, merge)
        .await?
        .iter()
        .map(|effect| effect.record.uuid())
        .collect();
    let stay = sqlx::query_scalar(concat!(
        "SELECT e.record_id AS id
         FROM pix.merge_effect e JOIN pix.source_record r ON r.id = e.record_id
         WHERE e.merge_id = $1 AND r.removed_at IS NULL AND NOT ",
        returns!(),
        " UNION
         SELECT l.record_id
         FROM pix.merge m
         JOIN pix.link l ON l.person_id = m.survivor_id AND upper_inf(l.valid)
         WHERE m.id = $1 AND lower(l.valid) > m.made_at
           AND NOT EXISTS (SELECT 1 FROM pix.merge_effect e
                           WHERE e.merge_id = m.id AND e.record_id = l.record_id)
           AND NOT EXISTS (SELECT 1 FROM pix.link b
                           WHERE b.record_id = l.record_id AND b.person_id = m.survivor_id
                             AND lower(b.valid) <= m.made_at)
         ORDER BY id"
    ))
    .bind(merge)
    .fetch_all(&mut *connection)
    .await?;
    Ok(Records { back, stay })
}

/// Gives each of `effects` back to the person it was in, the links on
/// `survivor` closed by `action`, and returns how many records moved.
///
/// The caller holds the records and both persons.
pub(super) async fn give_back(
    connection: &mut PgConnection,
    store: &Store,
    effects: &[Effect],
    (survivor, action): (PersonId, Uuid),
    context: &Context,
) -> Result<u64, FeedError> {
    for effect in effects {
        match effect.before {
            Some(before) => {
                reinstate(connection, store, (effect.record, before), context).await?;
            }
            None => close(connection, effect.record, survivor, action).await?,
        }
        sqlx::query(
            "WITH block AS (UPDATE pix.record_block SET person_id = $2 WHERE record_id = $1)
             INSERT INTO pix.link (record_id, person_id, kind, valid, made_by)
             VALUES ($1, $2, 'steward', tstzrange(clock_timestamp(), NULL), $3)",
        )
        .bind(effect.record.uuid())
        .bind(effect.from.uuid())
        .bind(&context.actor)
        .execute(&mut *connection)
        .await
        .map_err(StoreError::from)?;
    }
    Ok(u64::try_from(effects.len()).unwrap_or(u64::MAX))
}

/// Closes the open link of `record` on `survivor`, ended by `action`.
async fn close(
    connection: &mut PgConnection,
    record: RecordId,
    survivor: PersonId,
    action: Uuid,
) -> Result<(), FeedError> {
    let closed = sqlx::query(
        "UPDATE pix.link
         SET valid = tstzrange(lower(valid), clock_timestamp()), ended_by_action = $3
         WHERE record_id = $1 AND person_id = $2 AND upper_inf(valid)",
    )
    .bind(record.uuid())
    .bind(survivor.uuid())
    .bind(action)
    .execute(&mut *connection)
    .await
    .map_err(StoreError::from)?;
    one(&closed)
}

/// Makes the subsumed `record` stand on its own again: active, replaced by
/// none, its version `before` the merge written as its next.
async fn reinstate(
    connection: &mut PgConnection,
    store: &Store,
    (record, before): (RecordId, i32),
    context: &Context,
) -> Result<(), FeedError> {
    let reinstated = sqlx::query(
        "WITH written AS (
             INSERT INTO pix.source_record_version
                 (record_id, version, demographics, channel, request_id)
             SELECT r.id, r.head_version + 1, v.demographics, v.channel, $3
             FROM pix.source_record r
             JOIN pix.source_record_version v ON v.record_id = r.id AND v.version = $2
             WHERE r.id = $1 AND NOT r.active
             RETURNING record_id, version
         ), carried AS (
             INSERT INTO pix.carried_identifier
                 (record_id, version, domain_id, identifier_hmac, identifier_sealed,
                  identifier_value, key_id)
             SELECT c.record_id, w.version, c.domain_id, c.identifier_hmac, c.identifier_sealed,
                    c.identifier_value, c.key_id
             FROM pix.carried_identifier c JOIN written w ON w.record_id = c.record_id
             WHERE c.version = $2
         )
         UPDATE pix.source_record r
         SET head_version = w.version, active = true, replaced_by = NULL
         FROM written w WHERE r.id = w.record_id",
    )
    .bind(record.uuid())
    .bind(before)
    .bind(context.request_id.as_deref())
    .execute(&mut *connection)
    .await
    .map_err(StoreError::from)?;
    one(&reinstated)?;
    let domains = record::domains(&mut *connection).await?;
    let (subject, carried, _version) =
        current(&mut *connection, store.sealer(), record, &domains).await?;
    let blocks = Blocks::of(&subject)?;
    sqlx::query(
        "UPDATE pix.record_block
         SET active = true, removed = false, block_phonetic = $2, block_month = $3,
             block_initial = $4, block_postal = $5, features = $6, features_version = $7,
             carried = $8
         WHERE record_id = $1",
    )
    .bind(record.uuid())
    .bind(blocks.phonetic.as_ref().map(Phonetic::block))
    .bind(blocks.phonetic.as_ref().and_then(Phonetic::month))
    .bind(blocks.phonetic.as_ref().and_then(Phonetic::initial))
    .bind(blocks.postal.as_deref())
    .bind(blocks.features.as_slice())
    .bind(FEATURES_VERSION)
    .bind(packed(&carried))
    .execute(&mut *connection)
    .await
    .map_err(StoreError::from)?;
    Ok(())
}

/// The merges of a Source that were undone while the record they subsumed
/// stayed replaced, `$1` naming one of them or `NULL` for all.
///
/// An undo writes a version of the record, and so does a later merge of it,
/// so a record with a version from the undo on is left as it is.
const INCOMPLETE: &str = "SELECT DISTINCT m.id, m.survivor_id, m.merged_id
     FROM pix.merge m
     JOIN pix.merge_effect e ON e.merge_id = m.id AND e.replaced_by IS NOT NULL
     JOIN pix.source_record r ON r.id = e.record_id
     JOIN pix.person p ON p.id = e.from_person
     WHERE m.reverted_at IS NOT NULL AND ($1::uuid IS NULL OR m.id = $1)
       AND r.replaced_by = e.replaced_by AND r.removed_at IS NULL AND p.status = 'active'
       AND NOT EXISTS (SELECT 1 FROM pix.source_record_version v
                       WHERE v.record_id = r.id AND v.received_at >= m.reverted_at)
     ORDER BY m.id";

/// Completes every undo that left the number of a Source's merge with the
/// survivor (#1267), each in a transaction of its own that announces it, and
/// returns how many it completed.
///
/// An undo that cannot be completed is logged and left for the next start.
///
/// # Errors
///
/// Returns the driver's error when the undone merges cannot be read.
pub async fn complete(store: &Store) -> Result<u64, StoreError> {
    let undone: Vec<(Uuid, Uuid, Uuid)> = sqlx::query_as(INCOMPLETE)
        .bind(None::<Uuid>)
        .fetch_all(store.pool())
        .await?;
    let mut completed: u64 = 0;
    for (merge, survivor, merged) in undone {
        let persons = [PersonId::from_uuid(survivor), PersonId::from_uuid(merged)];
        match complete_one(store, merge, persons).await {
            Ok(done) => completed = completed.saturating_add(u64::from(done)),
            Err(error) => {
                tracing::error!(%merge, error = %ferrohealth_server::run::chain(&error), "an undone merge still holds its number");
            }
        }
    }
    if completed > 0 {
        store.announced();
        tracing::info!(merges = completed, "undone merges gave their number back");
    }
    Ok(completed)
}

/// Completes the undo of `merge`, unless another server did meanwhile.
async fn complete_one(
    store: &Store,
    merge: Uuid,
    [survivor, merged]: [PersonId; 2],
) -> Result<bool, FeedError> {
    let context = Context {
        actor: SERVER.to_owned(),
        channel: Channel::Fhir,
        request_id: None,
    };
    let mut transaction = store.pool().begin().await.map_err(StoreError::from)?;
    let records = taken(&mut transaction, merge)
        .await
        .map_err(StoreError::from)?;
    write::hold_records(&mut transaction, &records).await?;
    let keys = [survivor, merged].map(write::person_key).to_vec();
    write::advisory(&mut transaction, keys).await?;
    let incomplete: Option<(Uuid, Uuid, Uuid)> = sqlx::query_as(INCOMPLETE)
        .bind(Some(merge))
        .fetch_optional(&mut *transaction)
        .await
        .map_err(StoreError::from)?;
    if incomplete.is_none() {
        return Ok(false);
    }
    // The undo moved the linked records back when it was made.
    let mut effects = returning(&mut transaction, merge)
        .await
        .map_err(StoreError::from)?;
    effects.retain(|effect| effect.before.is_some());
    let subjects = Subjects {
        person: Some(merged),
        merge: Some(merge),
        ..Subjects::default()
    };
    let action = write::recorded(&mut transaction, "unmerge", &context, subjects, None).await?;
    let ended = (survivor, action);
    give_back(&mut transaction, store, &effects, ended, &context).await?;
    announce::announce(&mut transaction, store, &[Change::Updated(merged)]).await?;
    transaction.commit().await.map_err(StoreError::from)?;
    Ok(true)
}
