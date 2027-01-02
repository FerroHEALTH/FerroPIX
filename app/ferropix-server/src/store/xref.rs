// SPDX-FileCopyrightText: Cadasto B.V.
// SPDX-License-Identifier: BUSL-1.1

//! The cross-reference of one identifier, as a PIX query reads it.
//!
//! The record is found by `(domain, hmac)` of the value its domain's rule
//! normalises; a record the Source subsumed is followed to its survivor
//! (PIXm 3.1.0 §2:3.104.4.2.3: the references to the subsumed identifier are
//! replaced by the survivor's); its open link names the person, followed
//! through `merged_into` to the active survivor; and the answer is every
//! identifier of every open link of that person, each in its domain (PIXm
//! 3.1.0 §2:3.83.4.1.3). A removed identifier is not found (§2:3.104.4.3.3).
//! The read takes no lock (`docs/architecture.md` §4.3).
//!
//! An identifier in an `authoritative` domain that no record of its own
//! holds, such as a BSN the Sources' Patients carry and no Source feeds, is
//! found through the current versions that carry it, and is answered among
//! the person's identifiers (#167). Carried in records of two persons, it is
//! [`Lookup::Ambiguous`], with the moment that ends it when the number is only being
//! handed on (#1480). No specification governs these rules: our own
//! design.
//!
//! An identifier whose period has begun and that the pass of [`crate::feed::ended`] has
//! not written to its record yet is read where it waits (`begun!`), so a number
//! begins at its first moment however many begin with it (#1346).
//!
//! [`query`] reads all of it in one statement under one snapshot, with the
//! target domains a query names and the person's pseudonyms (#715). The
//! HMAC is keyed by the domain's id, so the id is known before the statement
//! is sent: [`DomainIds`] keeps each system's id once read, which holds
//! because a domain's system never changes and a domain is never deleted.
//! The statement reads the domain row by that id, so whether the domain is
//! retired is read from the store on every query.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::{PoisonError, RwLock};

use ferropix_operator_api::patient::IdentifierType;
use jiff::{RoundMode, Timestamp, TimestampRound, Unit};
use sqlx::postgres::PgRow;
use sqlx::{FromRow as _, PgConnection};
use uuid::Uuid;

use crate::config::section::pseudonym::Clients;
use crate::store::identifier::Rule;
use crate::store::pseudonym::PseudonymDomain;
use crate::store::record::{self, DomainId, PersonId};
use crate::store::seal::{IdentifierValue, SealError, Sealer};
use crate::store::{Store, StoreError};

mod identified;

use identified::{dating, held_records, identified_cte};

/// The hops a chain of subsumed records or merged persons is followed.
const MAX_HOPS: i32 = 64;

/// The condition that `a` of `pix.identifier_ahead` is an identifier the record in the
/// row `$record`, whose head version is `$head`, holds from now on, and that is not
/// written to it yet.
macro_rules! begun {
    ($record:literal, $head:literal) => {
        concat!(
            "a.record_id = ",
            $record,
            " AND a.due_at IS NOT NULL AND a.from_at <= now()
               AND (a.over_at IS NULL OR a.over_at > now())
               AND pix.still_ahead(a.record_id, a.version, ",
            $head,
            ")"
        )
    };
}

pub(crate) use begun;

/// The condition that `a` of `pix.identifier_ahead` is a period of the identifier the record in the
/// row `$record` of `pix.source_record` is fed under that waits beside it, or has begun and is not
/// written to it yet (#1439).
macro_rules! own_waiting {
    ($record:literal) => {
        concat!(
            $record,
            ".dated AND a.record_id = ",
            $record,
            ".id AND a.domain_id = ",
            $record,
            ".domain_id AND a.identifier_hmac = ",
            $record,
            ".identifier_hmac AND a.due_at IS NOT NULL
               AND (a.over_at IS NULL OR a.over_at > now())
               AND pix.still_ahead(a.record_id, a.version, ",
            $record,
            ".head_version)"
        )
    };
}

pub(crate) use own_waiting;

/// The condition of a read of the persons `$1`, an array of ids: `one` for an array of one
/// id, `many` for any other. [`by_count`] picks the statement.
///
/// PostgreSQL plans a statement over an array on each request, since it knows how many ids
/// the array holds and a plan it keeps is made for any number, and for one person the
/// planning costs many times what the read does. A plan for one id is as good for the next,
/// so it is kept. No specification governs this: our own design.
// NOTE: PostgreSQL 19, PREPARE, Notes: the generic plan is used when its cost "is not so much higher
// than the average custom-plan cost as to make repeated replanning seem preferable".
macro_rules! asked {
    (one) => {
        "= ($1::uuid[])[1]"
    };
    (many) => {
        "= ANY($1)"
    };
}

pub(crate) use asked;

/// Returns `one`, the statement written with `asked!(one)`, when `ids` is one id, and `many`
/// otherwise.
#[must_use]
pub(crate) const fn by_count(ids: &[Uuid], one: &'static str, many: &'static str) -> &'static str {
    if ids.len() == 1 { one } else { many }
}

/// The persons an identifier is cross-referenced to, as the CTEs ending in
/// `found`, over `$1` (the domain), `$2` (the HMAC) and `$3` (the hops).
///
/// A record fed under the identifier answers for it, and one that carries it only while
/// no other is `sure` to hold it: until the first moment its period may be over.
/// Once it is over the record answers for it no more (#1374), until the next period of it that waits
/// beside the record begins. Between the two nobody has it (#1439). A record its Source subsumed
/// answers as well, for its survivor.
///
/// `span` holds the first moment of the period, the first at which it may be over and the one from
/// which it is over everywhere, each `NULL` when it is not known or there is none. Of a person in
/// `found`, `doubt` is `NULL` unless every period they have may be over already (#1480).
macro_rules! persons_ctes {
    () => {
        concat!("WITH RECURSIVE chain (id, replaced_by, removed, hops, held, sure, span) AS (
             SELECT r.id, r.replaced_by, r.removed_at IS NOT NULL, 0,
                    r.own_over_at IS NULL OR r.own_over_at > now() OR n.from_at <= now(),
                    r.own_doubt_at IS NULL OR r.own_doubt_at > now()
                        OR (n.from_at IS NOT NULL
                            AND coalesce(n.doubt_at, n.over_at, 'infinity') > now()),
                    CASE WHEN r.own_over_at > now()
                          AND (n.from_at IS NULL OR n.from_at > r.own_over_at)
                         THEN ARRAY[r.own_from_at, r.own_doubt_at, r.own_over_at]
                         ELSE ARRAY[CASE WHEN n.from_at > r.own_over_at THEN n.from_at
                                         ELSE r.own_from_at END, n.doubt_at, n.over_at] END
             FROM pix.source_record r
             LEFT JOIN LATERAL (
                 SELECT a.from_at, a.doubt_at, a.over_at FROM pix.identifier_ahead a
                 WHERE r.own_doubt_at <= now() AND ", own_waiting!("r"), "
                 ORDER BY a.from_at LIMIT 1
             ) n ON true
             WHERE r.domain_id = $1 AND r.identifier_hmac = $2
               AND (r.own_over_at IS NULL OR r.own_over_at > now() OR n.from_at IS NOT NULL)
             UNION ALL
             SELECT r.id, r.replaced_by, r.removed_at IS NOT NULL, c.hops + 1, c.held, c.sure,
                    c.span
             FROM pix.source_record r JOIN chain c ON r.id = c.replaced_by
             WHERE c.hops < $3
         ),
         start (id, span) AS (
             SELECT l.person_id, s.span
             FROM chain s
             JOIN pix.link l ON l.record_id = s.id AND upper_inf(l.valid)
             WHERE s.replaced_by IS NULL AND NOT s.removed AND s.held
             UNION ALL
             SELECT l.person_id, CASE WHEN r.dated THEN (
                 SELECT ARRAY[i.from_at, i.doubt_at, i.over_at] FROM pix.identifier_period i
                 WHERE i.carried_id = c.id
             ) END
             FROM pix.carried_identifier c
             JOIN pix.identifier_domain d ON d.id = c.domain_id
             JOIN pix.source_record r ON r.id = c.record_id AND r.head_version = c.version
             JOIN pix.link l ON l.record_id = r.id AND upper_inf(l.valid)
             WHERE c.domain_id = $1 AND c.identifier_hmac = $2
               AND d.kind = 'authoritative'
               AND r.active AND r.removed_at IS NULL
               AND NOT coalesce(CASE WHEN r.dated THEN (
                   SELECT i.over_at <= now() FROM pix.identifier_period i WHERE i.carried_id = c.id
               ) END, false)
               AND NOT EXISTS (SELECT 1 FROM chain WHERE sure)
             UNION ALL
             SELECT l.person_id, ARRAY[a.from_at, a.doubt_at, a.over_at]
             FROM pix.identifier_ahead a
             JOIN pix.source_record r ON ", begun!("r.id", "r.head_version"), "
             JOIN pix.link l ON l.record_id = r.id AND upper_inf(l.valid)
             WHERE a.domain_id = $1 AND a.identifier_hmac = $2
               AND r.active AND r.removed_at IS NULL
               AND NOT EXISTS (SELECT 1 FROM chain WHERE sure)
         ),
         people (id, merged_into, hops, span) AS (
             SELECT p.id, p.merged_into, 0, s.span
             FROM start s JOIN pix.person p ON p.id = s.id
             UNION ALL
             SELECT p.id, p.merged_into, q.hops + 1, q.span
             FROM pix.person p JOIN people q ON p.id = q.merged_into
             WHERE q.hops < $3
         ),
         found (id, begins, doubt, ends) AS (
             SELECT id, CASE WHEN bool_and(span[1] IS NOT NULL) THEN min(span[1]) END,
                    CASE WHEN bool_and((span[2] <= now()) IS TRUE) THEN max(span[2]) END,
                    CASE WHEN bool_and(span[3] IS NOT NULL) THEN max(span[3]) END
             FROM people WHERE merged_into IS NULL GROUP BY id
         )")
    };
}

/// The statement of [`query`]: `$1` the domain, `$2` the HMAC (`NULL` for a
/// value the domain's rule refuses), `$3` the hops, `$4` the target systems
/// and `$5` whether the pseudonymisation domains are read. Each row's first
/// column names its part: 0 the domain, 1 a person found, 2 an identifier
/// of the one person found, 3 a target, 4 a pseudonymisation domain. The
/// rows come in part order, each part in the order [`assemble`] keeps:
/// persons by id, identifiers by part, record id and HMAC, targets as asked
/// and pseudonymisation domains by namespace.
///
/// `handed` is the moment from which one person has the number: all of them but one leave it, that
/// one states a start no earlier than the others may have left and keeps it beyond the moment, and
/// no other period of it begins before. Without it the number is open for another reason.
///
/// `given` is what [`crate::store::pseudonym`] reads as the pseudonym given back
/// last, in one read of the person instead of one for each domain.
const QUERY: &str = concat!(
    persons_ctes!(),
    ",
     handed (moment) AS (
         SELECT h.moment
         FROM (
             SELECT max(ends) FILTER (WHERE doubt IS NOT NULL), max(doubt), count(*), count(doubt),
                    min(begins) FILTER (WHERE doubt IS NULL), min(ends) FILTER (WHERE doubt IS NULL)
             FROM found
         ) h (moment, doubt, persons, leaving, begins, ends)
         WHERE h.persons > 1 AND h.persons = h.leaving + 1 AND h.begins >= h.doubt
           AND (h.ends IS NULL OR h.ends > h.moment) AND NOT EXISTS (
             SELECT 1 FROM pix.identifier_ahead a
             JOIN pix.source_record r ON r.id = a.record_id
             WHERE a.domain_id = $1 AND a.identifier_hmac = $2 AND a.due_at IS NOT NULL
               AND a.from_at > now() AND a.from_at <= h.moment
               AND pix.still_ahead(a.record_id, a.version, r.head_version)
         )
     ),
     pick (id) AS (
         SELECT id FROM found WHERE (SELECT count(*) FROM found) = 1
     ),
     merged (id, hops) AS (
         SELECT p.id, 1 FROM pix.person p JOIN pick ON p.merged_into = pick.id
         UNION ALL
         SELECT p.id, m.hops + 1
         FROM pix.person p JOIN merged m ON p.merged_into = m.id
         WHERE m.hops < $3
     ),
     given (domain_id, value) AS MATERIALIZED (
         SELECT DISTINCT ON (s.domain_id) s.domain_id, s.value
         FROM pix.person holder JOIN pix.pseudonym s ON s.person_id = holder.id
         WHERE holder.merged_into = (SELECT id FROM pick) AND s.returned
         ORDER BY s.domain_id, holder.changed_at DESC, holder.id DESC
     ),
     ",
    identified_cte!(one, dated),
    "
     SELECT part, id, text, sealed, plain, consumers, readers, flag, value, olds, moment FROM (
         SELECT 0 AS part, d.id AS id, NULL::text AS text, NULL::bytea AS sealed,
                NULL::text AS plain, NULL::text[] AS consumers,
                NULL::text[] AS readers,
                d.retired_at IS NOT NULL AS flag, NULL::uuid AS value,
                NULL::uuid[] AS olds, NULL::bigint AS moment,
                0 AS sub, NULL::uuid AS rid, NULL::bytea AS hmac, 0::bigint AS ord
         FROM pix.identifier_domain d WHERE d.id = $1
         UNION ALL
         SELECT 1, id, NULL, NULL, NULL, NULL, NULL, NULL, NULL, NULL,
                (SELECT (extract(epoch FROM moment) * 1000000)::bigint FROM handed),
                0, id, NULL, 0
         FROM found
         UNION ALL
         SELECT 2, domain_id, system, sealed, plain, NULL, NULL, NULL, NULL, NULL, NULL, part,
                rid, hmac, 0
         FROM identified WHERE NOT over
         UNION ALL
         SELECT 3, NULL, t.system, NULL, NULL, NULL, NULL,
                EXISTS (
                    SELECT 1 FROM pix.identifier_domain d
                    WHERE d.system = t.system AND d.retired_at IS NULL
                ),
                NULL, NULL, NULL, 0, NULL, NULL, t.ord
         FROM unnest($4::text[]) WITH ORDINALITY AS t (system, ord)
         UNION ALL
         SELECT 4, p.id, p.namespace, NULL, NULL, p.consumer_client_ids,
                p.reader_client_ids,
                p.retired_at IS NOT NULL, coalesce(s.value, g.value),
                (SELECT array_agg(o.value ORDER BY o.minted_at, o.value)
                 FROM merged m JOIN pix.pseudonym o
                   ON o.person_id = m.id AND o.domain_id = p.id
                      AND o.value IS DISTINCT FROM coalesce(s.value, g.value)),
                NULL, 0, NULL, NULL, 0
         FROM pix.pseudonym_domain p
         LEFT JOIN pix.pseudonym s
           ON s.domain_id = p.id AND s.person_id = (SELECT id FROM pick)
         LEFT JOIN given g ON g.domain_id = p.id
         WHERE $5 AND (
             p.namespace = ANY($4::text[])
             OR (cardinality($4::text[]) = 0
                 AND p.retired_at IS NULL
                 AND (coalesce(s.value, g.value) IS NOT NULL
                      OR EXISTS (SELECT 1 FROM merged m JOIN pix.pseudonym o
                                 ON o.person_id = m.id AND o.domain_id = p.id)))
         )
     ) parts
     ORDER BY part, sub, rid, hmac, text, ord",
);

/// What the store holds for one identifier.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Lookup {
    /// The domain is unknown or retired (PIXm 3.1.0 §2:3.83.4.2.2.3).
    UnknownDomain,
    /// The domain is known and the identifier is not, or was removed
    /// (§2:3.83.4.2.2.2, §2:3.104.4.3.3).
    NotFound,
    /// The person the identifier is cross-referenced to, and every
    /// identifier the person holds.
    Found(CrossReference),
    /// The records the identifier finds are in more than one person.
    Ambiguous {
        /// The moment from which one person has it, a whole second, when it is only being handed
        /// on: its last day for the others is over at one place and not at another. `None` when
        /// a steward has to resolve it.
        until: Option<Timestamp>,
    },
}

/// The identifiers of one person.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CrossReference {
    /// The person.
    pub person: PersonId,
    /// Every identifier of every open link of the person, and every
    /// authoritative identifier those records carry that has no record of
    /// its own, each with its domain's system, ordered by system.
    pub identifiers: Vec<(String, IdentifierValue)>,
}

/// What a PIX query asks of the store.
#[derive(Debug, Clone, Copy)]
pub struct Ask<'a> {
    /// The system of the identifier's domain.
    pub system: &'a str,
    /// The identifier's value, as the request carries it.
    pub value: &'a str,
    /// The systems the query names as target domains.
    pub targets: &'a [&'a str],
    /// Whether the pseudonymisation domains are read: the ones `targets`
    /// names, and with no target the unretired ones the person holds a
    /// pseudonym in.
    pub pseudonyms: bool,
}

/// What the store answered a PIX query, from one snapshot.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Answered {
    /// The cross-reference of the identifier.
    pub lookup: Lookup,
    /// Each target system asked, in the order asked, with whether an
    /// unretired identifier domain has it as its system; empty for
    /// [`Lookup::UnknownDomain`].
    pub targets: Vec<(String, bool)>,
    /// The pseudonymisation domains [`Ask::pseudonyms`] reads, by
    /// namespace, each with what the person found holds in it.
    pub pseudonymised: Vec<Pseudonymised>,
}

/// What a person holds in one pseudonymisation domain.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Pseudonymised {
    /// The domain.
    pub domain: PseudonymDomain,
    /// The person's own pseudonym, or the one given back to it while it has
    /// none; `None` when it has neither.
    pub current: Option<Uuid>,
    /// The other pseudonyms of the persons merged into it, the oldest first.
    pub old: Vec<Uuid>,
}

impl Answered {
    /// The answer for a domain the store does not hold.
    const UNKNOWN: Self = Self {
        lookup: Lookup::UnknownDomain,
        targets: Vec::new(),
        pseudonymised: Vec::new(),
    };
}

/// The id of each identifier domain read, by system.
#[derive(Debug, Default)]
pub struct DomainIds(RwLock<BTreeMap<String, DomainId>>);

impl DomainIds {
    /// Returns the id kept for `system`.
    fn get(&self, system: &str) -> Option<DomainId> {
        self.0
            .read()
            .unwrap_or_else(PoisonError::into_inner)
            .get(system)
            .copied()
    }

    /// Keeps `id` for `system`.
    fn keep(&self, system: &str, id: DomainId) {
        self.0
            .write()
            .unwrap_or_else(PoisonError::into_inner)
            .insert(system.to_owned(), id);
    }

    /// Reads the id of `system` from the store and keeps it; `None` when no
    /// domain has the system.
    async fn fetch(
        &self,
        connection: &mut PgConnection,
        system: &str,
    ) -> Result<Option<DomainId>, StoreError> {
        let id = record::domain(&mut *connection, system)
            .await?
            .map(|domain| domain.id);
        match id {
            Some(id) => self.keep(system, id),
            None => {
                self.0
                    .write()
                    .unwrap_or_else(PoisonError::into_inner)
                    .remove(system);
            }
        }
        Ok(id)
    }
}

/// An identifier of the person as stored: domain, system, sealed value,
/// plain value.
type IdentifierRow = (Uuid, String, Option<Vec<u8>>, Option<String>);

/// An identifier of the person as stored, with its domain's identifier type
/// and the period it is valid for.
type TypedRow = (
    Uuid,
    String,
    Option<Vec<u8>>,
    Option<String>,
    String,
    Option<String>,
    bool,
);

/// A [`TypedRow`] read for one of several persons, its person first and its part last.
type PersonRow = (
    Uuid,
    Uuid,
    String,
    Option<Vec<u8>>,
    Option<String>,
    String,
    Option<String>,
    bool,
    i32,
);

/// One row of [`QUERY`]: part, id, text, sealed, plain, consumers, readers, flag,
/// value, olds, moment.
type QueryRow = (
    i32,
    Option<Uuid>,
    Option<String>,
    Option<Vec<u8>>,
    Option<String>,
    Option<Vec<String>>,
    Option<Vec<String>>,
    Option<bool>,
    Option<Uuid>,
    Option<Vec<Uuid>>,
    Option<i64>,
);

/// Reads the cross-reference `ask` names, with its targets and the
/// pseudonymisation domains it asks for, in one statement.
///
/// The first query of a domain sends one statement more, which reads its
/// id; so does each query of a system no domain has, which answers
/// [`Lookup::UnknownDomain`] after it.
///
/// # Errors
/// Returns [`StoreError::Query`] when a statement fails or answers a row of
/// a shape it cannot, [`StoreError::UnknownDomainKind`] for a domain of a
/// kind the schema does not admit, and [`StoreError::Seal`] when a sealed
/// value does not open under the store's keys.
pub async fn query(
    connection: &mut PgConnection,
    store: &Store,
    ask: &Ask<'_>,
) -> Result<Answered, StoreError> {
    let ids = store.domain_ids();
    let kept = ids.get(ask.system);
    let Some(domain) = (match kept {
        Some(id) => Some(id),
        None => ids.fetch(&mut *connection, ask.system).await?,
    }) else {
        return Ok(Answered::UNKNOWN);
    };
    let rows = read(&mut *connection, store.sealer(), domain, ask).await?;
    if let Some(answered) = assemble(rows, store.sealer(), ask)? {
        return Ok(answered);
    }
    // NOTE: no specification governs this: our own design; an id kept for a
    // system the store no longer holds under it is read again, once.
    if kept.is_none() {
        return Ok(Answered::UNKNOWN);
    }
    let Some(domain) = ids.fetch(&mut *connection, ask.system).await? else {
        return Ok(Answered::UNKNOWN);
    };
    let rows = read(connection, store.sealer(), domain, ask).await?;
    Ok(assemble(rows, store.sealer(), ask)?.unwrap_or(Answered::UNKNOWN))
}

/// Sends [`QUERY`] for `ask` in the domain `domain`.
async fn read(
    connection: &mut PgConnection,
    keys: &Sealer,
    domain: DomainId,
    ask: &Ask<'_>,
) -> Result<Vec<QueryRow>, StoreError> {
    // NOTE: PIXm 3.1.0 §2:3.83.4.2.2.2; a value its domain's rule refuses
    // names no record the store can hold, so it binds no HMAC and is not found.
    let hmac = Rule::of(ask.system)
        .normalise(ask.value)
        .ok()
        .map(|value| keys.hmac(domain.uuid(), &value).to_vec());
    let rows: Vec<QueryRow> = sqlx::query_as(QUERY)
        .bind(domain.uuid())
        .bind(hmac)
        .bind(MAX_HOPS)
        .bind(ask.targets)
        .bind(ask.pseudonyms)
        .fetch_all(&mut *connection)
        .await?;
    Ok(rows)
}

/// Returns the moment `micros` after the epoch, the next whole second when it is none: an HTTP
/// date has no parts of one (RFC 9110 §5.6.7), and no answer names an earlier moment.
fn whole_second(micros: i64) -> Result<Timestamp, StoreError> {
    Timestamp::from_microsecond(micros)
        .and_then(|at| {
            at.round(
                TimestampRound::new()
                    .smallest(Unit::Second)
                    .mode(RoundMode::Ceil),
            )
        })
        .map_err(|range| StoreError::from(sqlx::Error::Decode(Box::new(range))))
}

/// Assembles the rows of [`QUERY`]; `None` when the domain row is missing.
fn assemble(
    rows: Vec<QueryRow>,
    keys: &Sealer,
    ask: &Ask<'_>,
) -> Result<Option<Answered>, StoreError> {
    let mut retired = None;
    let mut persons = Vec::new();
    let mut handed = None;
    let mut held = Vec::new();
    let mut targets = Vec::with_capacity(ask.targets.len());
    let mut pseudonymised = Vec::new();
    for (part, id, text, sealed, plain, consumers, readers, flag, value, olds, moment) in rows {
        match (part, id, text, flag) {
            (0, Some(_), None, Some(flag)) => retired = Some(flag),
            (1, Some(person), None, None) => {
                persons.push(person);
                handed = moment;
            }
            (2, Some(domain), Some(system), None) => held.push((domain, system, sealed, plain)),
            (3, None, Some(system), Some(flag)) => targets.push((system, flag)),
            (4, Some(id), Some(namespace), Some(flag)) => pseudonymised.push(Pseudonymised {
                domain: PseudonymDomain {
                    id,
                    namespace,
                    clients: Clients {
                        consumers: consumers.unwrap_or_default(),
                        readers: readers.unwrap_or_default(),
                    },
                    retired: flag,
                },
                current: value,
                old: olds.unwrap_or_default(),
            }),
            _ => {
                return Err(StoreError::from(sqlx::Error::Protocol(String::from(
                    "a cross-reference row of an unknown shape",
                ))));
            }
        }
    }
    let Some(retired) = retired else {
        return Ok(None);
    };
    let lookup = if retired {
        Lookup::UnknownDomain
    } else {
        match persons.as_slice() {
            [] => Lookup::NotFound,
            [person] => Lookup::Found(CrossReference {
                person: PersonId::from_uuid(*person),
                identifiers: open(held, keys)?,
            }),
            _ => Lookup::Ambiguous {
                until: handed.map(whole_second).transpose()?,
            },
        }
    };
    Ok(Some(Answered {
        lookup,
        targets,
        pseudonymised,
    }))
}

/// Reads every active person an identifier is cross-referenced to.
///
/// The identifier is the one of HMAC `hmac` in the domain `domain`, and the
/// persons come in id order: the person of its record,
/// followed to the survivor of a subsumed record and a merged person, or the
/// persons of the current versions that carry it when it is authoritative
/// and has no record of its own.
///
/// # Errors
/// Returns [`StoreError::Query`] when the statement fails.
pub async fn persons(
    connection: &mut PgConnection,
    domain: Uuid,
    hmac: &[u8],
) -> Result<Vec<Uuid>, StoreError> {
    let persons: Vec<Uuid> = sqlx::query_scalar(concat!(
        persons_ctes!(),
        " SELECT id FROM found ORDER BY id"
    ))
    .bind(domain)
    .bind(hmac)
    .bind(MAX_HOPS)
    .fetch_all(&mut *connection)
    .await?;
    Ok(persons)
}

/// Reads every identifier of `person`: its records' own and the
/// authoritative ones they carry with no record of their own, ordered by
/// system, in one statement.
///
/// One a record is fed under whose period is over is left out, as in ITI-83. The PDQm
/// Supplier shows it as an old one ([`identifiers_of`]).
///
/// # Errors
/// Returns [`StoreError::Query`] when the statement fails, and
/// [`StoreError::Seal`] when a sealed value does not open under `keys`.
pub async fn identifiers(
    connection: &mut PgConnection,
    keys: &Sealer,
    person: Uuid,
) -> Result<Vec<Held>, StoreError> {
    held(
        connection,
        keys,
        person,
        concat!(
            "WITH pick (id) AS (SELECT $1::uuid), ",
            identified_cte!(one, dated),
            " SELECT domain_id, system, sealed, plain, itype, period, over FROM identified \
             WHERE NOT over ORDER BY part, rid, hmac"
        ),
    )
    .await
}

/// The statement of [`identifiers_of`] for one person, `$1` an array of its id (`asked!`).
const IDENTIFIERS_OF_ONE: &str = concat!(
    "WITH pick (id) AS (SELECT ($1::uuid[])[1]), ",
    identified_cte!(one, dated),
    " SELECT person_id, domain_id, system, sealed, plain, itype, period, over, part \
     FROM identified ORDER BY person_id, part, rid, hmac"
);

/// The statement of [`identifiers_of`] for any other number of persons, `$1` their ids, in
/// the form `$form` of `identified`.
macro_rules! identifiers_of_many {
    ($form:ident) => {
        concat!(
            "WITH ",
            identified_cte!(many, $form),
            " SELECT person_id, domain_id, system, sealed, plain, itype, period, over, part \
             FROM identified ORDER BY person_id, part, rid, hmac"
        )
    };
}

/// Reads every identifier of each of `persons` as [`identifiers`] reads one
/// person's, by person.
///
/// Those of several persons come in one statement, and in a second for the persons with a
/// record that is `dated`, for whom the first says nothing.
///
/// Both read one state of the store, and one moment of the clock, when `connection` is in a
/// transaction of one snapshot ([`Store::snapshot`]), as an answer's is.
///
/// # Errors
/// Returns [`StoreError::Query`] when a statement fails, and
/// [`StoreError::Seal`] when a sealed value does not open under `keys`.
pub async fn identifiers_of(
    connection: &mut PgConnection,
    keys: &Sealer,
    persons: &[Uuid],
) -> Result<BTreeMap<Uuid, Vec<Held>>, StoreError> {
    let mut rows = Rows::default();
    let first = by_count(persons, IDENTIFIERS_OF_ONE, identifiers_of_many!(undated));
    rows.read(&mut *connection, first, persons).await?;
    let dated: Vec<Uuid> = std::mem::take(&mut rows.dated).into_iter().collect();
    if !dated.is_empty() {
        rows.by_person.retain(|person, _| !dated.contains(person));
        rows.read(&mut *connection, identifiers_of_many!(dated), &dated)
            .await?;
    }
    rows.by_person
        .into_iter()
        .map(|(person, rows)| Ok((person, opened(keys, rows)?)))
        .collect()
}

/// The part of `identified` whose rows name a record whose periods were not read.
const UNREAD: i32 = 2;

/// What the statements of [`identifiers_of`] read.
#[derive(Default)]
struct Rows {
    /// The identifiers of each person, as stored.
    by_person: BTreeMap<Uuid, Vec<TypedRow>>,
    /// The persons with a record whose periods were not read.
    dated: BTreeSet<Uuid>,
}

impl Rows {
    /// Adds what `statement` reads of `persons`. Each row goes to its person as it comes,
    /// so no list of all of them is kept.
    async fn read(
        &mut self,
        connection: &mut PgConnection,
        statement: &'static str,
        persons: &[Uuid],
    ) -> Result<(), StoreError> {
        sqlx::query(statement)
            .bind(persons)
            .try_map(|row: PgRow| {
                let (person, domain, system, sealed, plain, kind, period, over, part) =
                    PersonRow::from_row(&row)?;
                if part == UNREAD {
                    self.dated.insert(person);
                } else {
                    let theirs = self.by_person.entry(person).or_default();
                    theirs.push((domain, system, sealed, plain, kind, period, over));
                }
                Ok(())
            })
            .fetch_all(&mut *connection)
            .await?;
        Ok(())
    }
}

/// Runs `statement`, one of the `identified` reads of `person`, and opens
/// each identifier it reads.
async fn held(
    connection: &mut PgConnection,
    keys: &Sealer,
    person: Uuid,
    statement: &'static str,
) -> Result<Vec<Held>, StoreError> {
    let rows: Vec<TypedRow> = sqlx::query_as(statement)
        .bind(person)
        .fetch_all(&mut *connection)
        .await?;
    opened(keys, rows)
}

/// Opens each of `rows`, ordered by system: the stable sort keeps a record's
/// own identifier before the carried ones of the same system.
fn opened(keys: &Sealer, mut rows: Vec<TypedRow>) -> Result<Vec<Held>, StoreError> {
    rows.sort_by(|left, right| left.1.cmp(&right.1));
    rows.into_iter()
        .map(|(domain, system, sealed, plain, kind, period, over)| {
            let kind = IdentifierType::from_code(&kind).ok_or_else(|| {
                StoreError::UnknownIdentifierType {
                    system: system.clone(),
                }
            })?;
            let value = open_one(keys, domain, sealed, plain)?;
            Ok(Held {
                system,
                kind,
                value,
                period: period.filter(|period| period != "/"),
                over,
            })
        })
        .collect()
}

/// Reads the identifiers `person` held before the last action that closed
/// one of its links.
///
/// They are the identifiers of every record whose link that action ended,
/// and the authoritative ones those records carry with no record of their
/// own, ordered by system. After a merge they are the identifiers the merged
/// person's records held, now the survivor's; after a removal, the removed
/// record's.
///
/// # Errors
/// Returns [`StoreError::Query`] when the statement fails, and
/// [`StoreError::Seal`] when a sealed value does not open under `keys`.
pub async fn closed_identifiers(
    connection: &mut PgConnection,
    keys: &Sealer,
    person: Uuid,
) -> Result<Vec<Held>, StoreError> {
    held(
        connection,
        keys,
        person,
        concat!(
            "WITH pick (id) AS (SELECT $1::uuid), ",
            identified_cte!(closed, dated),
            " SELECT domain_id, system, sealed, plain, itype, period, over FROM identified ORDER BY part, rid, hmac"
        ),
    )
    .await
}

/// One identifier of a person, with its domain's system and identifier type.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Held {
    /// The domain's system.
    pub system: String,
    /// The domain's identifier type.
    pub kind: IdentifierType,
    /// The value, opened.
    pub value: IdentifierValue,
    /// The period its Source states it is valid for, as [`crate::store::identifier::period`] reads
    /// it.
    pub period: Option<String>,
    /// Whether a record is fed under it and its period is over.
    pub over: bool,
}

/// Opens each stored identifier of `rows`, ordered by system: the stable
/// sort keeps a record's own before the carried ones of the same system.
fn open(
    mut rows: Vec<IdentifierRow>,
    keys: &Sealer,
) -> Result<Vec<(String, IdentifierValue)>, StoreError> {
    rows.sort_by(|left, right| left.1.cmp(&right.1));
    rows.into_iter()
        .map(|(domain, system, sealed, plain)| Ok((system, open_one(keys, domain, sealed, plain)?)))
        .collect()
}

/// Opens the identifier stored sealed or plain in `domain`.
fn open_one(
    keys: &Sealer,
    domain: Uuid,
    sealed: Option<Vec<u8>>,
    plain: Option<String>,
) -> Result<IdentifierValue, StoreError> {
    match (sealed, plain) {
        (Some(sealed), _) => Ok(keys.open(domain, &sealed)?),
        (None, Some(plain)) => Ok(IdentifierValue::new(plain).ok_or(SealError::Malformed)?),
        (None, None) => Err(StoreError::Seal(SealError::Malformed)),
    }
}
