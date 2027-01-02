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
use crate::feed::pair::{once_numbered, with_replaced};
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

/// Gives each record of a third child beside `me` and the persons `joining` it by name the names
/// that earlier versions of it had, in `ranked` and in the records `matches`, which it returns
/// with the persons of those records. `None` when there is no such child, and no version is read.
///
/// A third child was born on the day of `me` and shares no name with it now. It is under the
/// number, or its record once was ([`once_numbered`], #1521). The persons `mine` are of `me`.
pub(super) async fn called(
    connection: &mut PgConnection,
    ranked: &mut [Ranked],
    (me, matches): (&Me<'_>, &[Other]),
    (joining, mine): (&BTreeSet<PersonId>, &BTreeSet<PersonId>),
) -> Result<Option<(Vec<Other>, BTreeSet<PersonId>)>, FeedError> {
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
    for (record, head, person, stated) in
        once_numbered(&mut *connection, [shown, shown], &same).await?
    {
        let (record, person) = (RecordId::from_uuid(record), PersonId::from_uuid(person));
        let subject = Subject::from_patient(&demographics::patient(&stated)?, BTreeSet::new());
        if found.contains_key(&record) || !third(record, &subject) {
            continue;
        }
        found.insert(record, person);
        if let Some(known) = ranked.iter_mut().find(|one| one.person == person) {
            known.records.push((record, subject));
        } else {
            matches.push(Other {
                record,
                head: Head::Read(head),
                person,
                subject,
                contradicts: false,
                shares: Vec::new(),
                own: Own::Unsaid,
            });
        }
    }
    if found.is_empty() {
        return Ok(None);
    }
    let mut once: BTreeMap<RecordId, Vec<Name>> = BTreeMap::new();
    let ids: Vec<Uuid> = found.keys().map(|record| record.uuid()).collect();
    let replaced = with_replaced(&mut *connection, &ids).await?;
    let read = replaced.iter().map(|(_, one)| *one).collect();
    for (version, subject) in versions(connection, read).await? {
        let of = replaced.iter().filter(|(_, one)| *one == version.uuid());
        for (record, _) in of {
            let names = once.entry(RecordId::from_uuid(*record)).or_default();
            names.extend_from_slice(&subject.names);
        }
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
    Ok(Some((matches, found.into_values().collect())))
}
