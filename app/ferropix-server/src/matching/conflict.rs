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
//!
//! Two records of which neither has a name of the patient's own may be of two children of
//! one birth although neither says that there was one ([`unnamed`]), and so may two of
//! a young child to which one Source gave two numbers ([`two_numbers`], #1370).

use std::collections::BTreeSet;

use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::matching::subject::{IdentifierKey, MultipleBirth, Name, Subject};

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
    /// Neither has a name of the patient's own, so the two may be children of one birth
    /// of which neither says a word ([`unnamed`]).
    Unnamed,
    /// The patient is a young child and holds two numbers of one identifier domain, so
    /// their Source may have given them to two children ([`two_numbers`]).
    TwoNumbers,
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
    other_gender(a, b) && !named_alike(a, b)
}

/// Returns whether a gender that is not read may be another one than the other states.
fn other_gender(a: &Subject, b: &Subject) -> bool {
    (a.gender_unread && (b.gender_unread || b.gender.is_some()))
        || (b.gender_unread && a.gender.is_some())
}

/// Returns whether nothing but a name of the patient's own ([`named_alike`]) lets `a` and
/// `b` be one, since the birth or the gender one of them states is not read.
#[must_use]
pub fn by_name_alone(a: &Subject, b: &Subject) -> bool {
    let unread = |one: &Subject| one.births().contains(&MultipleBirth::Unread);
    (unread(a) || unread(b) || other_gender(a, b)) && named_alike(a, b)
}

/// Returns whether a name of `a` and one of `b` state the same family name and the same
/// first given name.
fn one_name(a: &Name, b: &Name) -> bool {
    a.family.is_some()
        && !a.given.is_empty()
        && a.family == b.family
        && a.given.first() == b.given.first()
}

/// Returns whether the first given name of `name`, which `a` and `b` share, is the
/// patient's own by one of the two ([`Subject::is_named`]).
fn is_own(name: &Name, a: &Subject, b: &Subject) -> bool {
    let given = name.given.first();
    given.is_some_and(|given| a.is_named(given) || b.is_named(given))
}

/// Returns whether a name of `a` and one of `b` state one family name and one first given name,
/// and `holds` of the two.
#[must_use]
pub fn shared_name(a: &Subject, b: &Subject, holds: impl Fn(&Name, &Name) -> bool) -> bool {
    a.names
        .iter()
        .any(|x| b.names.iter().any(|y| one_name(x, y) && holds(x, y)))
}

/// Returns whether `a` and `b` state one full birth date and share no first given name.
#[must_use]
pub fn otherwise_named(a: &Subject, b: &Subject) -> bool {
    let born = a.birth.is_some_and(|birth| birth.day.is_some()) && a.birth == b.birth;
    born && !shared_name(a, b, |_, _| true)
}

/// Returns whether `a` and `b`, born on one day, may be two children of one birth by name.
///
/// The name they share is of neither the patient's own, or both began before a child
/// surely has one and they share none.
///
/// A stand-in such as "Baby girl" is all a hospital has of a newborn, and an alias of a
/// child that is named since. Second given names say nothing here, since a patient states
/// them in one record and not in another.
#[must_use]
pub fn unnamed(a: &Subject, b: &Subject) -> bool {
    a.birth == b.birth
        && !shared_name(a, b, |name, _| is_own(name, a, b))
        && ((a.stand_in && b.stand_in) || shared_name(a, b, |_, _| true))
}

/// Returns whether `a` and `b` both state one place in the order of a birth, which says
/// which child it is where no name does. "No multiple birth" is no such place: some
/// sources send it for everybody.
#[must_use]
pub fn same_order(a: &[MultipleBirth], b: &[MultipleBirth]) -> bool {
    a.iter()
        .any(|birth| matches!(birth, MultipleBirth::Order(_)) && b.contains(birth))
}

/// Returns the domains in which the numbers `a` of one and `b` of the other name two: each
/// holds a number of it that the other does not.
///
/// One they share takes nothing back: it may be the number of the mother, which her
/// hospital sends beside that of each child.
pub fn contested<'k>(
    a: &'k BTreeSet<IdentifierKey>,
    b: &'k BTreeSet<IdentifierKey>,
) -> impl Iterator<Item = Uuid> + 'k {
    a.difference(b)
        .map(IdentifierKey::domain)
        .filter(|one| b.difference(a).any(|theirs| theirs.domain() == *one))
}

/// Returns whether the numbers `a` of one and `b` of the other name two in one domain
/// ([`contested`]).
#[must_use]
pub fn two_numbers(a: &BTreeSet<IdentifierKey>, b: &BTreeSet<IdentifierKey>) -> bool {
    contested(a, b).next().is_some()
}

/// Returns whether `a` and `b` state two second given names, neither of them the
/// beginning of the other, as an initial is.
fn other_second_names(a: &Name, b: &Name) -> bool {
    a.given
        .get(1)
        .zip(b.given.get(1))
        .is_some_and(|(a, b)| !a.starts_with(b.as_str()) && !b.starts_with(a.as_str()))
}

/// Returns whether `a` and `b` share a first given name, and the second names beside it differ
/// wherever they do.
///
/// Two children of one birth can share the first, such as "Maria Ada" and "Maria Eva".
#[must_use]
pub fn second_names_differ(a: &Subject, b: &Subject) -> bool {
    shared_name(a, b, other_second_names) && !shared_name(a, b, |x, y| !other_second_names(x, y))
}

/// Returns whether `a` and `b` share a first given name, and every one they share was taken
/// back by a Source ([`Subject::took_back`]).
///
/// A child who is called Emma since and was "Baby girl" before shares that with a twin.
#[must_use]
pub fn only_a_former_name(a: &Subject, b: &Subject) -> bool {
    shared_name(a, b, |_, _| true) && !shared_name(a, b, |x, y| !a.took_back(x) && !b.took_back(y))
}

/// Returns whether the name that `a` and `b` share may be of two young children of one birth,
/// though a Source gave it as the patient's own.
#[must_use]
pub fn of_two_children(a: &Subject, b: &Subject) -> bool {
    second_names_differ(a, b) || only_a_former_name(a, b)
}

/// Returns whether one name of `a` and one of `b` state the same family name and the same
/// first given name, and neither their birth years nor their genders differ.
///
/// It is for a message that states no full birth date, which [`may_link_alone`] asks for.
#[must_use]
pub fn may_be_named(a: &Subject, b: &Subject) -> bool {
    shared_name(a, b, |_, _| true) && conflicts(a, b).is_empty()
}

/// Returns whether nothing that both `a` and `b` state keeps them from being one patient: what
/// one leaves out, or a name given for want of one, says nothing.
#[must_use]
pub fn may_be_one(a: &Subject, b: &Subject) -> bool {
    fn same<T: PartialEq>(x: Option<&T>, y: Option<&T>) -> bool {
        x.is_none() || y.is_none() || x == y
    }
    let day = |one: &Subject| one.birth.and_then(|birth| birth.day);
    let wanting = [a, b]
        .iter()
        .any(|one| one.stand_in || !one.placeholders.is_empty());
    let alike = |x: &Name, y: &Name| {
        let given = wanting || same(x.given.first(), y.given.first());
        given && same(x.family.as_ref(), y.family.as_ref())
    };
    let names = a.names.is_empty()
        || b.names.is_empty()
        || a.names.iter().any(|x| b.names.iter().any(|y| alike(x, y)));
    let apart = |one: &Conflict| *one != Conflict::GenderUnread;
    names && same(day(a).as_ref(), day(b).as_ref()) && !conflicts(a, b).iter().any(apart)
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
    born && shared_name(a, b, |x, y| !other_second_names(x, y) && is_own(x, a, b))
}

/// Returns what keeps `a` and `b` apart by what the two state of a multiple birth
/// ([`births`]), or by neither having a name of its own ([`unnamed`]).
///
/// A value that is not read does so only where the name does not tell ([`named_alike`]), and
/// a missing name only while no order says that the two are one child.
#[must_use]
pub fn births_between(a: &Subject, b: &Subject) -> Option<Conflict> {
    let (one, other) = (a.births(), b.births());
    unless_named(births(one, other), (one, other), || named_alike(a, b))
        .or_else(|| (!same_order(one, other) && unnamed(a, b)).then_some(Conflict::Unnamed))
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
    let named = shared_name(a, b, |_, _| true);
    let born = a.birth.is_some_and(|birth| birth.day.is_some()) && a.birth == b.birth;
    let gender = a.gender.is_none() || b.gender.is_none() || a.gender == b.gender;
    named && born && gender && !gender_unread(a, b) && !twins(a, b)
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;

    use uuid::Uuid;

    use super::{
        Conflict, births, births_between, births_of_person, conflicts, may_link_alone, named_alike,
        two_numbers,
    };
    use crate::matching::subject::{Birth, IdentifierKey, MultipleBirth, Name, Subject};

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
    fn two_newborns_without_a_name_of_their_own_are_joined_by_one_order_alone() {
        use MultipleBirth::{Order, Single};
        let baby = |given: &[&str], birth| Subject {
            stand_in: true,
            multiple_birth: birth,
            ..named(given, Some("female"))
        };
        let unnamed = Some(Conflict::Unnamed);
        for (one, other, held) in [
            (None, None, unnamed),
            (Some(Single), Some(Single), unnamed),
            (Some(Single), None, unnamed),
            (Some(Single), Some(Order(1)), unnamed),
            (Some(Order(2)), Some(Order(2)), None),
        ] {
            let (a, b) = (baby(&["baby"], one), baby(&["baby"], other));
            assert_eq!(held, births_between(&a, &b), "{one:?} {other:?}");
            assert_eq!(held, births_between(&b, &a), "{other:?} {one:?}");
        }
        let silent = baby(&["baby"], None);
        for other in [&["baby", "a"][..], &["ada"], &[]] {
            assert_eq!(unnamed, births_between(&silent, &baby(other, None)));
        }
        let own = named(&["ada"], Some("female"));
        assert_eq!(None, births_between(&own, &baby(&["ada"], None)));
        assert_eq!(None, births_between(&own, &silent), "no name is shared");
        let later = Subject {
            birth: Some(Birth {
                year: 1958,
                day: Some((3, 15)),
            }),
            ..baby(&["baby"], None)
        };
        assert_eq!(None, births_between(&silent, &later), "born on another day");
    }

    #[test]
    fn a_name_neither_leads_with_joins_no_two() {
        let renamed = |given: &str| Subject {
            names: [given, "baby"]
                .iter()
                .flat_map(|given| named(&[*given], None).names)
                .collect(),
            ..named(&[], None)
        };
        let held = births_between(&renamed("ada"), &renamed("eva"));
        assert_eq!(Some(Conflict::Unnamed), held);
        assert_eq!(None, births_between(&renamed("ada"), &renamed("ada")));
        let second = |given| named(&["maria", given], None);
        assert_eq!(None, births_between(&second("ada"), &second("eva")));
    }

    #[test]
    fn two_numbers_of_one_domain_are_two_whatever_else_is_in_common() {
        let keys = |held: &[(u128, u8)]| {
            held.iter()
                .map(|(domain, hmac)| IdentifierKey::new(Uuid::from_u128(*domain), [*hmac; 32]))
                .collect::<BTreeSet<_>>()
        };
        let hospital = keys(&[(1, 1), (9, 9)]);
        for (other, two) in [
            (keys(&[(1, 2), (9, 9)]), true),
            (keys(&[(1, 1), (9, 9)]), false),
            (keys(&[(1, 1), (1, 2)]), false),
            (keys(&[(1, 2), (1, 3)]), true),
            (keys(&[(2, 2), (9, 9)]), false),
            (keys(&[]), false),
        ] {
            assert_eq!(two, two_numbers(&hospital, &other), "{other:?}");
            assert_eq!(two, two_numbers(&other, &hospital), "{other:?}");
        }
        let of_mother = |child| keys(&[(1, child), (1, 7)]);
        assert!(two_numbers(&of_mother(1), &of_mother(2)));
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
