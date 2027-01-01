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

use crate::feed::whose::former::versions;
use crate::feed::{FeedError, store};
use crate::matching::conflict;
use crate::matching::subject::{Name, Subject};
use crate::store::record::{PersonId, RecordId};

use super::{Me, Other, Ranked};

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
/// with the persons of those records. `None` when there is no such child, and nothing is read.
///
/// A third child was born on the day of `me` and shares no name with it now.
pub(super) async fn called(
    connection: &mut PgConnection,
    ranked: &mut [Ranked],
    (me, matches): (&Me<'_>, &[Other]),
    joining: &BTreeSet<PersonId>,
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
    if found.is_empty() {
        return Ok(None);
    }
    let mut once: BTreeMap<RecordId, Vec<Name>> = BTreeMap::new();
    let replaced = with_replaced(&mut *connection, found.keys()).await?;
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
    let mut matches = matches.to_vec();
    for other in &mut matches {
        called(other.record, &mut other.subject);
    }
    Ok(Some((matches, found.into_values().collect())))
}

/// Returns each of `records` with itself and with every record its Source merged into it, until
/// that merge is undone: what the hospital first called a child can be on such a record.
async fn with_replaced(
    connection: &mut PgConnection,
    records: impl Iterator<Item = &RecordId>,
) -> Result<Vec<(Uuid, Uuid)>, FeedError> {
    sqlx::query_as(
        "WITH RECURSIVE held (record, id) AS (
             SELECT r, r FROM unnest($1::uuid[]) AS r
             UNION
             SELECT h.record, r.id FROM held h
             JOIN pix.merge_effect e ON e.replaced_by = h.id
             JOIN pix.source_record r ON r.id = e.record_id AND r.replaced_by = h.id
         )
         SELECT record, id FROM held ORDER BY record, id",
    )
    .bind(records.map(|record| record.uuid()).collect::<Vec<_>>())
    .fetch_all(connection)
    .await
    .map_err(store)
}
