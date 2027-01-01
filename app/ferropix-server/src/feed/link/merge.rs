// SPDX-FileCopyrightText: Cadasto B.V.
// SPDX-License-Identifier: BUSL-1.1

//! The merges a feed or a steward makes: the persons merged into the
//! survivor, the records moved, the candidates closed, and the steward
//! action that records it.

use sqlx::PgConnection;
use uuid::Uuid;

use crate::feed::apart::{held_records, within};
use crate::feed::write::{self, Subjects};
use crate::feed::{CandidateId, Context, FeedError};
use crate::matching::scorer::Scored;
use crate::store::evidence::{self, unnamed};
use crate::store::record::PersonId;

use super::{Head, LinkKind, Me, MergeKind, Other, store};

/// How a merge is recorded: the system action of a feed, or a steward's
/// decision with its kind, what it names and its reason.
#[derive(Debug, Clone, Copy)]
pub(in crate::feed) struct Recording<'a> {
    /// The actor, the channel and the request.
    pub(in crate::feed) context: &'a Context,
    /// The steward action's kind.
    pub(in crate::feed) kind: &'static str,
    /// What the action names beside the survivor and the merge.
    pub(in crate::feed) names: Subjects,
    /// The reason the steward gave.
    pub(in crate::feed) reason: Option<&'a str>,
}

/// What a merge wrote.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(in crate::feed) struct Merged {
    /// The merge row.
    pub(in crate::feed) merge: Uuid,
    /// The steward action that records it.
    pub(in crate::feed) action: Uuid,
}

/// Merges `merged` into `survivor` as a system action of the feed, and
/// returns what it wrote.
pub(in crate::feed) async fn merge(
    connection: &mut PgConnection,
    merged: PersonId,
    survivor: PersonId,
    kind: MergeKind,
    context: &Context,
) -> Result<Merged, FeedError> {
    let recording = Recording {
        context,
        kind: "merge",
        names: Subjects::default(),
        reason: None,
    };
    merge_recorded(connection, merged, survivor, kind, recording).await
}

/// What the links a merge moves are reopened as.
#[derive(Debug, Clone, Copy)]
pub(super) enum Moved<'a> {
    /// Links of kind `merge`.
    Merge,
    /// Links of kind `probabilistic`, with the score and the evidence that
    /// joined the persons.
    Scored(&'a Scored),
}

/// Merges `merged` into `survivor`, both locked and active: the merged
/// person points at the survivor, each of its open links is closed and
/// reopened on the survivor with a `merge_effect` row, the candidates the
/// merge decides are closed as linked, and the action is recorded as
/// `recording` says.
pub(in crate::feed) async fn merge_recorded(
    connection: &mut PgConnection,
    merged: PersonId,
    survivor: PersonId,
    kind: MergeKind,
    recording: Recording<'_>,
) -> Result<Merged, FeedError> {
    merge_moving(
        connection,
        (merged, survivor),
        kind,
        recording,
        Moved::Merge,
    )
    .await
}

/// Merges as [`merge_recorded`] does, the moved links reopened as `moved`
/// says.
pub(super) async fn merge_moving(
    connection: &mut PgConnection,
    (merged, survivor): (PersonId, PersonId),
    kind: MergeKind,
    recording: Recording<'_>,
    moved: Moved<'_>,
) -> Result<Merged, FeedError> {
    let context = recording.context;
    let (link_kind, score, evidence) = match moved {
        Moved::Merge => (LinkKind::Merge, None, None),
        Moved::Scored(scored) => (
            LinkKind::Probabilistic,
            Some(scored.score),
            Some(evidence::pack(&scored.evidence).map_err(|_long| FeedError::Evidence)?),
        ),
    };
    let merge: Uuid = sqlx::query_scalar(
        "INSERT INTO pix.merge (survivor_id, merged_id, kind, made_by, reason)
         VALUES ($1, $2, $3, $4, $5) RETURNING id",
    )
    .bind(survivor.uuid())
    .bind(merged.uuid())
    .bind(kind.as_str())
    .bind(&context.actor)
    .bind(recording.reason)
    .fetch_one(&mut *connection)
    .await
    .map_err(store)?;
    let action = write::recorded(
        connection,
        recording.kind,
        context,
        Subjects {
            person: Some(survivor),
            merge: Some(merge),
            ..recording.names
        },
        recording.reason,
    )
    .await?;
    point(connection, merged, survivor).await?;
    let closed: Vec<(Uuid, Uuid)> = sqlx::query_as(
        "WITH closed AS (
             UPDATE pix.link SET valid = tstzrange(lower(valid), clock_timestamp()), ended_by_action = $2
             WHERE person_id = $1 AND upper_inf(valid)
             RETURNING id, record_id
         ), block AS (
             UPDATE pix.record_block b SET person_id = NULL
             FROM closed c WHERE b.record_id = c.record_id
         )
         SELECT id, record_id FROM closed",
    )
    .bind(merged.uuid())
    .bind(action)
    .fetch_all(&mut *connection)
    .await
    .map_err(store)?;
    for (closed, record) in closed {
        let opened: Uuid = sqlx::query_scalar(
            "WITH block AS (UPDATE pix.record_block SET person_id = $2 WHERE record_id = $1)
             INSERT INTO pix.link (record_id, person_id, kind, score, evidence, valid, made_by)
             VALUES ($1, $2, $3, $4, $5, tstzrange(clock_timestamp(), NULL), $6)
             RETURNING id",
        )
        .bind(record)
        .bind(survivor.uuid())
        .bind(link_kind.as_str())
        .bind(score)
        .bind(evidence.as_deref())
        .bind(&context.actor)
        .fetch_one(&mut *connection)
        .await
        .map_err(store)?;
        sqlx::query(
            "INSERT INTO pix.merge_effect (merge_id, record_id, from_person, link_closed, link_opened)
             VALUES ($1, $2, $3, $4, $5)",
        )
        .bind(merge)
        .bind(record)
        .bind(merged.uuid())
        .bind(closed)
        .bind(opened)
        .execute(&mut *connection)
        .await
        .map_err(store)?;
    }
    close_candidates(connection, survivor, &context.actor).await?;
    Ok(Merged { merge, action })
}

/// Points the active person `merged` at `survivor`, and closes a question about a pseudonym
/// that its patient has and that could be of nobody but the two: nothing is in doubt.
async fn point(
    connection: &mut PgConnection,
    merged: PersonId,
    survivor: PersonId,
) -> Result<(), FeedError> {
    let moved = sqlx::query(concat!(
        within!(),
        ", joined AS (
             UPDATE pix.pseudonym_question SET state = 'first', answered_at = now()
             WHERE state = 'open' AND NOT aside
               AND first_person IN (SELECT id FROM within)
               AND EXISTS (SELECT 1 FROM pix.pseudonym_question_other o
                           WHERE o.question = pseudonym_question.id)
               AND NOT EXISTS (SELECT 1 FROM pix.pseudonym_question_other o
                               WHERE o.question = pseudonym_question.id
                                 AND o.person NOT IN (SELECT id FROM within))
         )
         UPDATE pix.person SET status = 'merged', merged_into = $3
         WHERE id = $2 AND status = 'active'",
    ))
    .bind([merged.uuid(), survivor.uuid()])
    .bind(merged.uuid())
    .bind(survivor.uuid())
    .execute(&mut *connection)
    .await
    .map_err(store)?
    .rows_affected();
    if moved != 1 {
        return Err(FeedError::Contention);
    }
    Ok(())
}

/// Closes as linked every open or deferred candidate whose two records are
/// both in `survivor`, decided by `actor`.
///
/// A record its Source replaced is where the one that replaced it is, so the Source's
/// merge closes the pair of the two, and a pair of the replaced record with a third one
/// closes once the third is one patient with the survivor (#1385).
pub(in crate::feed) async fn close_candidates(
    connection: &mut PgConnection,
    survivor: PersonId,
    actor: &str,
) -> Result<(), FeedError> {
    sqlx::query(concat!(
        "WITH RECURSIVE ",
        held_records!(),
        " UPDATE pix.candidate c
         SET status = 'linked', decided_by = $2, decided_at = now(), deferred_until = NULL
         FROM held a, held b
         WHERE c.status IN ('open', 'deferred') AND c.record_a = a.id AND c.record_b = b.id"
    ))
    .bind([survivor.uuid()])
    .bind(actor)
    .execute(&mut *connection)
    .await
    .map_err(store)?;
    Ok(())
}

/// The pairs of `p` that `$how` answered while both records stated what they state now.
macro_rules! answered {
    ($how:literal) => {
        concat!(
            "SELECT 1 FROM pix.candidate c
             JOIN pix.source_record_version da ON da.record_id = c.record_a AND da.version = c.a_version
             JOIN pix.source_record_version db ON db.record_id = c.record_b AND db.version = c.b_version
             JOIN pix.source_record_version na ON na.record_id = c.record_a AND na.version = p.a_version
             JOIN pix.source_record_version nb ON nb.record_id = c.record_b AND nb.version = p.b_version
             WHERE c.record_a = p.record_a AND c.record_b = p.record_b AND ",
            $how,
            "
               AND da.demographics = na.demographics AND db.demographics = nb.demographics"
        )
    };
}

/// The evidence an open pair is written anew with, which keeps the conflict `unnamed`
/// ([`evidence::pack`]) the pair had: a message does not answer which child it is (#1509).
macro_rules! still_unnamed {
    () => {
        concat!(
            "CASE WHEN ",
            unnamed!("pix.candidate"),
            " AND NOT ",
            unnamed!("EXCLUDED"),
            " THEN set_byte(substring(EXCLUDED.evidence FROM 1 FOR 4 + get_byte(EXCLUDED.evidence, 3)),
                            3, get_byte(EXCLUDED.evidence, 3) + 1)
                   || '\\x09'::bytea
                   || substring(EXCLUDED.evidence FROM 5 + get_byte(EXCLUDED.evidence, 3))
              ELSE EXCLUDED.evidence END"
        )
    };
}

/// The statement of [`candidates`]: the pairs `$1` to `$8`, `$9` whether
/// the version states its head's demographics, `$10` its version, `$11`
/// the actor, `$12` the record and `$13` the request.
const CANDIDATES: &str = concat!(
    "WITH pair AS (
         SELECT p.*, EXISTS (
             SELECT 1 FROM pix.candidate c
             WHERE c.record_a = p.record_a AND c.record_b = p.record_b
               AND c.status IN ('open', 'deferred')
               AND (c.status = 'deferred'
                    OR ($9 AND c.score = p.score AND c.grade = p.grade
                        AND c.evidence_hash = hashbytea(p.evidence)))
         ) AS left_as_is
         FROM unnest($1::uuid[], $2::uuid[], $3::bool[], $4::float8[], $5::text[],
                     $6::bytea[], $7::int4[], $8::int8[])
              WITH ORDINALITY AS p (record_a, record_b, mine_a, score, grade, evidence,
                                    version, written_by, n)
     ), kept AS (
         SELECT p.record_a, p.record_b,
                CASE WHEN p.mine_a THEN $10 ELSE coalesce(p.version, o.head_version) END AS a_version,
                CASE WHEN p.mine_a THEN coalesce(p.version, o.head_version) ELSE $10 END AS b_version,
                p.score, p.grade, p.evidence, p.n
         FROM pair p
         LEFT JOIN pix.record_block ob
           ON p.version IS NULL
          AND ob.record_id = CASE WHEN p.mine_a THEN p.record_b ELSE p.record_a END
          AND ob.xmin::text::bigint = p.written_by
         LEFT JOIN pix.source_record o ON o.id = ob.record_id
         WHERE NOT p.left_as_is AND (p.version IS NOT NULL OR o.id IS NOT NULL)
     ), written AS (
         INSERT INTO pix.candidate (record_a, record_b, a_version, b_version, score, grade, evidence)
         SELECT p.record_a, p.record_b, p.a_version, p.b_version, p.score, p.grade, p.evidence
         FROM kept p
         WHERE NOT EXISTS (",
    answered!("c.status = 'not-a-match'"),
    ") AND NOT EXISTS (",
    answered!("c.status = 'withdrawn' AND c.reason = 'own number'"),
    ")
         ORDER BY p.n
         ON CONFLICT (record_a, record_b) WHERE status IN ('open', 'deferred')
         DO UPDATE SET a_version = EXCLUDED.a_version, b_version = EXCLUDED.b_version,
                       score = EXCLUDED.score, grade = EXCLUDED.grade, evidence = ",
    still_unnamed!(),
    "
         WHERE pix.candidate.status = 'open'
           AND NOT ($9 AND pix.candidate.score = EXCLUDED.score
                    AND pix.candidate.grade = EXCLUDED.grade
                    AND pix.candidate.evidence = ",
    still_unnamed!(),
    ")
         RETURNING id, record_a, record_b
     ), ordered AS (
         SELECT w.id, p.n FROM written w
         JOIN pair p ON p.record_a = w.record_a AND p.record_b = w.record_b
     ), recorded AS (
         INSERT INTO pix.steward_action (kind, actor, record_id, candidate_id, request_id)
         SELECT 'candidate', $11, $12, o.id, $13 FROM ordered o ORDER BY o.n
     )
     SELECT id FROM ordered ORDER BY n"
);
/// Records each pair of `me` and another record in `pairs` as an open
/// candidate, or refreshes the open candidate of the pair, with the system
/// action of each, in one statement, and returns the candidates written in
/// the order of `pairs`; a pair a steward deferred is left as it is, a
/// pair a steward held to be two patients is not queued again while both
/// records state what they stated then, and an open candidate a version of
/// unchanged demographics scores to the same score, grade and evidence is
/// not written or recorded again. A deferred pair and such an open one are
/// passed over before the insert, so the statement takes no lock on a
/// candidate it leaves as it is and writes no WAL for one (#1016), and asks
/// for no steward's not-a-match of it (#1021).
///
/// The other record's version is the one its read gave ([`Head::Read`]),
/// or, for a record the blocking read found ([`Head::Unread`]), its head's,
/// read here for the pairs the statement writes; such a pair is written
/// only while the other's block row is the row version the blocking read
/// scored it on, since a revision of the other record committed after it
/// scored the pair itself and is left to (#1021). The probabilistic tier
/// writes no block row of a pair it passes here: a merge it makes moves only
/// the records of a person it merged away, whose pairs it passes over.
///
/// A version that changes only what the scorer does not compare (an
/// identifier, a `meta` element) leaves a steward's not-a-match standing;
/// a change of the demographics queues the pair again
/// (`docs/architecture.md` §5.3).
pub(super) async fn candidates(
    connection: &mut PgConnection,
    me: &Me<'_>,
    pairs: &[(&Other, Scored)],
    context: &Context,
) -> Result<Vec<CandidateId>, FeedError> {
    if pairs.is_empty() {
        return Ok(Vec::new());
    }
    let mut record_a = Vec::with_capacity(pairs.len());
    let mut record_b = Vec::with_capacity(pairs.len());
    let mut mine_a = Vec::with_capacity(pairs.len());
    let mut score = Vec::with_capacity(pairs.len());
    let mut grade = Vec::with_capacity(pairs.len());
    let mut packed = Vec::with_capacity(pairs.len());
    let mut version = Vec::with_capacity(pairs.len());
    let mut written_by = Vec::with_capacity(pairs.len());
    for (other, scored) in pairs {
        let mine = me.record < other.record;
        let (a, b) = if mine {
            (me.record, other.record)
        } else {
            (other.record, me.record)
        };
        record_a.push(a.uuid());
        record_b.push(b.uuid());
        mine_a.push(mine);
        score.push(scored.score);
        grade.push(scored.grade.code());
        packed.push(evidence::pack(&scored.evidence).map_err(|_long| FeedError::Evidence)?);
        let (read, writer) = match other.head {
            Head::Read(read) => (Some(read), None),
            Head::Unread(writer) => (None, Some(writer)),
        };
        version.push(read);
        written_by.push(writer);
    }
    let ids: Vec<Uuid> = sqlx::query_scalar(CANDIDATES)
        .bind(record_a)
        .bind(record_b)
        .bind(mine_a)
        .bind(score)
        .bind(grade)
        .bind(packed)
        .bind(version)
        .bind(written_by)
        .bind(me.unchanged)
        .bind(me.version)
        .bind(&context.actor)
        .bind(me.record.uuid())
        .bind(context.request_id.as_deref())
        .fetch_all(&mut *connection)
        .await
        .map_err(store)?;
    Ok(ids.into_iter().map(CandidateId).collect())
}
