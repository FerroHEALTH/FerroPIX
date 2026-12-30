// SPDX-FileCopyrightText: Cadasto B.V.
// SPDX-License-Identifier: BUSL-1.1

//! Whom a name alone does not join, over every record of the patients under one number
//! (`docs/architecture.md` §5.1, #1384).
//!
//! Two are joined by name only while no record of the one may be of another child than a
//! record of the other, and each third patient under the number is plainly the same as both
//! or plainly somebody else than both. The own number of a record, or one order of a birth,
//! says who is meant and needs no name. No specification governs this: our own design.

use std::collections::{BTreeMap, BTreeSet};

use crate::matching::conflict::{self, Conflict};
use crate::matching::subject::{MultipleBirth, Subject};
use crate::store::held::Held;
use crate::store::record::PersonId;

use super::{Me, Other, Ranked, young};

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
#[derive(Debug)]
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
    /// Takes the records of `person` too.
    fn take(&mut self, person: &'a Ranked) {
        self.persons.insert(person.person);
        self.records.extend(&person.records);
        self.births.extend(&person.births);
        self.held.absorb(person.held.clone());
    }

    /// Returns the side of `person`.
    fn of(person: &'a Ranked) -> Self {
        let mut side = Self {
            persons: BTreeSet::new(),
            records: Vec::new(),
            births: Vec::new(),
            held: Held::default(),
        };
        side.take(person);
        side
    }

    /// Returns whether a steward keeps the two apart, as the pairs `kept` say.
    fn is_kept_from(&self, other: &Self, kept: &[(PersonId, PersonId)]) -> bool {
        kept.iter().any(|(a, b)| {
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

    /// Returns how the two stand to each other, with the pairs `kept` a steward keeps apart.
    ///
    /// A named patient from the fifth birthday on is held by no third one.
    fn stand(&self, other: &Self, kept: &[(PersonId, PersonId)]) -> Stand {
        let open = self.any(other, |one, two| {
            conflict::unnamed(one, two) || (young(one) && conflict::second_names_differ(one, two))
        });
        let child = self.any(other, |one, two| young(one) || young(two));
        let two = || {
            self.is_kept_from(other, kept)
                || self.held.contradicts(&other.held)
                || conflict::births(&self.births, &other.births) == Some(Conflict::BirthOrder)
                || self.any(other, |one, two| !conflict::conflicts(one, two).is_empty())
        };
        if (open || child) && two() {
            Stand::Two
        } else if open && !conflict::same_order(&self.births, &other.births) {
            Stand::Open
        } else if self.any(other, conflict::may_link_alone) {
            Stand::Fits
        } else {
            Stand::Unlike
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
        let (side, contradicts) = found.entry(other.person).or_insert_with(|| {
            let side = Side {
                persons: BTreeSet::from([other.person]),
                records: Vec::new(),
                births: Vec::new(),
                held: Held::default(),
            };
            (side, false)
        });
        side.records.push(&other.subject);
        side.births.extend(other.subject.births());
        *contradicts |= other.contradicts;
    }
    found
}

/// Returns the persons of `ranked` that wait for a steward beside `me` and the persons that
/// `stays` names, each with what its pair says. Those a steward or an identifier keeps from
/// them are left out: that pair says so itself.
pub(super) fn waiting(
    ranked: &[Ranked],
    (me, matches): (&Me<'_>, &[Other]),
    kept: &[(PersonId, PersonId)],
    stays: impl Fn(PersonId) -> bool,
) -> BTreeMap<PersonId, Conflict> {
    let mut mine = Side {
        persons: BTreeSet::new(),
        records: vec![me.subject],
        births: me.subject.births().to_vec(),
        held: me.single().collect(),
    };
    for person in ranked.iter().filter(|ranked| stays(ranked.person)) {
        mine.take(person);
    }
    let others: Vec<(PersonId, Side<'_>, Stand)> = ranked
        .iter()
        .filter(|ranked| !stays(ranked.person))
        .map(|ranked| {
            let side = Side::of(ranked);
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
            .any(|other| other.person == person && other.names_own)
    };
    others
        .iter()
        .filter(|(person, side, stand)| {
            let mut thirds = others.iter().filter(|(third, ..)| third != person);
            if mine.is_kept_from(side, kept) || mine.held.contradicts(&side.held) {
                false
            } else if own(*person) {
                thirds
                    .any(|(third, beside, _)| own(*third) && side.stand(beside, kept) == Stand::Two)
            } else if conflict::same_order(&mine.births, &side.births) {
                false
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
        })
        .map(|(person, side, _)| {
            let stated = (mine.births.as_slice(), side.births.as_slice());
            let named = || {
                let records = &mut side.records.iter();
                records.any(|record| conflict::named_alike(me.subject, record))
            };
            let found = conflict::births(stated.0, stated.1);
            let found = conflict::unless_named(found, stated, named);
            (*person, found.unwrap_or(Conflict::Unnamed))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;

    use uuid::Uuid;

    use super::{Side, Stand};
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
            persons: BTreeSet::new(),
            records: vec![subject],
            births: Vec::new(),
            held: std::iter::once(&IdentifierKey::new(Uuid::nil(), [digest; 32])).collect::<Held>(),
        }
    }

    #[test]
    fn two_children_of_two_national_numbers_are_two_and_an_adult_is_held_by_no_third() {
        let year = jiff::tz::Offset::UTC
            .to_datetime(jiff::Timestamp::now())
            .year();
        let child = baby(year - 1);
        assert_eq!(Stand::Two, side(&child, 1).stand(&side(&child, 2), &[]));
        assert_eq!(Stand::Fits, side(&child, 1).stand(&side(&child, 1), &[]));
        let grown = baby(year - 30);
        assert_eq!(Stand::Fits, side(&grown, 1).stand(&side(&grown, 2), &[]));
    }
}
