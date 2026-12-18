// SPDX-FileCopyrightText: Cadasto B.V.
// SPDX-License-Identifier: BUSL-1.1

//! What a pair's page shows beside its two records: what a link would do to
//! the two persons, and the other pairs in the queue that scored against
//! either record (`docs/architecture.md` §5.3 and §12.4).
//!
//! A link of records in two persons merges the newer person into the older,
//! as the steward's decision does, so the newer person's identifiers move;
//! a domain in which both persons hold a record holds two identifiers after
//! it. No specification governs the page: our own design.

use std::collections::BTreeSet;

use ferropix_operator_api::candidate::{
    Agreement, CandidateRecord, LinkEffect, OtherPair, PairSide, PersonIdentifier,
};
use ferropix_operator_api::patient::{DomainKind, DomainRef};
use ferropix_operator_api::person::{IdentifierHandle, IdentifierRow};
use sqlx::PgConnection;
use uuid::Uuid;

use crate::operator::candidates::{IN_QUEUE, QUEUE_ORDER, evidence};
use crate::operator::person::UTC;
use crate::operator::{OperatorError, demographics, domain_kind, grade};

/// Returns what linking the records `a` and `b` would do.
#[must_use]
pub fn link(a: &CandidateRecord, b: &CandidateRecord) -> LinkEffect {
    // NOTE: no specification governs this: our own design; the steward's link
    // keeps the person whose uuidv7 id sorts first, the older (feed::steward).
    let (survivor, merged) = if a.person <= b.person { (a, b) } else { (b, a) };
    if survivor.person == merged.person {
        return LinkEffect {
            survivor: survivor.person.clone(),
            moves: Vec::new(),
            shared: Vec::new(),
            authoritative: authoritative(&survivor.identifiers, &[]),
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
        authoritative: authoritative(&survivor.identifiers, &merged.identifiers),
    }
}

/// Returns the identifier `row` as a link's effect names it.
fn shown(row: &IdentifierRow) -> PersonIdentifier {
    PersonIdentifier {
        domain: row.domain.clone(),
        masked: row.masked.clone(),
    }
}

/// Returns the identifiers of authoritative domains among `first` and
/// `second`, each masked value once.
fn authoritative(first: &[IdentifierRow], second: &[IdentifierRow]) -> Vec<PersonIdentifier> {
    let mut found: Vec<PersonIdentifier> = Vec::new();
    for row in first.iter().chain(second) {
        let identifier = shown(row);
        if row.domain.kind == DomainKind::Authoritative && !found.contains(&identifier) {
            found.push(identifier);
        }
    }
    found
}

/// One other pair as the store holds it.
#[derive(sqlx::FromRow)]
struct OtherRow {
    id: Uuid,
    shares_a: bool,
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
}

/// Reads the pairs in the queue other than `id` that hold `record_a` or
/// `record_b`, in the queue's order.
///
/// # Errors
///
/// Returns [`OperatorError`] when the store cannot be read or a stored
/// value does not read.
pub async fn others(
    connection: &mut PgConnection,
    id: Uuid,
    record_a: Uuid,
    record_b: Uuid,
) -> Result<Vec<OtherPair>, OperatorError> {
    let rows: Vec<OtherRow> = sqlx::query_as(sqlx::AssertSqlSafe(format!(
        "SELECT c.id, $2 IN (c.record_a, c.record_b) AS shares_a,
                l.person_id AS person, d.id AS domain_id, d.system, d.name, d.kind,
                v.demographics::text AS demographics, c.score, c.grade, c.evidence,
                to_char(c.created_at AT TIME ZONE 'UTC', '{UTC}') AS created_at
         FROM pix.candidate c
         CROSS JOIN LATERAL (
             SELECT CASE WHEN c.record_a IN ($2, $3) THEN c.record_b ELSE c.record_a END AS record,
                    CASE WHEN c.record_a IN ($2, $3) THEN c.b_version ELSE c.a_version END AS version
         ) o
         JOIN pix.source_record r ON r.id = o.record
         JOIN pix.identifier_domain d ON d.id = r.domain_id
         JOIN pix.source_record_version v ON v.record_id = o.record AND v.version = o.version
         JOIN pix.link l ON l.record_id = o.record AND upper_inf(l.valid)
         WHERE {IN_QUEUE} AND c.id <> $1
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
            Ok(OtherPair {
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
                summary: demographics::summary(Some(&row.demographics))?,
                score: row.score,
                grade: grade(&row.grade)?,
                differs: read
                    .fields
                    .into_iter()
                    .filter(|field| {
                        matches!(field.agreement, Agreement::Disagree | Agreement::Partial)
                    })
                    .map(|field| field.field)
                    .collect(),
                created_at: row.created_at,
            })
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use ferropix_operator_api::candidate::CandidateRecord;
    use ferropix_operator_api::patient::{
        Demographics, DomainKind, DomainRef, Masked, PersonStatus,
    };
    use ferropix_operator_api::person::{IdentifierHandle, IdentifierRow, RecordState};

    use super::link;

    fn row(system: &str, kind: DomainKind, masked: &str, own: bool) -> IdentifierRow {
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
            masked: Masked(masked.to_owned()),
            state: RecordState::Active,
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
                row("urn:hospital", DomainKind::Local, "•••471", true),
                row("urn:bsn", DomainKind::Authoritative, "•••123", false),
            ],
        );
        let newer = record(
            "0193f2a4-0000-7000-8000-000000000002",
            vec![
                row("urn:practice", DomainKind::Local, "•••218", true),
                row("urn:hospital", DomainKind::Local, "•••999", true),
            ],
        );
        let effect = link(&newer, &older);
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
        let same = link(&older, &older);
        assert!(same.moves.is_empty() && same.shared.is_empty());
    }
}
