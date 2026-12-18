// SPDX-FileCopyrightText: Cadasto B.V.
// SPDX-License-Identifier: BUSL-1.1

//! The ITI-119 match over the scorer.
//!
//! The input `Patient` is read as if it were a record, the records that
//! share a blocking key with it are scored by [`crate::matching::scorer`],
//! and each person is graded by its best record. The candidates are found by the configured blocking keys of
//! `docs/architecture.md` §5.2, as the feed finds them; the input's
//! identifiers in `local` domains are read by their HMAC, never compared in
//! clear. A person whose best score grades `certainly-not` is no match and
//! is left out. A merged person holds no record, so the match finds its
//! survivor (PDQm 3.2.0 §2:3.119.4.1.3, Case 8, the second option). PDQm
//! leaves the matching to the Supplier (§2:3.119.4.1.3): our own design.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;

use fhir_types::r4::patient::Patient;
use sqlx::PgConnection;
use uuid::Uuid;

use crate::config::section::domain::DomainKind;
use crate::config::section::matching::BlockingKey;
use crate::matching::blocking;
use crate::matching::features;
use crate::matching::scorer::{Grade, Scorer};
use crate::matching::subject::{IdentifierKey, Subject};
use crate::pdqm::PdqError;
use crate::store::StoreError;
use crate::store::blocking::{
    MATCH_BY_BLOCK, MATCH_BY_PHONETIC, MATCH_BY_POSTAL, MATCH_BY_SHARED, carried_keys,
};
use crate::store::identifier::Rule;
use crate::store::record;
use crate::store::seal::Sealer;

/// The fewest of the scorer's fields an input states before the answer
/// warns that the match rests on too little (PDQm 3.2.0 §2:3.119.4.1.3,
/// Case 10; the number is our own design).
pub const FEW_FIELDS: usize = 3;

/// One person the input matched.
#[derive(Clone, Copy, PartialEq)]
pub struct Found {
    /// The person.
    pub person: Uuid,
    /// The best score of the person's records, in `[0, 1]`.
    pub score: f64,
    /// The grade of that score.
    pub grade: Grade,
}

impl fmt::Debug for Found {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Found")
            .field("score", &self.score)
            .field("grade", &self.grade)
            .finish_non_exhaustive()
    }
}

/// What a match found.
#[derive(Debug, Clone, PartialEq)]
pub struct Matched {
    /// The persons, from the highest score to the lowest, ties by id.
    pub found: Vec<Found>,
    /// Whether the input states fewer than [`FEW_FIELDS`] of the scorer's
    /// fields.
    pub few_fields: bool,
}

/// A candidate record: id, person, scoring features and their version, and
/// the keys of every identifier its head carries.
type CandidateRow = (Uuid, Uuid, Option<Vec<u8>>, Option<i16>, Option<Vec<u8>>);

/// Matches `input` against the store with `scorer`, over the blocking keys
/// `keys`, with `sealer` giving the HMAC of the input's identifiers.
///
/// # Errors
/// Returns [`PdqError::Store`] when a statement fails or a candidate's
/// scoring features are stale or do not read.
pub async fn run(
    connection: &mut PgConnection,
    sealer: &Sealer,
    scorer: &Scorer,
    keys: &[BlockingKey],
    input: &Patient,
) -> Result<Matched, PdqError> {
    let subject = Subject::from_patient(input, local_keys(&mut *connection, sealer, input).await?);
    let local = &subject.local_identifiers;
    let few_fields = subject.stated() < FEW_FIELDS;
    let mut candidates: BTreeMap<Uuid, CandidateRow> = BTreeMap::new();
    for key in keys {
        let rows: Vec<CandidateRow> = match key {
            BlockingKey::BirthYearFamilyPhonetic => {
                let Some(phonetic) = blocking::phonetic_key(&subject) else {
                    continue;
                };
                let query = if phonetic.is_narrow() {
                    sqlx::query_as(MATCH_BY_PHONETIC)
                        .bind(phonetic.block())
                        .bind(phonetic.month())
                        .bind(phonetic.initial())
                } else {
                    sqlx::query_as(MATCH_BY_BLOCK).bind(phonetic.block())
                };
                query.fetch_all(&mut *connection).await.map_err(store)?
            }
            BlockingKey::PostalCodeBirthDate => {
                let Some(value) = blocking::postal_key(&subject) else {
                    continue;
                };
                sqlx::query_as(MATCH_BY_POSTAL)
                    .bind(value)
                    .fetch_all(&mut *connection)
                    .await
                    .map_err(store)?
            }
            BlockingKey::SharedIdentifier => {
                if local.is_empty() {
                    continue;
                }
                let (domains, hmacs): (Vec<Uuid>, Vec<&[u8]>) = local
                    .iter()
                    .map(|key| (key.domain(), key.hmac().as_slice()))
                    .unzip();
                sqlx::query_as(MATCH_BY_SHARED)
                    .bind(&domains)
                    .bind(&hmacs)
                    .fetch_all(&mut *connection)
                    .await
                    .map_err(store)?
            }
        };
        for row in rows {
            candidates.entry(row.0).or_insert(row);
        }
    }
    // NOTE: no specification governs this: our own design; the scorer compares identifiers only in the
    // input's domains, so a record's identifiers elsewhere are left out.
    let domains: BTreeSet<Uuid> = local.iter().map(IdentifierKey::domain).collect();
    let mut best = Best::default();
    let mut other = Subject::default();
    for (_, person, stored, version, keys) in candidates.into_values() {
        carried_keys(keys.as_deref(), &domains, &mut other.local_identifiers)
            .map_err(StoreError::Seal)?;
        features::decode_into(&mut other, stored.as_deref(), version).map_err(StoreError::from)?;
        best.keep(person, scorer.rate(&subject, &other));
    }
    let found = best.found();
    Ok(Matched { found, few_fields })
}

/// The best score and grade of each person's records, scored in record
/// order, the first of equal scores kept.
#[derive(Debug, Default)]
pub(crate) struct Best(BTreeMap<Uuid, (f64, Grade)>);

impl Best {
    /// Keeps `pair`, a record of `person`, when it outscores the person's
    /// best so far.
    pub(crate) fn keep(&mut self, person: Uuid, (score, grade): (f64, Grade)) {
        let entry = self.0.entry(person).or_insert((score, grade));
        if score > entry.0 {
            *entry = (score, grade);
        }
    }

    /// Returns the persons whose best grades above `certainly-not`, from the
    /// highest score to the lowest, ties by id.
    pub(crate) fn found(self) -> Vec<Found> {
        let mut found: Vec<Found> = self
            .0
            .into_iter()
            .filter(|(_, (_, grade))| *grade != Grade::CertainlyNot)
            .map(|(person, (score, grade))| Found {
                person,
                score,
                grade,
            })
            .collect();
        found.sort_by(|left, right| {
            right
                .score
                .total_cmp(&left.score)
                .then(left.person.cmp(&right.person))
        });
        found
    }
}

/// Returns the keys of the input's identifiers in `local` domains the store
/// knows: each value normalised by its domain's rule and read as its HMAC.
async fn local_keys(
    connection: &mut PgConnection,
    sealer: &Sealer,
    input: &Patient,
) -> Result<BTreeSet<IdentifierKey>, PdqError> {
    let mut keys = BTreeSet::new();
    // NOTE: no specification governs this: our own design; an input with no
    // identifier reads no domains, so its match pays no round trip for them.
    if input.identifier.is_empty() {
        return Ok(keys);
    }
    let domains = record::domains(&mut *connection).await?;
    for identifier in &input.identifier {
        let (Some(system), Some(value)) = (
            identifier.system.as_ref().and_then(|s| s.value.as_deref()),
            identifier.value.as_ref().and_then(|v| v.value.as_deref()),
        ) else {
            continue;
        };
        let Some(domain) = domains.iter().find(|domain| {
            domain.system == system && domain.kind == DomainKind::Local && !domain.retired
        }) else {
            continue;
        };
        // NOTE: PDQm 3.2.0 §2:3.119.4.1.3, the matching is the Supplier's; a
        // value its domain's rule refuses is no identifier to compare.
        if let Ok(normalised) = Rule::of(system).normalise(value) {
            keys.insert(IdentifierKey::new(
                domain.id.uuid(),
                sealer.hmac(domain.id.uuid(), &normalised),
            ));
        }
    }
    Ok(keys)
}

/// Wraps a driver error.
fn store(source: sqlx::Error) -> PdqError {
    PdqError::Store(source.into())
}
