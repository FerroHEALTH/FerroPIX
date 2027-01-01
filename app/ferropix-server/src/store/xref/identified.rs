// SPDX-FileCopyrightText: Cadasto B.V.
// SPDX-License-Identifier: BUSL-1.1

//! The identifiers of a person as the common table expression `identified`, which the
//! statements of [`crate::store::xref`] share.
//!
//! PostgreSQL plans the read of several persons on each request, which takes longer than
//! the read and grows with each table named. So the `undated` form names no table of the
//! periods or of the numbers that wait, and says which persons have a record that needs the
//! `dated` form. No specification governs it: our own design.

/// The records of the persons asked for, as the body of the CTE `held`: with `one` the open
/// records of the person in the CTE `pick`, with `many` those of each person of `$1`, and
/// with `closed` the records whose links to `pick` the last action that ended one of them
/// closed, a removed record among them.
macro_rules! held_records {
    (one) => {
        "SELECT l.person_id, r.id, r.domain_id, r.identifier_sealed, r.identifier_value,
                    r.head_version, r.dated, r.identifier_hmac, r.own_period, r.own_over_at
             FROM pix.link l JOIN pix.source_record r ON r.id = l.record_id
             WHERE l.person_id = (SELECT id FROM pick) AND upper_inf(l.valid)
               AND r.active AND r.removed_at IS NULL"
    };
    // NOTE: no specification governs this: our own design; OFFSET 0 keeps the subquery per person,
    // so each person is an index probe on pix.link and no hash join scans the whole table.
    (many) => {
        "SELECT r.person_id, r.id, r.domain_id, r.identifier_sealed, r.identifier_value,
                    r.head_version, r.dated, r.identifier_hmac, r.own_period, r.own_over_at
             FROM unnest($1::uuid[]) AS pk (id)
             CROSS JOIN LATERAL (
                 SELECT l.person_id, s.id, s.domain_id, s.identifier_sealed,
                        s.identifier_value, s.head_version, s.dated, s.identifier_hmac,
                        s.own_period, s.own_over_at
                 FROM pix.link l JOIN pix.source_record s ON s.id = l.record_id
                 WHERE l.person_id = pk.id AND upper_inf(l.valid)
                   AND s.active AND s.removed_at IS NULL
                 OFFSET 0
             ) r"
    };
    (closed) => {
        "SELECT l.person_id, r.id, r.domain_id, r.identifier_sealed, r.identifier_value,
                    r.head_version, r.dated, r.identifier_hmac, r.own_period, r.own_over_at
             FROM pix.link l JOIN pix.source_record r ON r.id = l.record_id
             WHERE l.person_id = (SELECT id FROM pick)
               AND l.ended_by_action = (
                   SELECT e.ended_by_action FROM pix.link e
                   WHERE e.person_id = (SELECT id FROM pick) AND NOT upper_inf(e.valid)
                   ORDER BY upper(e.valid) DESC LIMIT 1
               )"
    };
}

pub(super) use held_records;

/// What the forms of `identified` do not share: the period of a record's own number, the
/// period and the end of a carried one, the condition that leaves out a carried one that is
/// over, the numbers that have begun and wait beside their record (`begun!`), and the rows
/// of `part` 2, one for each record that is `dated`.
///
/// A record is `dated` from the statement that writes its first period or waiting number on,
/// whether that number has begun or not, so the clock moves no mark.
macro_rules! dating {
    (undated, own) => {
        "NULL::text"
    };
    (undated, carried) => {
        "NULL::text, NULL::timestamptz, false"
    };
    (undated, lapsed) => {
        ""
    };
    (undated, waiting) => {
        ""
    };
    (undated, unread) => {
        "UNION ALL
             SELECT h.person_id, h.domain_id, '', NULL, NULL, 2, h.id, NULL, '', NULL, false
             FROM held h WHERE h.dated"
    };
    (dated, own) => {
        "CASE WHEN h.dated THEN coalesce(h.own_period, (
                        SELECT i.period FROM pix.carried_identifier c
                        JOIN pix.identifier_period i ON i.carried_id = c.id
                        WHERE c.record_id = h.id AND c.version = h.head_version
                          AND c.domain_id = h.domain_id
                          AND c.identifier_hmac = h.identifier_hmac
                    )) END"
    };
    (dated, carried) => {
        "CASE WHEN h.dated THEN (
                            SELECT i.period FROM pix.identifier_period i WHERE i.carried_id = c.id
                        ) END,
                        CASE WHEN h.dated THEN (
                            SELECT i.over_at FROM pix.identifier_period i WHERE i.carried_id = c.id
                        ) END, false"
    };
    (dated, lapsed) => {
        "AND NOT coalesce(CASE WHEN h.dated THEN (
                       SELECT i.over_at <= now() FROM pix.identifier_period i WHERE i.carried_id = c.id
                   ) END, false)"
    };
    (dated, waiting) => {
        concat!(
            "UNION ALL
                 SELECT h.person_id, w.*
                 FROM held h CROSS JOIN LATERAL (
                     SELECT a.domain_id, d.system, a.identifier_sealed, a.identifier_value,
                            a.identifier_hmac, d.identifier_type, a.period, a.over_at, a.alone
                     FROM pix.identifier_ahead a
                     JOIN pix.identifier_domain d ON d.id = a.domain_id
                     WHERE h.dated AND ",
            begun!("h.id", "h.head_version"),
            "
                       AND d.kind = 'authoritative' AND d.retired_at IS NULL
                       AND NOT EXISTS (
                           SELECT 1 FROM pix.source_record o
                           WHERE o.domain_id = a.domain_id
                             AND o.identifier_hmac = a.identifier_hmac
                             AND (o.own_over_at IS NULL OR o.own_over_at > now())
                       )
                     OFFSET 0
                 ) w"
        )
    };
    (dated, unread) => {
        ""
    };
}

pub(super) use dating;

/// The identifiers of the persons asked for, as the CTE `identified`: their records' own
/// (`part` 0, by record id) and the authoritative ones they carry with no record of their
/// own (`part` 1, by HMAC), both from the records read once as `held` (`held_records!`).
///
/// A carried identifier whose period is over is none of them, one a record is fed under
/// is marked `over`, one that has begun and waits beside its record is there (`begun!`),
/// and a number held twice has the period that began `alone`, or else the one that lasts longest.
/// Only a record that is `dated` has its periods read. The `undated` form reads none: a row of `part` 2 names each person
/// with such a record, and the other rows of that person hold for nothing.
macro_rules! identified_cte {
    ($held:ident, $form:ident) => {
        concat!(
            "held AS MATERIALIZED (
             ",
            held_records!($held),
            "
         ),
         identified (person_id, domain_id, system, sealed, plain, part, rid, hmac, itype,
                     period, over) AS (
             SELECT h.person_id, h.domain_id, d.system, h.identifier_sealed, h.identifier_value,
                    0, h.id, NULL::bytea, d.identifier_type,
                    ",
            dating!($form, own),
            ",
                    coalesce(h.own_over_at <= now(), false)
             FROM held h
             JOIN pix.identifier_domain d ON d.id = h.domain_id
             WHERE d.retired_at IS NULL
             UNION ALL
             SELECT * FROM (
                 SELECT DISTINCT ON (n.person_id, n.system, n.hmac)
                        n.person_id, n.domain_id, n.system, n.sealed, n.plain,
                        1, NULL::uuid, n.hmac, n.itype, n.period, false
                 FROM (
                 SELECT h.person_id, c.domain_id, d.system, c.identifier_sealed,
                        c.identifier_value, c.identifier_hmac, d.identifier_type,
                        ",
            dating!($form, carried),
            "
                 FROM held h
                 JOIN pix.carried_identifier c
                   ON c.record_id = h.id AND c.version = h.head_version
                 JOIN pix.identifier_domain d ON d.id = c.domain_id
                 WHERE d.kind = 'authoritative' AND d.retired_at IS NULL
                   ",
            dating!($form, lapsed),
            "
                   AND NOT EXISTS (
                       SELECT 1 FROM pix.source_record o
                       WHERE o.domain_id = c.domain_id
                         AND o.identifier_hmac = c.identifier_hmac
                         AND (o.own_over_at IS NULL OR o.own_over_at > now())
                   )
                 ",
            dating!($form, waiting),
            "
                 ) n (person_id, domain_id, system, sealed, plain, hmac, itype, period, over_at,
                        alone)
                 ORDER BY n.person_id, n.system, n.hmac, n.alone DESC, n.over_at DESC NULLS FIRST
             ) carried
             ",
            dating!($form, unread),
            "
         )"
        )
    };
}

pub(super) use identified_cte;
