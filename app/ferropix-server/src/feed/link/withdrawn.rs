// SPDX-FileCopyrightText: Cadasto B.V.
// SPDX-License-Identifier: BUSL-1.1

//! The pairs that leave the queue by themselves (#1493): the two records shared a number and
//! nothing else, and a message of one of them stated another number in its place. A number that is
//! only left out says nothing of whose it is, so the pair stays.
//!
//! No specification governs this: our own design.

use sqlx::PgConnection;
use uuid::Uuid;

use super::{Me, store};
use crate::feed::{Context, FeedError};
use crate::matching::conflict::Conflict;
use crate::store::evidence::open_unnamed;
use crate::store::record::RecordId;
use crate::store::{StoreError, evidence};

/// The open and deferred pairs of the record `$1` with each that holds a number the version
/// before `$2` had and this one replaced by another of its domain, when the heads of the two share
/// none now.
///
/// A number too many persons hold is left out: thousands can, and none of them is a pair by it.
const UNSHARED: &str = "WITH gained AS (
         SELECT c.domain_id, c.identifier_hmac FROM pix.carried_identifier c
         WHERE c.record_id = $1 AND c.version = $2
         EXCEPT
         SELECT c.domain_id, c.identifier_hmac FROM pix.carried_identifier c
         WHERE c.record_id = $1 AND c.version = $2 - 1
     ), lost AS (
         SELECT c.domain_id, c.identifier_hmac AS hmac FROM pix.carried_identifier c
         WHERE c.record_id = $1 AND c.version = $2 - 1
         EXCEPT
         SELECT c.domain_id, c.identifier_hmac FROM pix.carried_identifier c
         WHERE c.record_id = $1 AND c.version = $2
     ), told AS (
         SELECT l.* FROM lost l
         WHERE l.domain_id IN (SELECT g.domain_id FROM gained g) AND NOT EXISTS (
             SELECT 1 FROM pix.shared_number s
             WHERE s.domain_id = l.domain_id AND s.identifier_hmac = l.hmac)
     ), other AS (
         SELECT r.id, r.head_version, r.domain_id, r.identifier_hmac AS hmac
         FROM told l
         JOIN pix.source_record r ON r.domain_id = l.domain_id AND r.identifier_hmac = l.hmac
         UNION
         SELECT r.id, r.head_version, r.domain_id, r.identifier_hmac
         FROM told l
         JOIN pix.carried_identifier c ON c.domain_id = l.domain_id AND c.identifier_hmac = l.hmac
         JOIN pix.source_record r ON r.id = c.record_id AND r.head_version = c.version
     ), mine AS (
         SELECT r.domain_id, r.identifier_hmac AS hmac FROM pix.source_record r WHERE r.id = $1
         UNION
         SELECT c.domain_id, c.identifier_hmac FROM pix.carried_identifier c
         WHERE c.record_id = $1 AND c.version = $2
     )
     SELECT c.id, c.evidence
     FROM other o
     JOIN pix.candidate c
       ON c.record_a = least(o.id, $1) AND c.record_b = greatest(o.id, $1)
      AND c.status IN ('open', 'deferred')
     WHERE o.id <> $1 AND NOT EXISTS (
         SELECT 1 FROM mine m
         WHERE (m.domain_id = o.domain_id AND m.hmac = o.hmac)
            OR EXISTS (SELECT 1 FROM pix.carried_identifier t
                       WHERE t.record_id = o.id AND t.version = o.head_version
                         AND t.domain_id = m.domain_id AND t.identifier_hmac = m.hmac))";

/// Whether `conflict` only says how the two who share a number differ. Any other one is a ground
/// to ask about the two whatever their numbers are, as two children of one birth.
const fn differs(conflict: Conflict) -> bool {
    matches!(
        conflict,
        Conflict::AuthoritativeIdentifier
            | Conflict::BirthYear
            | Conflict::Gender
            | Conflict::BirthOrder
            | Conflict::NumberAlone
    )
}

/// Closes each pair of `me` whose one ground was a number the two share no more, with a system
/// action for each, and leaves the ones a steward answered.
///
/// It runs after the version was weighed: a pair that the name and the birth date make as well
/// was written anew then, with the key that found it, so one without a key has no other ground.
///
/// # Errors
/// Returns [`FeedError::Store`] when a statement fails or stored evidence does not read.
pub(in crate::feed) async fn unshared(
    connection: &mut PgConnection,
    me: &Me<'_>,
    context: &Context,
) -> Result<(), FeedError> {
    let pairs: Vec<(Uuid, Vec<u8>)> = sqlx::query_as(UNSHARED)
        .bind(me.record.uuid())
        .bind(me.version)
        .fetch_all(&mut *connection)
        .await
        .map_err(store)?;
    let mut gone = Vec::new();
    for (pair, packed) in pairs {
        let evidence = evidence::unpack(&packed).map_err(StoreError::from)?;
        if evidence.blocking_key.is_none() && evidence.conflicts.iter().copied().all(differs) {
            gone.push(pair);
        }
    }
    if gone.is_empty() {
        return Ok(());
    }
    sqlx::query(
        "WITH gone AS (
             UPDATE pix.candidate
             SET status = 'withdrawn', decided_by = $2, decided_at = now(), deferred_until = NULL
             WHERE id = ANY($1) AND status IN ('open', 'deferred')
             RETURNING id
         )
         INSERT INTO pix.steward_action (kind, actor, record_id, candidate_id, request_id)
         SELECT 'withdraw-pair', $2, $3, id, $4 FROM gone ORDER BY id",
    )
    .bind(gone)
    .bind(&context.actor)
    .bind(me.record.uuid())
    .bind(context.request_id.as_deref())
    .execute(connection)
    .await
    .map_err(store)?;
    Ok(())
}

/// Closes each open question which of two children `record` is about, with a system action that
/// says why: its Source stated the own number of one of them. The pair is not asked again while
/// both records state what they state now ([`super::merge::candidates`]).
///
/// # Errors
/// Returns [`FeedError::Store`] when the statement fails.
pub(super) async fn named(
    connection: &mut PgConnection,
    record: RecordId,
    context: &Context,
) -> Result<(), FeedError> {
    sqlx::query(concat!(
        "WITH gone AS (
             UPDATE pix.candidate c
             SET status = 'withdrawn', decided_by = $2, decided_at = now(), deferred_until = NULL,
                 reason = 'own number'
             WHERE (c.record_a = $1 OR c.record_b = $1) AND ",
        open_unnamed!("c"),
        " RETURNING c.id
         )
         INSERT INTO pix.steward_action (kind, actor, reason, record_id, candidate_id, request_id)
         SELECT 'withdraw-pair', $2, 'own number', $1, id, $3 FROM gone ORDER BY id"
    ))
    .bind(record.uuid())
    .bind(&context.actor)
    .bind(context.request_id.as_deref())
    .execute(connection)
    .await
    .map_err(store)?;
    Ok(())
}
