// SPDX-FileCopyrightText: Cadasto B.V.
// SPDX-License-Identifier: BUSL-1.1

//! The hard conflicts that keep two records from linking alone, and the
//! floor a pair has to reach before anything but a person links it.
//!
//! A shared number does not lower the floor: one number is typed for many
//! patients for want of theirs, so it says who a record is about only when
//! the name and the birth date say so too.
//!
//! A different identifier in a domain that gives a person one, a birth year
//! that differs, or an administrative gender that differs where both records
//! state one, makes any link the matching would make a candidate for review,
//! with the conflict as the first line of its evidence
//! (`docs/architecture.md` §5.1). No specification governs the conflicts or
//! the floor: our own design.

use serde::{Deserialize, Serialize};

use crate::matching::subject::Subject;

/// A difference no shared identifier and no score outweighs.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Conflict {
    /// The two persons hold different identifiers in an authoritative domain
    /// that gives a person one.
    AuthoritativeIdentifier,
    /// The birth years differ.
    BirthYear,
    /// The administrative genders differ.
    Gender,
    /// Both records are master identities, which only their Source merges
    /// (PMIR 1.6.0 §2:3.93.4.1.3).
    MasterIdentities,
    /// The two share a number in an authoritative domain, and state another
    /// name or birth date, or too little to tell.
    NumberAlone,
    /// A steward keeps the two apart: they undid a merge of the two persons,
    /// called them two patients or took one record out of the other's person.
    KeptApart,
}

/// Returns the hard conflicts between the demographics of `a` and `b`, in
/// order.
#[must_use]
pub fn conflicts(a: &Subject, b: &Subject) -> Vec<Conflict> {
    let mut found = Vec::new();
    if let (Some(x), Some(y)) = (a.birth, b.birth)
        && x.year != y.year
    {
        found.push(Conflict::BirthYear);
    }
    if let (Some(x), Some(y)) = (&a.gender, &b.gender)
        && x != y
    {
        found.push(Conflict::Gender);
    }
    found
}

/// Returns whether `a` and `b` agree on enough to be linked with no steward,
/// once they share a number or grade `certain`.
///
/// One name of each states the same family name and the same first given
/// name, both state the same full birth date, and an administrative gender
/// both state is the same. The names are compared as normalised and have to
/// be equal: the scorer counts a similar given name and an equal second one
/// as agreement, and twins may have either.
#[must_use]
pub fn may_link_alone(a: &Subject, b: &Subject) -> bool {
    let named = a.names.iter().any(|x| {
        x.family.is_some()
            && !x.given.is_empty()
            && b.names
                .iter()
                .any(|y| x.family == y.family && x.given.first() == y.given.first())
    });
    let born = a.birth.is_some_and(|birth| birth.day.is_some()) && a.birth == b.birth;
    let gender = a.gender.is_none() || b.gender.is_none() || a.gender == b.gender;
    named && born && gender
}

#[cfg(test)]
mod tests {
    use super::{Conflict, conflicts, may_link_alone};
    use crate::matching::subject::{Birth, Name, Subject};

    fn subject(year: Option<u16>, gender: Option<&str>) -> Subject {
        Subject {
            birth: year.map(|year| Birth { year, day: None }),
            gender: gender.map(str::to_owned),
            ..Subject::default()
        }
    }

    #[test]
    fn a_differing_year_or_gender_is_a_conflict_and_an_absent_one_is_not() {
        let a = subject(Some(1958), Some("female"));
        assert_eq!(
            Vec::<Conflict>::new(),
            conflicts(&a, &subject(Some(1958), Some("female")))
        );
        assert_eq!(Vec::<Conflict>::new(), conflicts(&a, &subject(None, None)));
        assert_eq!(
            vec![Conflict::BirthYear, Conflict::Gender],
            conflicts(&a, &subject(Some(1959), Some("male")))
        );
    }

    /// A subject of one name, born on 14 March of 1958.
    fn named(given: &[&str], gender: Option<&str>) -> Subject {
        Subject {
            names: vec![Name {
                family: Some(String::from("proefsma")),
                given: given.iter().map(|&given| given.to_owned()).collect(),
            }],
            birth: Some(Birth {
                year: 1958,
                day: Some((3, 14)),
            }),
            gender: gender.map(str::to_owned),
            ..Subject::default()
        }
    }

    #[test]
    fn one_name_one_birth_date_and_no_other_gender_may_link_alone() {
        let a = named(&["ada"], Some("female"));
        assert!(may_link_alone(&a, &a));
        assert!(may_link_alone(&a, &named(&["ada", "eva"], None)));
    }

    #[test]
    fn twins_never_link_alone() {
        let a = named(&["ada", "maria"], Some("female"));
        assert!(!may_link_alone(
            &a,
            &named(&["eva", "maria"], Some("female"))
        ));
        assert!(
            !may_link_alone(&a, &named(&["adah", "maria"], Some("female"))),
            "a similar given name is another name"
        );
        assert!(!may_link_alone(&a, &named(&["ada"], Some("male"))));
    }

    #[test]
    fn a_record_that_lacks_a_given_name_or_a_day_never_links_alone() {
        let a = named(&["ada"], Some("female"));
        let nameless = named(&[], Some("female"));
        assert!(!may_link_alone(&a, &nameless));
        assert!(!may_link_alone(&nameless, &nameless));
        let mut year = a.clone();
        year.birth = Some(Birth {
            year: 1958,
            day: None,
        });
        assert!(!may_link_alone(&a, &year));
        assert!(!may_link_alone(&year, &year));
    }
}
