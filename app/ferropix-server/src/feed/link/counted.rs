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

use super::{Me, Read, young};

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

/// Writes down the numbers of `me`, in the person `current`, that the records
/// `read` show too many persons hold ([`shared_number::MOST_HOLDERS`]), and
/// returns them. A record that joins one of the persons adds none.
pub(super) async fn noted(
    connection: &mut PgConnection,
    me: &Me<'_>,
    current: Option<PersonId>,
    read: &Read,
) -> Result<BTreeSet<IdentifierKey>, FeedError> {
    let joining = current.is_none()
        && !read.deterministic.iter().any(|other| {
            conflict::may_link_alone(me.subject, &other.subject)
                && other.tells(me)
                && conflict::births_between(me.subject, &other.subject)
                    .is_none_or(|found| found == Conflict::Unnamed)
        });
    let mut persons: BTreeMap<PersonId, Holder<'_>> = BTreeMap::new();
    for other in &read.deterministic {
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
    if i64::try_from(holders.len()).is_ok_and(|count| count <= shared_number::MOST_HOLDERS) {
        return Ok(BTreeSet::new());
    }
    Ok(shared_number::note(connection, &me.authoritative, joining).await?)
}
