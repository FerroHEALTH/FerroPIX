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
//! that differs, an administrative gender that differs where both records
//! state one or one states a gender that is not read, or a multiple birth that
//! contradicts, makes any link the matching would make a candidate for review,
//! with the conflict as the first line of its evidence. So does a child of a
//! multiple birth while the two records do not both say which child it is, and a
//! birth or a gender that is not read unless the patient's own given name tells
//! ([`named_alike`]; `docs/architecture.md` §5.1). No specification governs the
//! conflicts or the floor: our own design.

use serde::{Deserialize, Serialize};

use crate::matching::subject::{MultipleBirth, Name, Subject};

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
    /// The two were not born in one place of one birth: their birth orders
    /// differ, or one is a single child and the other is not.
    BirthOrder,
    /// One is a child of a multiple birth, or its Source stated one that is not
    /// read, and the two do not both say which: the other may be the record of its
    /// twin.
    BirthOrderUnsaid,
    /// The Source of one stated an administrative gender that is not read, and the
    /// other states one: the two may be a boy and a girl of one birth.
    GenderUnread,
    /// The identifier one of them is fed under was the other's before, and a message that
    /// does not agree with the other began a record of its own.
    NumberPassedOn,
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
    if gender_unread(a, b) {
        found.push(Conflict::GenderUnread);
    }
    if twins(a, b) {
        found.push(Conflict::BirthOrder);
    }
    found
}

/// Returns whether the Source of `a` or of `b` stated an administrative gender that
/// is not read, and the other's stated one, read or not.
///
/// It may be another one, which a record that states none never is. A boy and a girl of
/// one birth do not share a given name of their own, so nothing is held between two
/// records of one ([`named_alike`]).
#[must_use]
pub fn gender_unread(a: &Subject, b: &Subject) -> bool {
    ((a.gender_unread && (b.gender_unread || b.gender.is_some()))
        || (b.gender_unread && a.gender.is_some()))
        && !named_alike(a, b)
}

/// Returns whether a name of `a` and one of `b` state the same family name and the same
/// first given name.
fn one_name(a: &Name, b: &Name) -> bool {
    a.family.is_some()
        && !a.given.is_empty()
        && a.family == b.family
        && a.given.first() == b.given.first()
}

/// Returns whether `a` and `b` state two second given names, neither of them the
/// beginning of the other, as an initial is.
fn other_second_names(a: &Name, b: &Name) -> bool {
    a.given
        .get(1)
        .zip(b.given.get(1))
        .is_some_and(|(a, b)| !a.starts_with(b.as_str()) && !b.starts_with(a.as_str()))
}

/// Returns whether the given name says that `a` and `b` are one child of a birth: both
/// state one name and one full birth date, and it is the patient's own by one of the two
/// ([`Subject::is_named`]).
///
/// The children of one birth who are named seldom share a first given name; a stand-in
/// such as "Baby girl" they do share. So a value that is not read is no ground to doubt a
/// name. Where a first name is given to both, the second name tells them apart, so two that
/// differ settle nothing.
#[must_use]
pub fn named_alike(a: &Subject, b: &Subject) -> bool {
    let born = a.birth.is_some_and(|birth| birth.day.is_some()) && a.birth == b.birth;
    born && a.names.iter().any(|x| {
        b.names.iter().any(|y| {
            one_name(x, y)
                && !other_second_names(x, y)
                && x.given
                    .first()
                    .is_some_and(|given| a.is_named(given) || b.is_named(given))
        })
    })
}

/// Returns what keeps `a` and `b` apart by what the two state of a multiple birth
/// ([`births`]), a value that is not read only where the name does not tell
/// ([`named_alike`]).
#[must_use]
pub fn births_between(a: &Subject, b: &Subject) -> Option<Conflict> {
    let (one, other) = (a.births(), b.births());
    unless_named(births(one, other), (one, other), || named_alike(a, b))
}

/// Returns `found`, what keeps two persons apart who state `a` and `b` of a multiple
/// birth, or none when it rests on a value that is not read alone and they are `named`
/// alike.
///
/// A child its Source calls one of several has a twin, whom a record that says nothing may
/// be about, and twins may share a first given name. So a name never outweighs that, only
/// a value of which nobody knows what it said.
#[must_use]
pub fn unless_named(
    found: Option<Conflict>,
    (a, b): (&[MultipleBirth], &[MultipleBirth]),
    named: impl FnOnce() -> bool,
) -> Option<Conflict> {
    let known =
        |birth: &MultipleBirth| matches!(birth, MultipleBirth::Several | MultipleBirth::Order(_));
    found.filter(|found| {
        *found != Conflict::BirthOrderUnsaid || a.iter().chain(b).any(known) || !named()
    })
}

/// Returns whether what `a` and `b` state of a multiple birth makes them two
/// children.
///
/// Until a child is named, two of one birth can agree on every field the scorer
/// compares, so this outweighs any score.
#[must_use]
pub fn twins(a: &Subject, b: &Subject) -> bool {
    a.multiple_birth
        .zip(b.multiple_birth)
        .is_some_and(|(a, b)| a.contradicts(b))
}

/// Returns what keeps two persons apart who state `a` and `b` of a multiple
/// birth, over all their records.
///
/// A child of a multiple birth joins nobody alone until both say which child it
/// is ([`MultipleBirth::settles`]). The records of two unnamed children can agree
/// on all else, so one that states no order may be of either. Whether the given name
/// says it instead is asked of two records ([`named_alike`]).
#[must_use]
pub fn births(a: &[MultipleBirth], b: &[MultipleBirth]) -> Option<Conflict> {
    let either = |holds: fn(MultipleBirth, MultipleBirth) -> bool| {
        a.iter()
            .any(|one| b.iter().any(|other| holds(*one, *other)))
    };
    if either(MultipleBirth::contradicts) {
        return Some(Conflict::BirthOrder);
    }
    let several = a
        .iter()
        .chain(b)
        .any(|birth| *birth != MultipleBirth::Single);
    (several && !either(MultipleBirth::settles)).then_some(Conflict::BirthOrderUnsaid)
}

/// Returns what keeps a record that states `one` of a multiple birth from being
/// taken for a person whose records state `person`.
///
/// One record of the person that settles which child it is says so for the whole
/// person, so a record of the person that states nothing, or that a steward
/// linked against its order, takes nothing back. Without one, the person is
/// compared as [`births`] compares two.
#[must_use]
pub fn births_of_person(one: &[MultipleBirth], person: &[MultipleBirth]) -> Option<Conflict> {
    let settled = one
        .iter()
        .any(|one| person.iter().any(|theirs| one.settles(*theirs)));
    if settled { None } else { births(one, person) }
}

/// Returns whether `a` and `b` agree on enough to be linked with no steward,
/// once they share a number or grade `certain`.
///
/// One name of each states the same family name and the same first given
/// name, both state the same full birth date, an administrative gender
/// both state is the same and read, and no birth order parts them. The names are
/// compared as normalised and have to
/// be equal: the scorer counts a similar given name and an equal second one
/// as agreement, and twins may have either. What the two persons state of a
/// multiple birth is asked beside it ([`births_between`]).
#[must_use]
pub fn may_link_alone(a: &Subject, b: &Subject) -> bool {
    let named = a
        .names
        .iter()
        .any(|x| b.names.iter().any(|y| one_name(x, y)));
    let born = a.birth.is_some_and(|birth| birth.day.is_some()) && a.birth == b.birth;
    let gender = a.gender.is_none() || b.gender.is_none() || a.gender == b.gender;
    named && born && gender && !gender_unread(a, b) && !twins(a, b)
}

#[cfg(test)]
mod tests {
    use super::{
        Conflict, births, births_between, births_of_person, conflicts, may_link_alone, named_alike,
    };
    use crate::matching::subject::{Birth, MultipleBirth, Name, Subject};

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
    fn a_gender_that_is_not_read_joins_no_record_that_states_one() {
        let baby = |gender| Subject {
            stand_in: true,
            ..named(&["baby"], gender)
        };
        let a = baby(Some("female"));
        let unread = Subject {
            gender_unread: true,
            ..baby(None)
        };
        let silent = baby(None);
        for (one, other) in [(&a, &unread), (&unread, &a), (&unread, &unread)] {
            assert!(!may_link_alone(one, other));
            assert_eq!(vec![Conflict::GenderUnread], conflicts(one, other));
        }
        assert!(may_link_alone(&unread, &silent));
        assert_eq!(Vec::<Conflict>::new(), conflicts(&silent, &unread));
    }

    #[test]
    fn a_name_of_the_patients_own_tells_the_children_of_one_birth_apart() {
        let own = named(&["ada"], Some("female"));
        let stand_in = Subject {
            stand_in: true,
            ..own.clone()
        };
        for (one, other, alike) in [
            (&own, &own, true),
            (&own, &stand_in, true),
            (&stand_in, &stand_in, false),
            (&own, &named(&["eva"], Some("female")), false),
            (&own, &named(&["ada", "maria"], None), true),
            (
                &named(&["ada", "m"], None),
                &named(&["ada", "maria"], None),
                true,
            ),
            (
                &named(&["ada", "eva"], None),
                &named(&["ada", "maria"], None),
                false,
            ),
        ] {
            assert_eq!(alike, named_alike(one, other), "{one:?} {other:?}");
            assert_eq!(alike, named_alike(other, one), "{other:?} {one:?}");
        }
    }

    #[test]
    fn a_name_beside_the_one_a_record_leads_with_tells_nobody_apart() {
        let renamed = |given: &str| Subject {
            names: [given, "baby"]
                .iter()
                .flat_map(|given| named(&[*given], None).names)
                .collect(),
            ..named(&[], None)
        };
        assert!(!named_alike(&renamed("ada"), &renamed("eva")));
        assert!(may_link_alone(&renamed("ada"), &renamed("eva")));
        assert!(named_alike(&renamed("ada"), &renamed("ada")));
    }

    #[test]
    fn what_is_not_read_of_a_birth_holds_only_children_no_name_tells_apart() {
        use MultipleBirth::{Order, Single, Unread};
        let own = |birth| Subject {
            multiple_birth: birth,
            ..named(&["ada"], Some("female"))
        };
        let stand_in = |birth| Subject {
            stand_in: true,
            ..own(birth)
        };
        for (one, other) in [
            (Some(Unread), None),
            (Some(Unread), Some(Single)),
            (Some(Unread), Some(Unread)),
        ] {
            assert_eq!(None, births_between(&own(one), &own(other)));
            assert_eq!(None, births_between(&own(one), &stand_in(other)));
            assert_eq!(
                Some(Conflict::BirthOrderUnsaid),
                births_between(&stand_in(one), &stand_in(other)),
                "{one:?} {other:?}"
            );
        }
        assert_eq!(
            Some(Conflict::BirthOrder),
            births_between(&own(Some(Order(1))), &own(Some(Order(2)))),
            "two orders are two children, whatever they are called"
        );
        let sex_unread = Subject {
            gender: None,
            gender_unread: true,
            ..own(None)
        };
        assert!(may_link_alone(&sex_unread, &own(None)));
        assert_eq!(Vec::<Conflict>::new(), conflicts(&sex_unread, &own(None)));
    }

    #[test]
    fn no_name_outweighs_a_child_that_is_known_to_be_one_of_several() {
        use MultipleBirth::{Order, Several, Single, Unread};
        let own = |given: &[&str], birth| Subject {
            multiple_birth: birth,
            ..named(given, Some("male"))
        };
        for (one, other) in [
            (Order(2), None),
            (Order(2), Some(Unread)),
            (Order(2), Some(Several)),
            (Order(1), None),
            (Several, None),
            (Several, Some(Unread)),
            (Several, Some(Several)),
        ] {
            let twin = own(&["mohammed", "ali"], Some(one));
            let silent = own(&["mohammed"], other);
            assert!(named_alike(&twin, &silent));
            for found in [
                births_between(&twin, &silent),
                births_between(&silent, &twin),
            ] {
                assert_eq!(Some(Conflict::BirthOrderUnsaid), found, "{one:?} {other:?}");
            }
        }
        let first = own(&["mohammed"], Some(Order(1)));
        assert_eq!(None, births_between(&first, &first));
        let single = own(&["mohammed"], Some(Single));
        assert_eq!(None, births_between(&first, &single));
    }

    #[test]
    fn two_unnamed_girls_of_one_birth_are_told_apart_by_their_order() {
        let born = |order| Subject {
            multiple_birth: Some(MultipleBirth::Order(order)),
            ..named(&["baby girl"], Some("female"))
        };
        assert!(!may_link_alone(&born(1), &born(2)));
        assert_eq!(vec![Conflict::BirthOrder], conflicts(&born(1), &born(2)));
        assert!(may_link_alone(&born(2), &born(2)));
        let unsaid = named(&["baby girl"], Some("female"));
        assert_eq!(Vec::<Conflict>::new(), conflicts(&born(1), &unsaid));
        assert_eq!(
            Some(Conflict::BirthOrderUnsaid),
            births(born(1).births(), unsaid.births())
        );
    }

    #[test]
    fn a_child_of_a_multiple_birth_joins_only_when_both_say_which() {
        use MultipleBirth::{Order, Several, Single, Unread};
        let (two, unsaid) = (Some(Conflict::BirthOrder), Some(Conflict::BirthOrderUnsaid));
        let cases: [(&[MultipleBirth], &[MultipleBirth], Option<Conflict>); 17] = [
            (&[Unread], &[], unsaid),
            (&[Unread], &[Single], unsaid),
            (&[Unread], &[Order(1)], unsaid),
            (&[Unread], &[Unread], unsaid),
            (&[], &[], None),
            (&[Single], &[], None),
            (&[Single], &[Single], None),
            (&[Single], &[Order(1)], None),
            (&[Order(2)], &[Order(2)], None),
            (&[Order(2), Several], &[Order(2)], None),
            (&[Order(1)], &[Order(2)], two),
            (&[Single], &[Several], two),
            (&[Order(2), Order(1)], &[Order(2)], two),
            (&[Order(1)], &[], unsaid),
            (&[Several], &[], unsaid),
            (&[Several], &[Several], unsaid),
            (&[Several], &[Order(2)], unsaid),
        ];
        for (a, b, kept) in cases {
            assert_eq!(kept, births(a, b), "{a:?} {b:?}");
            assert_eq!(kept, births(b, a), "{b:?} {a:?}");
        }
    }

    #[test]
    fn one_record_that_says_which_child_it_is_settles_it_for_the_person() {
        use MultipleBirth::{Order, Several, Single, Unread};
        let (two, unsaid) = (Some(Conflict::BirthOrder), Some(Conflict::BirthOrderUnsaid));
        let cases: [(&[MultipleBirth], &[MultipleBirth], Option<Conflict>); 14] = [
            (&[], &[Unread], unsaid),
            (&[Unread], &[Single, Unread], unsaid),
            (&[], &[], None),
            (&[], &[Single], None),
            (&[], &[Order(1)], unsaid),
            (&[], &[Order(2)], unsaid),
            (&[], &[Several], unsaid),
            (&[Order(2)], &[Order(2)], None),
            (&[Order(2)], &[Several, Order(2)], None),
            (&[Order(2)], &[Order(1), Order(2)], None),
            (&[Order(2)], &[Several], unsaid),
            (&[Order(2)], &[Order(1), Several], two),
            (&[Several], &[Order(2)], unsaid),
            (&[Single], &[Order(2)], two),
        ];
        for (one, person, kept) in cases {
            assert_eq!(kept, births_of_person(one, person), "{one:?} {person:?}");
        }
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
