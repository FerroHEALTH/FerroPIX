// SPDX-FileCopyrightText: Cadasto B.V.
// SPDX-License-Identifier: BUSL-1.1

//! Whom a name alone does not join, over every record of the patients under one number
//! (`docs/architecture.md` §5.1, #1384).
//!
//! Two are joined by name only while no record of the one may be of another child than a
//! record of the other, and each third patient under the number is plainly the same as both
//! or plainly somebody else than both. The own number of a record says who that record is
//! about and needs no name; it says nothing of the records it was put beside before. One
//! order of a birth needs no name either, while no other record shows that two children
//! have it. No specification governs this: our own design.

use std::collections::{BTreeMap, BTreeSet};

use crate::feed::FeedError;
use crate::feed::apart::Pairs;
use crate::matching::conflict::{self, Conflict};
use crate::matching::subject::{IdentifierKey, MultipleBirth, Subject};
use crate::store::held::Held;
use crate::store::record::{PersonId, RecordId};

use super::{Me, Other, Own, Ranked, young};

/// How two patients under one number stand to each other by all their records.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Stand {
    /// The name says that they are one.
    Fits,
    /// They may be two children of one birth.
    Open,
    /// They are two: a steward or a hard conflict keeps them apart.
    Two,
    /// Nothing is said: they share no name.
    Unlike,
}

/// The records of one or more persons, taken as one patient.
#[derive(Debug, Default)]
struct Side<'a> {
    /// The persons.
    persons: BTreeSet<PersonId>,
    /// The demographics of each record.
    records: Vec<&'a Subject>,
    /// What they state of a multiple birth.
    births: Vec<MultipleBirth>,
    /// The identifiers they hold where a person has one.
    held: Held,
}

impl<'a> Side<'a> {
    /// Takes the record `subject` too.
    fn add(&mut self, subject: &'a Subject) {
        self.records.push(subject);
        self.births.extend(subject.births());
    }

    /// Takes `person` too, with those of its records that `kept` keeps.
    fn take(&mut self, person: &'a Ranked, kept: impl Fn(RecordId) -> bool) {
        self.persons.insert(person.person);
        self.held.absorb(person.held.clone());
        for (_, record) in person.records.iter().filter(|(id, _)| kept(*id)) {
            self.add(record);
        }
    }

    /// Returns the side of `person`, with those of its records that `kept` keeps.
    fn of(person: &'a Ranked, kept: impl Fn(RecordId) -> bool) -> Self {
        let mut side = Self::default();
        side.take(person, kept);
        side
    }

    /// Returns whether a steward keeps the two apart, as the pairs `kept` say.
    fn is_kept_from(&self, other: &Self, kept: &Pairs) -> bool {
        kept.apart.iter().any(|(a, b)| {
            (self.persons.contains(a) && other.persons.contains(b))
                || (self.persons.contains(b) && other.persons.contains(a))
        })
    }

    /// Returns whether a record of each `holds` together.
    fn any(&self, other: &Self, holds: impl Fn(&Subject, &Subject) -> bool) -> bool {
        self.records
            .iter()
            .any(|one| other.records.iter().any(|two| holds(one, two)))
    }

    /// Returns whether both state one order of a birth.
    fn is_ordered_as(&self, other: &Self) -> bool {
        conflict::same_order(&self.births, &other.births)
    }

    /// Returns how the two stand to each other, with the pairs `kept` a steward keeps apart.
    ///
    /// A named patient from the fifth birthday on is held by no third one, unless the two already
    /// wait as children.
    fn stand(&self, other: &Self, kept: &Pairs) -> Stand {
        let children = kept.wait(&self.persons, &other.persons);
        let open = self.any(other, |one, two| {
            conflict::unnamed(one, two)
                || ((children || young(one)) && conflict::second_names_differ(one, two))
        });
        let child = children || self.any(other, |one, two| young(one) || young(two));
        let two = || {
            self.is_kept_from(other, kept)
                || self.held.contradicts(&other.held)
                || conflict::births(&self.births, &other.births) == Some(Conflict::BirthOrder)
                || self.any(other, |one, two| !conflict::conflicts(one, two).is_empty())
        };
        if (open || child) && two() {
            Stand::Two
        } else if open && !self.is_ordered_as(other) {
            Stand::Open
        } else if self.any(other, conflict::may_link_alone) {
            Stand::Fits
        } else {
            Stand::Unlike
        }
    }

    /// Returns whether the records of `self` keep a record that was put beside them from
    /// bringing them to `other`, whose own number it carries or who carries its own. The two
    /// hold `two_numbers` of one domain or not.
    ///
    /// The number says whose that one record is, and not that those beside it are of the
    /// same patient.
    fn stays_behind(&self, other: &Self, two_numbers: bool, kept: &Pairs) -> bool {
        let child = || {
            kept.wait(&self.persons, &other.persons)
                || self.any(other, |one, two| young(one) || young(two))
        };
        !self.records.is_empty()
            && match self.stand(other, kept) {
                Stand::Two | Stand::Open => true,
                Stand::Unlike => two_numbers || child(),
                Stand::Fits => two_numbers && child(),
            }
    }
}

/// Returns whether a third patient who stands so to the one and to the other leaves it open
/// whether the two are one: it may be either of them, or it fits one and is not the other.
fn unsettled(one: Stand, other: Stand) -> bool {
    matches!(
        (one, other),
        (Stand::Open, _) | (_, Stand::Open) | (Stand::Fits, Stand::Two) | (Stand::Two, Stand::Fits)
    )
}

/// Returns the persons under the number whom a conflict with the record fed keeps out of
/// `ranked`, by the records in `matches`, each with whether it is one of two identifiers.
fn excluded<'a>(ranked: &[Ranked], matches: &'a [Other]) -> BTreeMap<PersonId, (Side<'a>, bool)> {
    let mut found: BTreeMap<PersonId, (Side<'a>, bool)> = BTreeMap::new();
    let out = |other: &&Other| ranked.iter().all(|ranked| ranked.person != other.person);
    for other in matches.iter().filter(out) {
        let (side, contradicts) = found.entry(other.person).or_default();
        side.persons.insert(other.person);
        side.add(&other.subject);
        *contradicts |= other.contradicts;
    }
    found
}

/// Returns the persons of `ranked` whom the own number of one record would join to `me` or
/// to the person that `stays`, and who wait although it does ([`Side::stays_behind`]), each
/// with whether the two hold two numbers of one domain.
///
/// A record of `me` that carries the own numbers of both joins them: its Source says that
/// the two are one.
fn dragged(
    ranked: &[Ranked],
    (me, matches): (&Me<'_>, &[Other]),
    kept: &Pairs,
    stays: impl Fn(PersonId) -> bool,
) -> Result<BTreeMap<PersonId, bool>, FeedError> {
    let said = |person: PersonId, own: Own| {
        let mut said = matches.iter().filter(|other| other.person == person);
        said.any(|other| other.own == own)
    };
    let carried = me.subject.local_identifiers.iter().chain(&me.authoritative);
    let of_me: BTreeSet<IdentifierKey> = carried.chain(me.own.as_ref()).copied().collect();
    let (mut beside, mut beside_numbers, mut names_mine) =
        (Side::default(), BTreeSet::new(), false);
    for person in ranked.iter().filter(|ranked| stays(ranked.person)) {
        beside.take(person, |record| record != me.record);
        beside_numbers.extend(person.every_number(me.numbers)?);
        names_mine |= said(person.person, Own::Theirs);
    }
    let of_mine = &beside_numbers | &of_me;
    beside_numbers.retain(|key| !of_me.contains(key));
    let mut found = BTreeMap::new();
    for other in ranked.iter().filter(|ranked| !stays(ranked.person)) {
        let theirs = other.every_number(me.numbers)?;
        if said(other.person, Own::Theirs) {
            let two = conflict::two_numbers(&beside_numbers, &theirs);
            let side = Side::of(other, |_| true);
            if !names_mine && beside.stays_behind(&side, two, kept) {
                found.insert(other.person, two);
            }
        } else if said(other.person, Own::Mine) {
            let names_me = |record: RecordId| {
                let mut said = matches.iter().filter(|other| other.record == record);
                said.any(|other| other.own == Own::Mine)
            };
            let two = conflict::two_numbers(&(&theirs - &of_me), &of_mine);
            let behind = Side::of(other, |record| !names_me(record));
            let mut mine = Side::default();
            mine.add(me.subject);
            for person in ranked.iter().filter(|ranked| stays(ranked.person)) {
                mine.take(person, |_| true);
            }
            if behind.stays_behind(&mine, two, kept) {
                found.insert(other.person, two);
            }
        }
    }
    Ok(found)
}

/// Returns the persons of `ranked` that wait for a steward beside `me` and the persons that
/// `stays` names, each with what its pair says. Those a steward or an identifier keeps from
/// them are left out: that pair says so itself.
pub(super) fn waiting(
    ranked: &[Ranked],
    (me, matches): (&Me<'_>, &[Other]),
    kept: &Pairs,
    stays: impl Fn(PersonId) -> bool,
) -> Result<BTreeMap<PersonId, Conflict>, FeedError> {
    let mut mine = Side {
        held: me.single().collect(),
        ..Side::default()
    };
    mine.add(me.subject);
    for person in ranked.iter().filter(|ranked| stays(ranked.person)) {
        mine.take(person, |_| true);
    }
    let others: Vec<(PersonId, Side<'_>, Stand)> = ranked
        .iter()
        .filter(|ranked| !stays(ranked.person))
        .map(|ranked| {
            let side = Side::of(ranked, |_| true);
            let stand = mine.stand(&side, kept);
            (ranked.person, side, stand)
        })
        .collect();
    let excluded = excluded(ranked, matches);
    let beyond: Vec<(&Side<'_>, Stand)> = excluded
        .values()
        .map(|(side, contradicts)| {
            let stand = mine.stand(side, kept);
            let two = *contradicts && stand == Stand::Fits && mine.any(side, |one, _| young(one));
            (side, if two { Stand::Two } else { stand })
        })
        .collect();
    let own = |person: PersonId| {
        matches
            .iter()
            .any(|other| other.person == person && other.names_own())
    };
    let dragged = dragged(ranked, (me, matches), kept, &stays)?;
    let waits = |(person, side, stand): &&(PersonId, Side<'_>, Stand)| {
        let mut thirds = others.iter().filter(|(third, ..)| third != person);
        if mine.is_kept_from(side, kept) || mine.held.contradicts(&side.held) {
            false
        } else if own(*person) {
            dragged.contains_key(person)
                || thirds
                    .any(|(third, beside, _)| own(*third) && side.stand(beside, kept) == Stand::Two)
        } else if mine.is_ordered_as(side) {
            let two = |beside: &Side<'_>, to_me: Stand| {
                (beside.is_ordered_as(&mine) || beside.is_ordered_as(side))
                    && (to_me == Stand::Two || side.stand(beside, kept) == Stand::Two)
            };
            *stand == Stand::Two
                || thirds.any(|(_, beside, to_me)| two(beside, *to_me))
                || beyond.iter().any(|(beside, to_me)| two(beside, *to_me))
        } else {
            *stand != Stand::Fits
                || thirds.any(|(_, beside, to_me)| unsettled(*to_me, side.stand(beside, kept)))
                || beyond.iter().any(|(beside, to_me)| {
                    let named = |one: &Side<'_>| one.any(beside, conflict::may_link_alone);
                    let of = |one: &Side<'_>, stand: Stand| match stand {
                        Stand::Open if !named(one) => Stand::Unlike,
                        stand => stand,
                    };
                    unsettled(of(&mine, *to_me), of(side, side.stand(beside, kept)))
                })
        }
    };
    Ok(others
        .iter()
        .filter(waits)
        .map(|(person, side, _)| {
            let stated = (mine.births.as_slice(), side.births.as_slice());
            let named = || {
                let records = &mut side.records.iter();
                records.any(|record| conflict::named_alike(me.subject, record))
            };
            let found = conflict::births(stated.0, stated.1);
            let found = conflict::unless_named(found, stated, named);
            let numbers = dragged.get(person).is_some_and(|two| *two);
            let otherwise = if numbers {
                Conflict::TwoNumbers
            } else {
                Conflict::Unnamed
            };
            (*person, found.unwrap_or(otherwise))
        })
        .collect())
}

#[cfg(test)]
mod tests {
    use uuid::Uuid;

    use super::{Side, Stand};
    use crate::feed::apart::Pairs;
    use crate::matching::subject::{Birth, IdentifierKey, Name, Subject};
    use crate::store::held::Held;

    /// A subject called "Baby", born in `year`, whose name counts as its own.
    fn baby(year: i16) -> Subject {
        Subject {
            names: vec![Name {
                family: Some(String::from("wolderink")),
                given: vec![String::from("baby")],
            }],
            birth: Some(Birth {
                year: year.unsigned_abs(),
                day: Some((1, 1)),
            }),
            ..Subject::default()
        }
    }

    /// The side of one record `subject` that holds the number of `digest` in one domain.
    fn side(subject: &Subject, digest: u8) -> Side<'_> {
        Side {
            records: vec![subject],
            held: std::iter::once(&IdentifierKey::new(Uuid::nil(), [digest; 32])).collect::<Held>(),
            ..Side::default()
        }
    }

    #[test]
    fn two_children_of_two_national_numbers_are_two_and_an_adult_is_held_by_no_third() {
        let year = jiff::tz::Offset::UTC
            .to_datetime(jiff::Timestamp::now())
            .year();
        let child = baby(year - 1);
        assert_eq!(
            Stand::Two,
            side(&child, 1).stand(&side(&child, 2), &Pairs::default())
        );
        assert_eq!(
            Stand::Fits,
            side(&child, 1).stand(&side(&child, 1), &Pairs::default())
        );
        let grown = baby(year - 30);
        assert_eq!(
            Stand::Fits,
            side(&grown, 1).stand(&side(&grown, 2), &Pairs::default())
        );
    }
}
