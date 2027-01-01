// SPDX-FileCopyrightText: Cadasto B.V.
// SPDX-License-Identifier: BUSL-1.1

//! How many patients one number names, and whether it says nothing since
//! ([`shared_number`]). No specification governs the count: our own design
//! (`docs/architecture.md` §5.1).

use std::collections::{BTreeMap, BTreeSet};

use sqlx::PgConnection;

use crate::feed::FeedError;
use crate::matching::conflict::{self, Conflict};
use crate::matching::subject::{Birth, IdentifierKey, Subject};
use crate::store::record::PersonId;
use crate::store::shared_number;

use super::candidates::Read;
use super::{Me, Other, young};

/// A holder of a number as the count takes it.
#[derive(Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Holder<'a> {
    /// The young children of one birth date and one family name, who may be one child that
    /// waits for a steward at several Sources.
    Children(Birth, &'a str),
    /// Any other person, or the record fed when it joins none.
    Person(Option<PersonId>),
}

impl<'a> Holder<'a> {
    /// Returns the holder a record that states `subject` is, in `person`.
    ///
    /// Twins under two family names are two holders, so their number says nothing sooner.
    fn of(subject: &'a Subject, person: Option<PersonId>) -> Self {
        subject
            .birth
            .filter(|birth| birth.day.is_some() && young(subject))
            .zip(subject.family())
            .map_or(Self::Person(person), |(birth, family)| {
                Self::Children(birth, family)
            })
    }
}

/// Writes down each number of `me`, in the person `current`, that the records
/// `read` show too many persons hold ([`shared_number::MOST_HOLDERS`]), and
/// returns them. A record that joins one of the persons that hold a number adds
/// none to it.
///
/// Each number is counted by itself: a child's own keeps its meaning beside one
/// that a ward types for every child.
pub(super) async fn noted(
    connection: &mut PgConnection,
    me: &Me<'_>,
    current: Option<PersonId>,
    read: &Read,
) -> Result<BTreeSet<IdentifierKey>, FeedError> {
    let mut noted = BTreeSet::new();
    let many = |count: usize| {
        !i64::try_from(count).is_ok_and(|count| count <= shared_number::MOST_HOLDERS)
    };
    if !many(read.deterministic.len().saturating_add(1)) {
        return Ok(noted);
    }
    let joined: BTreeSet<PersonId> = read
        .deterministic
        .iter()
        .filter(|other| joins(me, other))
        .map(|other| other.person)
        .collect();
    for number in &me.authoritative {
        let others = || {
            read.deterministic
                .iter()
                .filter(|other| other.shares.contains(number))
        };
        let joining = current.is_none() && !others().any(|other| joined.contains(&other.person));
        let mut persons: BTreeMap<PersonId, Holder<'_>> = BTreeMap::new();
        for other in others() {
            persons
                .entry(other.person)
                .or_insert_with(|| Holder::of(&other.subject, Some(other.person)));
        }
        if let Some(current) = current {
            persons.insert(current, Holder::of(me.subject, Some(current)));
        }
        let mut holders: BTreeSet<Holder<'_>> = persons.into_values().collect();
        if joining {
            holders.insert(Holder::of(me.subject, None));
        }
        if many(holders.len()) {
            noted.extend(shared_number::note(connection, &[*number], joining).await?);
        }
    }
    Ok(noted)
}

/// Returns whether `me` joins the person of `other` by a number the two share.
fn joins(me: &Me<'_>, other: &Other) -> bool {
    conflict::may_link_alone(me.subject, &other.subject)
        && other.tells(me)
        && conflict::births_between(me.subject, &other.subject)
            .is_none_or(|found| found == Conflict::Unnamed)
}
