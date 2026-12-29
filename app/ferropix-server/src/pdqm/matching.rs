// SPDX-FileCopyrightText: Cadasto B.V.
// SPDX-License-Identifier: BUSL-1.1

//! The ITI-119 match over the scorer.
//!
//! The input `Patient` is read as if it were a record, the records that
//! share a blocking key with it are scored by [`crate::matching::scorer`],
//! and each person is graded by its best record. The candidates are found by the configured blocking keys of
//! `docs/architecture.md` §5.2, as the feed finds them; the input's
//! identifiers in `local` domains are read by their HMAC, never compared in
//! clear. A person that holds another identifier than the input, where a
//! person has one, scores and grades at most `possible` whatever else
//! agrees: the `match-grade` code `certain` lets a consumer take the record
//! as a full match with nobody looking, and `possible` asks for a review
//! (FHIR R4 `match-grade`). The birth order is compared with the whole person
//! too: an input that does not say which child it is grades at most `probable`
//! for a person of whom any record tells of a multiple birth, and so does a newborn while
//! neither the input nor a record has a name of the child's own, and a young child of
//! whom the input states another number of one domain. A person whose
//! best score grades `certainly-not` is no match and is left out. A merged person holds no record, so the match finds its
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
use crate::matching::conflict::{self, Conflict};
use crate::matching::features;
use crate::matching::scorer::{Grade, Scorer};
use crate::matching::subject::{IdentifierKey, MultipleBirth, Subject};
use crate::pdqm::PdqError;
use crate::store::StoreError;
use crate::store::blocking::{
    MATCH_BY_BLOCK, MATCH_BY_PHONETIC, MATCH_BY_POSTAL, MATCH_BY_SHARED, carried_keys,
};
use crate::store::held::{self, Held};
use crate::store::identifier::{Rule, retired};
use crate::store::record;
use crate::store::seal::Sealer;
use crate::store::shared_number::Numbers;
use crate::store::xref::{asked, by_count};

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
    /// Whether the input forms a blocking key, without which nobody was looked
    /// for and `found` says nothing.
    pub looked: bool,
}

/// A candidate record: id, person, scoring features and their version, and
/// the keys of every identifier its head carries.
type CandidateRow = (Uuid, Uuid, Option<Vec<u8>>, Option<i16>, Option<Vec<u8>>);

/// A record the match read: its id, its person, what it states of a multiple birth, and
/// whether it bears the name of the input ([`conflict::named_alike`]).
type Read = (Uuid, Uuid, Option<MultipleBirth>, bool);

/// The person and the front of the features, which holds what it states of a
/// multiple birth, of each current record of the persons `$1` other than the
/// records `$2`, the persons as `asked!` names them.
macro_rules! other_births {
    ($count:ident) => {
        concat!(
            "SELECT l.person_id, substring(b.features FROM 1 FOR 3)
     FROM pix.link l JOIN pix.record_block b ON b.record_id = l.record_id
     WHERE l.person_id ",
            asked!($count),
            " AND upper_inf(l.valid) AND l.record_id <> ALL($2)
       AND b.features IS NOT NULL"
        )
    };
}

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
    let Identified {
        local,
        numbers,
        held,
    } = identified(&mut *connection, sealer, input).await?;
    let now = jiff::Timestamp::now();
    let subject = Subject::from_patient(input, local).begun(now);
    let local = &subject.local_identifiers;
    let few_fields = subject.stated() < FEW_FIELDS;
    let mut looked = false;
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
        looked = true;
        for row in rows {
            candidates.entry(row.0).or_insert(row);
        }
    }
    // NOTE: no specification governs this: our own design; the scorer compares identifiers only in the
    // input's domains, so a record's identifiers elsewhere are left out.
    let domains: BTreeSet<Uuid> = local.iter().map(IdentifierKey::domain).collect();
    let mut best = Best::default();
    let mut other = Subject::default();
    let mut read: Vec<Read> = Vec::with_capacity(candidates.len());
    let mut gender_unread: BTreeSet<Uuid> = BTreeSet::new();
    let young = subject.birth.is_some_and(|birth| birth.young_at(now));
    let mut numbers_of: BTreeMap<Uuid, BTreeSet<IdentifierKey>> = BTreeMap::new();
    for (record, person, stored, version, keys) in candidates.into_values() {
        carried_keys(keys.as_deref(), &domains, &mut other.local_identifiers)
            .map_err(StoreError::Seal)?;
        features::decode_into(&mut other, stored.as_deref(), version).map_err(StoreError::from)?;
        best.keep(person, scorer.rate(&subject, &other));
        let named = conflict::named_alike(&subject, &other);
        if young {
            let theirs = numbers_of.entry(person).or_default();
            theirs.extend(&other.local_identifiers);
        }
        gender_unread.extend(conflict::gender_unread(&subject, &other).then_some(person));
        read.push((record, person, other.multiple_birth, named));
    }
    let mut found = best.found();
    if !held.is_empty() && !found.is_empty() {
        hold_by_identifiers(&mut *connection, scorer, (&held, &numbers), &mut found).await?;
    }
    let two_numbers: BTreeSet<Uuid> = numbers_of
        .iter()
        .filter(|(_, theirs)| conflict::two_numbers(local, theirs))
        .map(|(person, _)| *person)
        .collect();
    hold(scorer, (&gender_unread, Conflict::GenderUnread), &mut found);
    hold(scorer, (&two_numbers, Conflict::TwoNumbers), &mut found);
    hold_by_births(connection, scorer, subject.births(), &read, &mut found).await?;
    Ok(Matched {
        found,
        few_fields,
        looked,
    })
}

/// Holds each of `found` who holds another identifier than `held`, those of the input, where
/// a person has one by `numbers`.
async fn hold_by_identifiers(
    connection: &mut PgConnection,
    scorer: &Scorer,
    (held, numbers): (&Held, &Numbers),
    found: &mut [Found],
) -> Result<(), PdqError> {
    let persons: Vec<Uuid> = found.iter().map(|found| found.person).collect();
    let theirs = held::of_persons(connection, &persons, numbers).await?;
    for one in &mut *found {
        if theirs
            .get(&one.person)
            .is_some_and(|theirs| held.contradicts(theirs))
        {
            (one.score, one.grade) = scorer.held_for_review(one.score);
        }
    }
    likeliest_first(found);
    Ok(())
}

/// Holds each of `found` who is one of `persons`, of whom a record read and the input are
/// kept from being one by `conflict`.
fn hold(scorer: &Scorer, (persons, conflict): (&BTreeSet<Uuid>, Conflict), found: &mut [Found]) {
    if persons.is_empty() {
        return;
    }
    for one in &mut *found {
        if persons.contains(&one.person) {
            (one.score, one.grade) = scorer.held_by_births(one.score, Some(conflict));
        }
    }
    likeliest_first(found);
}

/// Holds each of `found` by what all the current records of the person state of
/// a multiple birth, beside `mine`, what the input states; `read` are the records
/// the match read. A person of whom one record bears the name of the input is not
/// held by a value that is not read alone ([`conflict::unless_named`]).
///
/// It reads the store only for the persons whose score a record not read could
/// lower: with nothing stated in the input, those that grade `certain`.
async fn hold_by_births(
    connection: &mut PgConnection,
    scorer: &Scorer,
    mine: &[MultipleBirth],
    read: &[Read],
    found: &mut [Found],
) -> Result<(), PdqError> {
    let worst = if mine.is_empty() {
        Conflict::BirthOrderUnsaid
    } else {
        Conflict::BirthOrder
    };
    let mut births: BTreeMap<Uuid, Vec<MultipleBirth>> = found
        .iter()
        .filter(|one| scorer.held_by_births(one.score, Some(worst)).0 < one.score)
        .map(|one| (one.person, Vec::new()))
        .collect();
    if births.is_empty() {
        return Ok(());
    }
    let mut records: Vec<Uuid> = Vec::with_capacity(read.len());
    for (record, person, birth, _) in read {
        if let Some(stated) = births.get_mut(person) {
            records.push(*record);
            stated.extend(*birth);
        }
    }
    let persons: Vec<Uuid> = births.keys().copied().collect();
    let others: Vec<(Uuid, Vec<u8>)> =
        sqlx::query_as(by_count(&persons, other_births!(one), other_births!(many)))
            .bind(&persons)
            .bind(&records)
            .fetch_all(connection)
            .await
            .map_err(store)?;
    for (person, front) in others {
        if let Some(stated) = births.get_mut(&person) {
            stated.extend(features::multiple_births(&front).map_err(StoreError::from)?);
        }
    }
    for one in &mut *found {
        if let Some(stated) = births.get(&one.person) {
            let named = || {
                read.iter()
                    .any(|(_, person, _, named)| *named && *person == one.person)
            };
            let found = conflict::births_of_person(mine, stated);
            let conflict = conflict::unless_named(found, (mine, stated), named);
            (one.score, one.grade) = scorer.held_by_births(one.score, conflict);
        }
    }
    likeliest_first(found);
    Ok(())
}

/// Orders `found` from the highest score to the lowest, ties by id.
fn likeliest_first(found: &mut [Found]) {
    found.sort_by(|left, right| {
        right
            .score
            .total_cmp(&left.score)
            .then(left.person.cmp(&right.person))
    });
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
        likeliest_first(&mut found);
        found
    }
}

/// The identifiers of an input in the domains the store knows.
#[derive(Debug, Default)]
struct Identified {
    /// Those in `local` domains, which the scorer compares.
    local: BTreeSet<IdentifierKey>,
    /// Which numbers say who a record is about.
    numbers: Numbers,
    /// Those the input holds, a retired one left out.
    held: Held,
}

/// Returns the input's identifiers in the domains the store knows, each value
/// normalised by its domain's rule and read as its HMAC.
async fn identified(
    connection: &mut PgConnection,
    sealer: &Sealer,
    input: &Patient,
) -> Result<Identified, PdqError> {
    // NOTE: no specification governs this: our own design; an input with no
    // identifier reads no domains, so its match pays no round trip for them.
    if input.identifier.is_empty() {
        return Ok(Identified::default());
    }
    let domains = record::domains_seen(&mut *connection).await?;
    let now = jiff::Timestamp::now();
    let mut local = BTreeSet::new();
    let mut held: Vec<IdentifierKey> = Vec::new();
    for identifier in &input.identifier {
        let (Some(system), Some(value)) = (
            identifier.system.as_ref().and_then(|s| s.value.as_deref()),
            identifier.value.as_ref().and_then(|v| v.value.as_deref()),
        ) else {
            continue;
        };
        let Some(domain) = domains
            .list
            .iter()
            .find(|domain| domain.system == system && !domain.retired)
        else {
            continue;
        };
        let compared = domain.kind == DomainKind::Local
            || (domain.single && !retired(identifier, now, domain.zone(None).as_ref()));
        if !compared {
            continue;
        }
        // NOTE: PDQm 3.2.0 §2:3.119.4.1.3, the matching is the Supplier's; a
        // value its domain's rule refuses is no identifier to compare.
        let Ok(normalised) = Rule::of(system).normalise(value) else {
            continue;
        };
        let key = IdentifierKey::new(domain.id.uuid(), sealer.hmac(domain.id.uuid(), &normalised));
        if domain.kind == DomainKind::Local {
            local.insert(key);
        } else {
            held.push(key);
        }
    }
    Ok(Identified {
        local,
        held: held
            .iter()
            .filter(|key| domains.numbers.names_one(key))
            .collect(),
        numbers: domains.numbers,
    })
}

/// Wraps a driver error.
fn store(source: sqlx::Error) -> PdqError {
    PdqError::Store(source.into())
}
