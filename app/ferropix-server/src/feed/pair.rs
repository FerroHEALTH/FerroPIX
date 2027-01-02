// SPDX-FileCopyrightText: Cadasto B.V.
// SPDX-License-Identifier: BUSL-1.1

//! A waiting candidate's two records as they stand now.
//!
//! A candidate is held against the versions it was scored on, and a feed
//! renews it only while the pair still grades and still shares a blocking
//! key, and never while a steward deferred it. So a waiting pair can name
//! versions its records have left. This module reads which version of each
//! record a steward is shown, the scored one while the record still states
//! the same demographics and its current one otherwise, and scores the pair
//! again when a record changed, so no pair is ever undecidable for a change
//! made before it was read (`docs/architecture.md` §5.3). The feed does no
//! work for it. No specification governs the candidates: our own design.

use std::collections::BTreeSet;

use sqlx::PgConnection;
use uuid::Uuid;

use crate::config::section::domain::DomainKind;
use crate::matching::conflict::{self, Conflict};
use crate::matching::features;
use crate::matching::scorer::{Grade, Scored, Scorer};
use crate::matching::subject::{IdentifierKey, Subject};
use crate::store::StoreError;
use crate::store::blocking::carried_keys;
use crate::store::evidence;
use crate::store::held::{Held, carried_now};
use crate::store::record;

/// One record of a pair.
#[derive(Debug, Clone, Copy)]
pub struct Side {
    /// The record.
    pub record: Uuid,
    /// The version a steward is shown and decides on.
    pub version: i32,
    /// Whether it states other demographics than the version the pair was
    /// scored on.
    pub changed: bool,
    /// Whether the Source removed or subsumed the record.
    pub gone: bool,
}

/// The two records of a candidate.
#[derive(Debug)]
pub struct Pair {
    /// The candidate.
    candidate: Uuid,
    /// The first record.
    pub a: Side,
    /// The second record.
    pub b: Side,
}

impl Pair {
    /// Whether a record changed since the pair was scored.
    #[must_use]
    pub const fn changed(&self) -> bool {
        self.a.changed || self.b.changed
    }

    /// Whether a Source removed or subsumed a record, so the pair links
    /// nothing any more.
    #[must_use]
    pub const fn gone(&self) -> bool {
        self.a.gone || self.b.gone
    }
}

/// A row of [`read`]: the first record, its scored and its head version,
/// whether they state the same demographics and whether it is gone, then the
/// second record's.
type PairRow = (Uuid, i32, i32, bool, bool, Uuid, i32, i32, bool, bool);

/// Reads the pair of the candidate `candidate`, or `None` when the store
/// holds none.
///
/// # Errors
/// Returns [`StoreError::Query`] when the statement fails.
pub async fn read(
    connection: &mut PgConnection,
    candidate: Uuid,
) -> Result<Option<Pair>, StoreError> {
    let row: Option<PairRow> = sqlx::query_as(
        "SELECT ra.id, c.a_version, ra.head_version,
                ra.head_version = c.a_version OR ha.demographics = va.demographics,
                NOT ra.active OR ra.removed_at IS NOT NULL,
                rb.id, c.b_version, rb.head_version,
                rb.head_version = c.b_version OR hb.demographics = vb.demographics,
                NOT rb.active OR rb.removed_at IS NOT NULL
         FROM pix.candidate c
         JOIN pix.source_record ra ON ra.id = c.record_a
         JOIN pix.source_record rb ON rb.id = c.record_b
         JOIN pix.source_record_version va ON va.record_id = ra.id AND va.version = c.a_version
         JOIN pix.source_record_version vb ON vb.record_id = rb.id AND vb.version = c.b_version
         JOIN pix.source_record_version ha ON ha.record_id = ra.id AND ha.version = ra.head_version
         JOIN pix.source_record_version hb ON hb.record_id = rb.id AND hb.version = rb.head_version
         WHERE c.id = $1",
    )
    .bind(candidate)
    .fetch_optional(&mut *connection)
    .await?;
    let side = |record, scored, head, same: bool, gone| Side {
        record,
        version: if same { scored } else { head },
        changed: !same,
        gone,
    };
    Ok(row.map(
        |(a, a_at, a_head, a_same, a_gone, b, b_at, b_head, b_same, b_gone)| Pair {
            candidate,
            a: side(a, a_at, a_head, a_same, a_gone),
            b: side(b, b_at, b_head, b_same, b_gone),
        },
    ))
}

/// Returns each of `records` with itself and with every record its Source merged into it, until
/// that merge is undone: what the hospital first called a child can be on such a record.
///
/// # Errors
/// Returns [`StoreError::Query`] when the statement fails.
pub async fn with_replaced(
    connection: &mut PgConnection,
    records: &[Uuid],
) -> Result<Vec<(Uuid, Uuid)>, StoreError> {
    Ok(sqlx::query_as(
        "WITH RECURSIVE held (record, id) AS (
             SELECT r, r FROM unnest($1::uuid[]) AS r
             UNION
             SELECT h.record, r.id FROM held h
             JOIN pix.merge_effect e ON e.replaced_by = h.id
             JOIN pix.source_record r ON r.id = e.record_id AND r.replaced_by = h.id
         )
         SELECT record, id FROM held ORDER BY record, id",
    )
    .bind(records)
    .fetch_all(connection)
    .await?)
}

/// The first statement of [`once_numbered`]: the records, and who of them is gone from the number.
///
/// It runs for every child who joins by a name, so it reads no time and compares no records.
pub const ONCE_NUMBERED: &str = "WITH RECURSIVE carrying (id, last) AS (
         SELECT c.record_id, max(c.version)
         FROM pix.carried_identifier n
         JOIN pix.carried_identifier c
           ON c.domain_id = n.domain_id AND c.identifier_hmac = n.identifier_hmac
         WHERE ((n.record_id = $1 AND n.version = $2) OR (n.record_id = $3 AND n.version = $4))
           AND NOT EXISTS (
               SELECT 1 FROM pix.shared_number s
               WHERE s.domain_id = n.domain_id AND s.identifier_hmac = n.identifier_hmac)
         GROUP BY c.record_id
     ), stands (carrier, last, id) AS (
         SELECT id, last, id FROM carrying
         UNION
         SELECT s.carrier, s.last, r.replaced_by FROM stands s
         JOIN pix.source_record r ON r.id = s.id AND r.replaced_by IS NOT NULL
     ), born (date) AS (
         SELECT o.demographics ->> 'birthDate' FROM pix.source_record_version o
         WHERE o.record_id = $1 AND o.version = $2
     )
     SELECT r.id AS record, r.head_version, latest.person_id AS person,
            v.demographics::text AS stated, now.gone, kept.times > 0 AS kept
     FROM (
         SELECT id, array_agg(carrier) AS carriers, max(last) FILTER (WHERE carrier = id) AS last
         FROM stands GROUP BY id
     ) s
     JOIN pix.source_record r ON r.id = s.id AND r.replaced_by IS NULL
     JOIN pix.source_record_version v ON v.record_id = r.id AND v.version = r.head_version
     JOIN LATERAL (
         SELECT l.person_id FROM pix.link l WHERE l.record_id = r.id
         ORDER BY upper_inf(l.valid) DESC, lower(l.valid) DESC LIMIT 1
     ) latest ON true
     CROSS JOIN LATERAL (
         SELECT r.removed_at IS NOT NULL OR s.last IS DISTINCT FROM r.head_version
             OR v.demographics ->> 'birthDate' IS DISTINCT FROM (SELECT date FROM born) AS gone
     ) now
     CROSS JOIN LATERAL (
         SELECT count(DISTINCT o.id) AS times
         FROM pix.source_record o
         JOIN pix.candidate c
           ON c.record_a = least(o.id, r.id) AND c.record_b = greatest(o.id, r.id)
         WHERE c.status = 'not-a-match' AND o.id IN ($1, $3) AND o.domain_id <> r.domain_id
     ) kept
     WHERE r.id NOT IN ($1, $3)
       AND (v.demographics ->> 'birthDate' = (SELECT date FROM born)
            OR EXISTS (
                SELECT 1 FROM pix.source_record_version o
                WHERE o.record_id = ANY (s.carriers || r.id)
                  AND o.demographics ->> 'birthDate' = (SELECT date FROM born)))
       AND latest.person_id::text <> ALL ($5)
       AND (kept.times = 0
            OR (now.gone AND kept.times < CASE WHEN $1 = $3 THEN 1 ELSE 2 END))
     ORDER BY r.id";

/// The second statement of [`once_numbered`]: whether each of the records `$6`, who are gone from
/// the number, is another child, and whom its Source had beside it.
///
/// `moment` is a time in which a child carried the number: from the version that states it until
/// a later one, the merge or the removal, by the clock of this server. Two times that only touch
/// are not one beside the other. A record its Source calls inactive, and did not merge, stands
/// under the number as any other.
pub const ONCE_BESIDE: &str = "WITH RECURSIVE number (domain_id, identifier_hmac) AS (
         SELECT DISTINCT n.domain_id, n.identifier_hmac
         FROM pix.carried_identifier n
         WHERE ((n.record_id = $1 AND n.version = $2) OR (n.record_id = $3 AND n.version = $4))
           AND NOT EXISTS (
               SELECT 1 FROM pix.shared_number s
               WHERE s.domain_id = n.domain_id AND s.identifier_hmac = n.identifier_hmac)
     ), carried AS MATERIALIZED (
         SELECT c.record_id, c.version, c.domain_id, c.identifier_hmac
         FROM number n
         JOIN pix.carried_identifier c
           ON c.domain_id = n.domain_id AND c.identifier_hmac = n.identifier_hmac
     ), stands (carrier, id) AS (
         SELECT record_id, record_id FROM carried
         UNION
         SELECT s.carrier, r.replaced_by FROM stands s
         JOIN pix.source_record r ON r.id = s.id AND r.replaced_by IS NOT NULL
     ), child AS MATERIALIZED (
         SELECT s.carrier, s.id, r.domain_id AS source, latest.person_id::text AS person
         FROM stands s
         JOIN pix.source_record r ON r.id = s.id AND r.replaced_by IS NULL
         JOIN LATERAL (
             SELECT l.person_id FROM pix.link l WHERE l.record_id = r.id
             ORDER BY upper_inf(l.valid) DESC, lower(l.valid) DESC LIMIT 1
         ) latest ON true
         WHERE EXISTS (
             SELECT 1 FROM stands x
             JOIN pix.source_record_version o ON o.record_id = ANY (ARRAY[x.carrier, x.id])
             WHERE x.id = s.id AND o.demographics ->> 'birthDate' = (
                 SELECT b.demographics ->> 'birthDate' FROM pix.source_record_version b
                 WHERE b.record_id = $1 AND b.version = $2))
     ), moment AS MATERIALIZED (
         SELECT k.id, k.source, k.person, c.domain_id, c.identifier_hmac, v.received_at AS since,
                least('infinity', o.removed_at,
                      (SELECT n.received_at FROM pix.source_record_version n
                       WHERE n.record_id = c.record_id AND n.version > c.version
                         AND n.received_at > v.received_at
                       ORDER BY n.version LIMIT 1),
                      CASE WHEN o.replaced_by IS NOT NULL THEN (
                          SELECT max(m.made_at) FROM pix.merge_effect e
                          JOIN pix.merge m ON m.id = e.merge_id
                          WHERE e.record_id = c.record_id AND e.replaced_by = o.replaced_by
                            AND m.reverted_at IS NULL) END) AS until
         FROM child k
         JOIN carried c ON c.record_id = k.carrier
         JOIN pix.source_record_version v ON v.record_id = c.record_id AND v.version = c.version
         JOIN pix.source_record o ON o.id = c.record_id
     ), side AS MATERIALIZED (
         SELECT DISTINCT a.id AS gone, b.id, b.person
         FROM moment a
         JOIN moment b
           ON b.domain_id = a.domain_id AND b.identifier_hmac = a.identifier_hmac
          AND b.source = a.source AND b.person <> a.person
         WHERE a.id = ANY ($6::uuid[])
           AND greatest(a.since, b.since) < least(a.until, b.until)
     )
     SELECT g.id AS record,
            EXISTS (SELECT 1 FROM side WHERE side.gone = g.id AND side.person = ANY ($5))
            OR EXISTS (
                SELECT 1 FROM stands x
                JOIN pix.source_record_version o ON o.record_id = ANY (ARRAY[x.carrier, x.id])
                WHERE x.id = g.id
                  AND (o.demographics -> 'multipleBirthInteger' IS NOT NULL
                       OR o.demographics ->> 'multipleBirthBoolean' = 'true'))
            OR EXISTS (
                SELECT 1 FROM stands x
                CROSS JOIN stands y
                JOIN pix.link l ON l.record_id = y.id AND upper_inf(l.valid)
                JOIN pix.candidate c
                  ON c.record_a = least(x.carrier, y.carrier)
                 AND c.record_b = greatest(x.carrier, y.carrier)
                WHERE x.id = g.id AND l.person_id::text = ANY ($5) AND c.status = 'not-a-match'
            ) AS another,
            ARRAY(SELECT DISTINCT side.id FROM side
                  WHERE side.gone = g.id AND side.person <> ALL ($5)) AS beside
     FROM unnest($6::uuid[]) AS g (id)";

/// A record that carries or once carried a number, as [`once_numbered`] returns it.
#[derive(sqlx::FromRow)]
pub struct OnceNumbered {
    /// The record.
    pub record: Uuid,
    /// Its head version.
    pub head_version: i32,
    /// The person it was last linked to.
    pub person: Uuid,
    /// The demographics it states now.
    pub stated: String,
    /// Whether it no longer stands under the number with that birth date.
    gone: bool,
    /// Whether a steward kept it from one of the two records asked about, of another Source.
    kept: bool,
    /// Whether it is gone, and is of another child than those asked about: one Source had it
    /// beside a record of theirs under the number at one time, a steward said so, or it stated a
    /// multiple birth itself.
    #[sqlx(skip)]
    pub another: bool,
    /// The records in none of the persons asked about that its Source had beside it in the same
    /// way, each of another person than its own. Empty while it stands under the number.
    #[sqlx(skip)]
    pub beside: Vec<Uuid>,
}

impl std::fmt::Debug for OnceNumbered {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("OnceNumbered")
            .field("record", &self.record)
            .field("another", &self.another)
            .finish_non_exhaustive()
    }
}

/// Returns whether a record that stated `then` had the full birth date and a name of `late`.
#[must_use]
pub fn was_alike(then: &Subject, late: &Subject) -> bool {
    late.birth.is_some_and(|birth| birth.day.is_some())
        && then.birth == late.birth
        && conflict::shared_name(then, late, |_, _| true)
}

/// Returns each record in none of `persons` that carries or once carried a number of one of the
/// versions `shown`, and states or once stated the birth date of the first.
///
/// A record its Source merged stands for the one that replaced it, and a removed record is there
/// too. A number many persons hold leads to nobody. A record a steward kept from one of `shown` of
/// another Source is left out, since that one is not about it; one that is another child is left
/// out only when it was kept from both. Whether it is another child is asked only when one
/// of them is gone from the number. No specification governs this: our own design (#1521, #1531).
///
/// # Errors
/// Returns [`StoreError::Query`] when a statement fails.
pub async fn once_numbered(
    connection: &mut PgConnection,
    [a, b]: [(Uuid, i32); 2],
    persons: &[String],
) -> Result<Vec<OnceNumbered>, StoreError> {
    let mut rows: Vec<OnceNumbered> = sqlx::query_as(ONCE_NUMBERED)
        .bind(a.0)
        .bind(a.1)
        .bind(b.0)
        .bind(b.1)
        .bind(persons)
        .fetch_all(&mut *connection)
        .await?;
    let gone: Vec<Uuid> = rows
        .iter()
        .filter(|row| row.gone)
        .map(|row| row.record)
        .collect();
    if gone.is_empty() {
        return Ok(rows);
    }
    let told: Vec<(Uuid, bool, Vec<Uuid>)> = sqlx::query_as(ONCE_BESIDE)
        .bind(a.0)
        .bind(a.1)
        .bind(b.0)
        .bind(b.1)
        .bind(persons)
        .bind(&gone)
        .fetch_all(connection)
        .await?;
    for (record, another, beside) in told {
        if let Some(row) = rows.iter_mut().find(|row| row.record == record) {
            (row.another, row.beside) = (another, beside);
        }
    }
    rows.retain(|row| !row.kept || row.another);
    Ok(rows)
}

/// Returns whether the versions `(a, b)` a steward read of `pair` still state
/// what the records state now.
///
/// # Errors
/// Returns [`StoreError::Query`] when the statement fails.
pub async fn stands(
    connection: &mut PgConnection,
    pair: &Pair,
    (a, b): (i32, i32),
) -> Result<bool, StoreError> {
    let same: Option<bool> = sqlx::query_scalar(
        "SELECT bool_and(v.demographics = h.demographics) AND count(*) = 2
         FROM (VALUES ($1::uuid, $2::integer), ($3::uuid, $4::integer)) AS shown (record, version)
         JOIN pix.source_record r ON r.id = shown.record
         JOIN pix.source_record_version v ON v.record_id = r.id AND v.version = shown.version
         JOIN pix.source_record_version h ON h.record_id = r.id AND h.version = r.head_version",
    )
    .bind(pair.a.record)
    .bind(a)
    .bind(pair.b.record)
    .bind(b)
    .fetch_one(&mut *connection)
    .await?;
    // A version the store does not hold joins no row, so nothing stands.
    Ok(same.unwrap_or(false))
}

/// A record's scoring features and their version, and the keys of the
/// identifiers its head carries now.
type HeadRow = (Uuid, Option<Vec<u8>>, Option<i16>, Option<Vec<u8>>);

/// Scores the current versions of `pair` with `scorer`, with the evidence a
/// candidate keeps.
///
/// The blocking key stays the one that found the pair. A pair in the queue
/// grades at least `possible`, whatever it scores now, since only a steward
/// takes it out.
///
/// # Errors
/// Returns [`StoreError`] when a statement fails or what the store keeps of a
/// record or the candidate does not read.
pub async fn rescored(
    connection: &mut PgConnection,
    scorer: &Scorer,
    pair: &Pair,
) -> Result<Scored, StoreError> {
    let domains = record::domains_seen(&mut *connection).await?;
    let authoritative: BTreeSet<Uuid> = domains
        .list
        .iter()
        .filter(|domain| domain.kind == DomainKind::Authoritative)
        .map(|domain| domain.id.uuid())
        .collect();
    let stored: Vec<u8> = sqlx::query_scalar("SELECT evidence FROM pix.candidate WHERE id = $1")
        .bind(pair.candidate)
        .fetch_one(&mut *connection)
        .await?;
    let found = evidence::unpack(&stored)?;
    let rows: Vec<HeadRow> = sqlx::query_as(concat!(
        "SELECT r.id, b.features, b.features_version, ",
        carried_now!(),
        " FROM pix.record_block b JOIN pix.source_record r ON r.id = b.record_id
         WHERE b.record_id IN ($1, $2)"
    ))
    .bind(pair.a.record)
    .bind(pair.b.record)
    .fetch_all(&mut *connection)
    .await?;
    let head = |record: Uuid| -> Result<(Subject, Held, BTreeSet<IdentifierKey>), StoreError> {
        let (_, features, version, keys) = rows
            .iter()
            .find(|row| row.0 == record)
            .ok_or(sqlx::Error::RowNotFound)?;
        let mut carried = BTreeSet::new();
        carried_keys(keys.as_deref(), &domains.local, &mut carried).map_err(StoreError::Seal)?;
        let subject = features::decode(features.as_deref(), *version, carried)?;
        let mut numbers = BTreeSet::new();
        carried_keys(keys.as_deref(), &authoritative, &mut numbers).map_err(StoreError::Seal)?;
        numbers.retain(|key| !domains.numbers.is_shared(key));
        let held = Held::read(keys.as_deref(), &domains.numbers)?;
        Ok((subject, held, numbers))
    };
    let (a, a_held, a_numbers) = head(pair.a.record)?;
    let (b, b_held, b_numbers) = head(pair.b.record)?;
    let mut result = scorer.score(&a, &b, found.blocking_key);
    let mut conflicts = conflict::conflicts(&a, &b);
    if a_held.contradicts(&b_held) {
        conflicts.insert(0, Conflict::AuthoritativeIdentifier);
    }
    if conflicts.is_empty()
        && !a_numbers.is_disjoint(&b_numbers)
        && !conflict::may_link_alone(&a, &b)
    {
        conflicts.push(Conflict::NumberAlone);
    }
    if conflicts.is_empty() {
        conflicts.extend(conflict::births_between(&a, &b));
    }
    let birth = |conflict: &Conflict| {
        matches!(
            conflict,
            Conflict::BirthOrder | Conflict::BirthOrderUnsaid | Conflict::Unnamed
        )
    };
    // Which decision kept them apart is not read again: it holds until a steward's link. Nor is
    // what the other records of the two persons state of a birth or of a number, which the pair
    // does not hold.
    let of_birth = conflicts.iter().any(birth);
    conflicts.extend(found.conflicts.iter().filter(|kept| {
        matches!(kept, Conflict::KeptApart | Conflict::TwoNumbers) || (birth(kept) && !of_birth)
    }));
    result.evidence.conflicts = conflicts;
    result.grade = result.grade.max(Grade::Possible);
    result.evidence.grade = result.grade;
    Ok(result)
}

/// Holds the candidate of `pair` against the versions it is shown at, with
/// what it scores there, before a decision on it is written.
///
/// # Errors
/// As [`rescored`], and [`StoreError::Evidence`] when the evidence cannot be
/// written.
pub(super) async fn renew(
    connection: &mut PgConnection,
    scorer: &Scorer,
    pair: &Pair,
) -> Result<(), StoreError> {
    let result = rescored(&mut *connection, scorer, pair).await?;
    sqlx::query(
        "UPDATE pix.candidate
         SET a_version = $2, b_version = $3, score = $4, grade = $5, evidence = $6
         WHERE id = $1",
    )
    .bind(pair.candidate)
    .bind(pair.a.version)
    .bind(pair.b.version)
    .bind(result.score)
    .bind(result.grade.code())
    .bind(evidence::pack(&result.evidence)?)
    .execute(&mut *connection)
    .await?;
    Ok(())
}
