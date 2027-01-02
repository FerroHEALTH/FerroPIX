// SPDX-FileCopyrightText: Cadasto B.V.
// SPDX-License-Identifier: BUSL-1.1

//! What a pair's page shows beside its two records: what a link would do to
//! the two persons, and the other pairs in the queue that scored against
//! either record (`docs/architecture.md` §5.3 and §12.4).
//!
//! A link of records in two persons merges the newer person into the older,
//! as the steward's decision does, so the newer person's identifiers move;
//! a domain in which both persons hold a record holds two identifiers after
//! it. Where a domain gives a person one identifier and the two persons hold
//! different ones, the link is refused, and the page names them. Identifiers
//! are told apart by their value in the store, never by what the mask shows.
//! No specification governs the page: our own design.

use std::collections::BTreeSet;

use ferropix_operator_api::candidate::{
    Agreement, CandidateRecord, Evidence, IdentifierConflict, LinkEffect, OtherPair, PairSide,
    PersonIdentifier,
};
use ferropix_operator_api::patient::{DomainKind, DomainRef, Masked};
use ferropix_operator_api::person::{IdentifierHandle, IdentifierRow};
use sqlx::PgConnection;
use uuid::Uuid;

use crate::feed::waiting::reports::reported;
use crate::operator::candidates::{QUEUE_ORDER, evidence};
use crate::operator::person::{UTC, carried};
use crate::operator::{OperatorError, demographics, domain_kind, grade, opened};
use crate::store::demographics::patient;
use crate::store::held;
use crate::store::record::PersonId;
use crate::store::seal::Sealer;

/// Reads what linking the records `a` and `b` would do.
///
/// # Errors
///
/// Returns [`OperatorError`] when the store cannot be read or a sealed value
/// does not open.
pub async fn effect(
    connection: &mut PgConnection,
    sealer: &Sealer,
    a: &CandidateRecord,
    b: &CandidateRecord,
) -> Result<LinkEffect, OperatorError> {
    let person = |record: &CandidateRecord| {
        Uuid::try_parse(&record.person).map_err(|_unread| OperatorError::Unadmitted("person id"))
    };
    let (first, second) = (person(a)?, person(b)?);
    let carried = carried(connection, sealer, &[first, second]).await?;
    let mut effect = link(a, b, &carried);
    effect.conflicts = conflicts(connection, sealer, first, second).await?;
    Ok(effect)
}

/// One identifier of a domain two persons hold different ones in: the
/// person, the domain and the value, sealed or plain.
#[derive(sqlx::FromRow)]
struct ConflictRow {
    person: Uuid,
    domain_id: Uuid,
    system: String,
    name: String,
    kind: String,
    sealed: Option<Vec<u8>>,
    plain: Option<String>,
}

/// Reads the domains in which the persons `first` and `second` hold different
/// identifiers and a person has one, with what each holds, masked.
///
/// # Errors
///
/// Returns [`OperatorError`] when the store cannot be read or a sealed value
/// does not open.
pub async fn conflicts(
    connection: &mut PgConnection,
    sealer: &Sealer,
    first: Uuid,
    second: Uuid,
) -> Result<Vec<IdentifierConflict>, OperatorError> {
    let domains = held::contradictions(
        connection,
        PersonId::from_uuid(first),
        PersonId::from_uuid(second),
    )
    .await?;
    if domains.is_empty() {
        return Ok(Vec::new());
    }
    let domains: Vec<Uuid> = domains.into_iter().collect();
    let rows: Vec<ConflictRow> = sqlx::query_as(concat!(
        "SELECT DISTINCT ON (d.system, l.person_id, i.hmac)
                l.person_id AS person, d.id AS domain_id, d.system, d.name, d.kind,
                i.sealed, i.plain
         FROM ",
        held::held_identifiers!(),
        "
         WHERE l.person_id IN ($1, $2) AND upper_inf(l.valid) AND d.id = ANY($3)
         ORDER BY d.system, l.person_id, i.hmac",
    ))
    .bind(first)
    .bind(second)
    .bind(&domains)
    .fetch_all(&mut *connection)
    .await?;
    let mut found: Vec<IdentifierConflict> = Vec::with_capacity(domains.len());
    for row in rows {
        let value = opened(
            sealer,
            row.domain_id,
            row.sealed.as_deref(),
            row.plain.as_deref(),
        )?;
        let last = Masked::of(value.expose());
        if found
            .last()
            .is_none_or(|conflict| conflict.domain.system != row.system)
        {
            found.push(IdentifierConflict {
                domain: DomainRef {
                    id: row.domain_id.to_string(),
                    system: row.system,
                    name: row.name,
                    kind: domain_kind(&row.kind)?,
                },
                first: Vec::new(),
                second: Vec::new(),
            });
        }
        if let Some(conflict) = found.last_mut() {
            if row.person == first {
                conflict.first.push(last);
            } else {
                conflict.second.push(last);
            }
        }
    }
    Ok(found)
}

/// Returns what linking the records `a` and `b` would do, the conflicts
/// aside, with `carried` the identifiers both persons' records carry with no
/// record of their own, each value once.
fn link(a: &CandidateRecord, b: &CandidateRecord, carried: &[IdentifierRow]) -> LinkEffect {
    // NOTE: no specification governs this: our own design; the steward's link
    // keeps the person whose uuidv7 id sorts first, the older (feed::steward).
    let (survivor, merged) = if a.person <= b.person { (a, b) } else { (b, a) };
    if survivor.person == merged.person {
        return LinkEffect {
            survivor: survivor.person.clone(),
            moves: Vec::new(),
            shared: Vec::new(),
            authoritative: authoritative(&[survivor], carried),
            conflicts: Vec::new(),
        };
    }
    let held = |record: &CandidateRecord| -> BTreeSet<String> {
        record
            .identifiers
            .iter()
            .filter(|row| matches!(row.handle, IdentifierHandle::Record(_)))
            .map(|row| row.domain.system.clone())
            .collect()
    };
    let in_merged = held(merged);
    let mut shared: Vec<DomainRef> = Vec::new();
    for row in &survivor.identifiers {
        if matches!(row.handle, IdentifierHandle::Record(_))
            && in_merged.contains(&row.domain.system)
            && !shared
                .iter()
                .any(|domain| domain.system == row.domain.system)
        {
            shared.push(row.domain.clone());
        }
    }
    LinkEffect {
        survivor: survivor.person.clone(),
        moves: merged.identifiers.iter().map(shown).collect(),
        shared,
        authoritative: authoritative(&[survivor, merged], carried),
        conflicts: Vec::new(),
    }
}

/// Returns the identifier `row` as a link's effect names it.
fn shown(row: &IdentifierRow) -> PersonIdentifier {
    PersonIdentifier {
        domain: row.domain.clone(),
        last: row.last.clone(),
    }
}

/// Returns the identifiers of authoritative domains the persons of `records`
/// hold: those with a record of their own, which no two records share, then
/// the `carried` ones.
fn authoritative(records: &[&CandidateRecord], carried: &[IdentifierRow]) -> Vec<PersonIdentifier> {
    records
        .iter()
        .flat_map(|record| &record.identifiers)
        .filter(|row| matches!(row.handle, IdentifierHandle::Record(_)))
        .chain(carried)
        .filter(|row| row.domain.kind == DomainKind::Authoritative)
        .map(shown)
        .collect()
}

/// One other pair as the store holds it.
#[derive(sqlx::FromRow)]
struct OtherRow {
    id: Uuid,
    shares_a: bool,
    record: Uuid,
    head_version: i32,
    person: Uuid,
    domain_id: Uuid,
    system: String,
    name: String,
    kind: String,
    demographics: String,
    score: f64,
    grade: String,
    evidence: Option<Vec<u8>>,
    created_at: String,
    deferred_until: Option<String>,
}

/// What a pair beside the one shown rests on.
pub(super) struct Beside {
    /// Its other record and the version listed.
    pub(super) record: (Uuid, i32),
    /// Whether it shares the first record of the one shown, else the second.
    pub(super) shares_a: bool,
    /// Its evidence.
    pub(super) evidence: Evidence,
}

/// Reads the pairs that wait, deferred ones too, other than `id` and hold `record_a` or
/// `record_b`, in the queue's order.
///
/// # Errors
///
/// Returns [`OperatorError`] when the store cannot be read or a stored
/// value does not read.
pub(super) async fn others(
    connection: &mut PgConnection,
    id: Uuid,
    record_a: Uuid,
    record_b: Uuid,
) -> Result<Vec<(OtherPair, Beside)>, OperatorError> {
    let rows: Vec<OtherRow> = sqlx::query_as(sqlx::AssertSqlSafe(format!(
        "SELECT c.id, $2 IN (c.record_a, c.record_b) AS shares_a,
                r.id AS record, r.head_version,
                l.person_id AS person, d.id AS domain_id, d.system, d.name, d.kind,
                v.demographics::text AS demographics, c.score, c.grade, c.evidence,
                to_char(c.created_at AT TIME ZONE 'UTC', '{UTC}') AS created_at,
                CASE WHEN c.status = 'deferred' THEN
                    to_char(c.deferred_until AT TIME ZONE 'UTC', '{UTC}') END AS deferred_until
         FROM pix.candidate c
         CROSS JOIN LATERAL (
             SELECT CASE WHEN c.record_a IN ($2, $3) THEN c.record_b ELSE c.record_a END AS record
         ) o
         JOIN pix.source_record r ON r.id = o.record
         JOIN pix.identifier_domain d ON d.id = r.domain_id
         JOIN pix.source_record_version v ON v.record_id = r.id AND v.version = r.head_version
         JOIN pix.link l ON l.record_id = o.record AND upper_inf(l.valid)
         WHERE c.status IN ('open', 'deferred') AND c.id <> $1
           AND (c.record_a IN ($2, $3) OR c.record_b IN ($2, $3))
         ORDER BY {QUEUE_ORDER}"
    )))
    .bind(id)
    .bind(record_a)
    .bind(record_b)
    .fetch_all(&mut *connection)
    .await?;
    rows.into_iter()
        .map(|row| {
            let read = evidence(row.evidence.as_deref())?;
            let patient = patient(&row.demographics)?;
            let pair = OtherPair {
                id: row.id.to_string(),
                shares: if row.shares_a {
                    PairSide::A
                } else {
                    PairSide::B
                },
                person: row.person.to_string(),
                domain: DomainRef {
                    id: row.domain_id.to_string(),
                    system: row.system,
                    name: row.name,
                    kind: domain_kind(&row.kind)?,
                },
                summary: demographics::shown(demographics::of(&patient)),
                death: reported(&patient),
                before: Vec::new(),
                score: row.score,
                grade: grade(&row.grade)?,
                differs: read
                    .fields
                    .iter()
                    .filter(|field| {
                        matches!(field.agreement, Agreement::Disagree | Agreement::Partial)
                    })
                    .map(|field| field.field.clone())
                    .collect(),
                created_at: row.created_at,
                deferred_until: row.deferred_until,
            };
            let beside = Beside {
                record: (row.record, row.head_version),
                shares_a: row.shares_a,
                evidence: read,
            };
            Ok((pair, beside))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use ferropix_operator_api::candidate::{Birth, CandidateRecord};
    use ferropix_operator_api::patient::{
        Demographics, DomainKind, DomainRef, Masked, PersonStatus,
    };
    use ferropix_operator_api::person::{IdentifierHandle, IdentifierRow, RecordState};

    use super::link;

    fn row(system: &str, kind: DomainKind, last: &str, own: bool) -> IdentifierRow {
        IdentifierRow {
            handle: if own {
                IdentifierHandle::Record(format!("record-{system}"))
            } else {
                IdentifierHandle::Carried(format!("carried-{system}"))
            },
            domain: DomainRef {
                id: format!("id-{system}"),
                system: system.to_owned(),
                name: system.to_owned(),
                kind,
            },
            last: Masked(last.to_owned()),
            state: RecordState::Active,
            retired: false,
            last_fed: None,
            link: None,
        }
    }

    fn record(person: &str, identifiers: Vec<IdentifierRow>) -> CandidateRecord {
        CandidateRecord {
            id: format!("record-of-{person}"),
            version: 1,
            head_version: 1,
            domain: DomainRef {
                id: String::from("d"),
                system: String::from("urn:d"),
                name: String::from("d"),
                kind: DomainKind::Local,
            },
            demographics: Demographics::default(),
            birth: Birth::NotStated,
            death: None,
            before: Vec::new(),
            began_at: String::from("2026-06-01T00:00:00Z"),
            person: person.to_owned(),
            person_status: PersonStatus::Active,
            records: 1,
            identifiers,
        }
    }

    #[test]
    fn a_link_moves_the_newer_person_s_identifiers_and_names_the_shared_domains() {
        let older = record(
            "0193f2a3-0000-7000-8000-000000000001",
            vec![
                row("urn:hospital", DomainKind::Local, "471", true),
                row("urn:bsn", DomainKind::Authoritative, "123", false),
            ],
        );
        let newer = record(
            "0193f2a4-0000-7000-8000-000000000002",
            vec![
                row("urn:practice", DomainKind::Local, "218", true),
                row("urn:hospital", DomainKind::Local, "999", true),
            ],
        );
        let bsn = [row("urn:bsn", DomainKind::Authoritative, "123", false)];
        let effect = link(&newer, &older, &bsn);
        assert_eq!(older.person, effect.survivor, "the older person survives");
        assert_eq!(2, effect.moves.len(), "the newer person's identifiers move");
        assert_eq!(
            vec!["urn:hospital"],
            effect
                .shared
                .iter()
                .map(|d| d.system.as_str())
                .collect::<Vec<_>>()
        );
        assert_eq!(1, effect.authoritative.len());
        let same = link(&older, &older, &bsn);
        assert!(same.moves.is_empty() && same.shared.is_empty());
    }

    #[test]
    fn two_authoritative_identifiers_that_end_alike_are_both_listed() {
        let bsn = || row("urn:bsn", DomainKind::Authoritative, "333", false);
        let older = record("0193f2a3-0000-7000-8000-000000000001", vec![bsn()]);
        let newer = record("0193f2a4-0000-7000-8000-000000000002", vec![bsn()]);
        let effect = link(&older, &newer, &[bsn(), bsn()]);
        assert_eq!(2, effect.authoritative.len(), "the mask tells no two apart");
    }
}
