// SPDX-FileCopyrightText: Cadasto B.V.
// SPDX-License-Identifier: BUSL-1.1

//! The names that the children under one number had before, as far as the store knows them
//! (`docs/architecture.md` §5.1, #1509).
//!
//! A hospital that calls a child Emma need not keep "Baby girl" as an old name. A late record
//! that says "Baby girl" may be Emma's all the same, so it does not join her twin by that name.
//! The store has each version of Emma's record, and the names of those count as names its Source
//! calls `old`. They are read only when a name alone is about to join a child. No specification
//! governs this: our own design.

use std::collections::{BTreeMap, BTreeSet};

use sqlx::PgConnection;
use uuid::Uuid;

use crate::feed::FeedError;
use crate::feed::pair::{once_numbered, was_alike, with_replaced};
use crate::feed::whose::former::versions;
use crate::matching::conflict;
use crate::matching::subject::{Name, Subject};
use crate::store::demographics;
use crate::store::record::{PersonId, RecordId};

use super::{Head, Me, Other, Own, Ranked};

/// Returns the persons of `ranked` that nothing but a name joins to `me`: neither a person that
/// `stays`, nor one that already `waits`, nor one of whom an own number or the order of the birth
/// says that it is the same child.
pub(super) fn by_name(
    ranked: &[Ranked],
    (me, matches): (&Me<'_>, &[Other]),
    stays: impl Fn(PersonId) -> bool,
    waits: impl Fn(PersonId) -> bool,
) -> BTreeSet<PersonId> {
    let own = |person: PersonId| {
        let mut theirs = matches.iter().filter(|other| other.person == person);
        theirs.any(Other::names_own)
    };
    ranked
        .iter()
        .filter(|one| !stays(one.person) && !waits(one.person) && !own(one.person))
        .filter(|one| !conflict::same_order(me.subject.births(), &one.births))
        .map(|one| one.person)
        .collect()
}

/// The records under the number with the names they had, the persons of the third children, and
/// those of them who are another child than each person that joins.
pub(super) type Thirds = (Vec<Other>, BTreeSet<PersonId>, BTreeSet<PersonId>);

/// Gives each record of a third child beside `me` and the persons `joining` it by name the names
/// that earlier versions of it had, in `ranked` and in the records `matches`, which it returns
/// with the persons of those records. `None` when there is no such child, and no version is read.
///
/// A third child was born on the day of `me` and shares no name with it now. It is under the
/// number, or its record once was ([`once_numbered`], #1521). One that left the number or whose
/// birth date was corrected may have the name still, when the store knows that it is another
/// child (#1531). Those are the second persons returned. The persons `mine` are of `me`.
pub(super) async fn called(
    connection: &mut PgConnection,
    ranked: &mut [Ranked],
    (me, matches): (&Me<'_>, &[Other]),
    (joining, mine): (&BTreeSet<PersonId>, &BTreeSet<PersonId>),
) -> Result<Option<Thirds>, FeedError> {
    let third = |record: RecordId, subject: &Subject| {
        record != me.record && conflict::otherwise_named(me.subject, subject)
    };
    let mut found: BTreeMap<RecordId, PersonId> = BTreeMap::new();
    for person in ranked.iter().filter(|one| !joining.contains(&one.person)) {
        let records = person.records.iter();
        let thirds = records.filter(|(record, subject)| third(*record, subject));
        found.extend(thirds.map(|(record, _)| (*record, person.person)));
    }
    let beside = matches
        .iter()
        .filter(|other| !joining.contains(&other.person) && third(other.record, &other.subject));
    found.extend(beside.map(|other| (other.record, other.person)));
    let mut matches = matches.to_vec();
    let same: Vec<String> = joining
        .union(mine)
        .map(|one| one.uuid().to_string())
        .collect();
    let shown = (me.record.uuid(), me.version);
    let mut left: BTreeMap<RecordId, (Other, bool, Vec<RecordId>)> = BTreeMap::new();
    for row in once_numbered(&mut *connection, [shown, shown], &same).await? {
        let (record, person) = (
            RecordId::from_uuid(row.record),
            PersonId::from_uuid(row.person),
        );
        let patient = demographics::patient(&row.stated)?;
        let subject = Subject::from_patient(&patient, BTreeSet::new());
        if found.contains_key(&record) {
            continue;
        }
        let other = Other {
            record,
            head: Head::Read(row.head_version),
            person,
            subject,
            contradicts: false,
            shares: Vec::new(),
            own: Own::Unsaid,
        };
        if third(record, &other.subject) {
            found.insert(record, person);
            put(ranked, &mut matches, other);
        } else if row.another || !row.beside.is_empty() {
            let beside = row.beside.into_iter().map(RecordId::from_uuid).collect();
            left.insert(record, (other, row.another, beside));
        }
    }
    if found.is_empty() && left.is_empty() {
        return Ok(None);
    }
    let mut once: BTreeMap<RecordId, Vec<Name>> = BTreeMap::new();
    let read = found.keys().chain(left.keys());
    let ids: Vec<Uuid> = read.map(|record| record.uuid()).collect();
    let replaced = with_replaced(&mut *connection, &ids).await?;
    let read = replaced.iter().map(|(_, one)| *one).collect();
    for (version, subject) in versions(connection, read).await? {
        let of = replaced.iter().filter(|(_, one)| *one == version.uuid());
        for (record, _) in of {
            let record = RecordId::from_uuid(*record);
            if !left.contains_key(&record) || was_alike(&subject, me.subject) {
                let names = once.entry(record).or_default();
                names.extend_from_slice(&subject.names);
            }
        }
    }
    let mut others = BTreeSet::new();
    for (record, (mut other, another, beside)) in left {
        // Two who left the number may each be the child of a record that joins by it.
        let had_the_name = |one: &RecordId| once.contains_key(one);
        if had_the_name(&record) && (another || beside.iter().any(had_the_name)) {
            // The late record states the day the child had before it was corrected.
            other.subject.birth = me.subject.birth;
            found.insert(record, other.person);
            others.insert(other.person);
            put(ranked, &mut matches, other);
        }
    }
    if found.is_empty() {
        return Ok(None);
    }
    let called = |record: RecordId, subject: &mut Subject| {
        if let Some(names) = once.get(&record) {
            subject.was_called(names);
        }
    };
    for (record, subject) in ranked.iter_mut().flat_map(|one| &mut one.records) {
        called(*record, subject);
    }
    for other in &mut matches {
        called(other.record, &mut other.subject);
    }
    Ok(Some((matches, found.into_values().collect(), others)))
}

/// Puts the record `other` among those of its person in `ranked`, or in `matches` in place of
/// what is there of it.
fn put(ranked: &mut [Ranked], matches: &mut Vec<Other>, other: Other) {
    if let Some(known) = ranked.iter_mut().find(|one| one.person == other.person) {
        known.records.retain(|(record, _)| *record != other.record);
        known.records.push((other.record, other.subject));
    } else if let Some(known) = matches.iter_mut().find(|one| one.record == other.record) {
        known.subject.birth = other.subject.birth;
    } else {
        matches.push(other);
    }
}
