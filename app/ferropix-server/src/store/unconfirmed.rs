// SPDX-FileCopyrightText: Cadasto B.V.
// SPDX-License-Identifier: BUSL-1.1

//! The persons joined with no steward whose records speak against it, which
//! `ferropix matching unconfirmed` lists.
//!
//! Up to v0.0.70 a number two records share in an `authoritative` domain
//! joined their persons whatever else they stated, short of another birth
//! year or gender. An upgrade leaves those persons as they are, so this reads
//! each person such a number joined and names the ones whose records do not
//! all agree on a name and a birth date ([`conflict::may_link_alone`]). Up to
//! v0.0.73 nothing compared the birth order, so it names too each person a
//! number or a score joined that holds the records of two children of one birth
//! ([`conflict::twins`], #1297), or a record whose Source stated a birth or a sex that
//! is not read, which up to v0.0.74 counted as none ([`conflict::gender_unread`],
//! #1350), or two that may be of two children of whom neither says a word: two newborns
//! without a name of their own, or a young child with two numbers of one domain (#1370), or
//! with a name alone that a Source took back since (#1384).
//! Each person is named with every [`Reason`]. It
//! writes nothing and returns ids and counts alone: a steward looks at the
//! person and decides. No specification governs the list: our own design
//! (`docs/architecture.md` §5.1).

use std::collections::{BTreeMap, BTreeSet};

use uuid::Uuid;

use crate::matching::conflict;
use crate::matching::subject::{IdentifierKey, MultipleBirth, Subject};
use crate::store::blocking::unpacked_keys;
use crate::store::seal::SealError;
use crate::store::{Store, StoreError, record};

/// The persons one page of the read holds.
const PAGE: i64 = 1_000;

/// Why a person is listed, by the conflict that would keep two of its records apart today.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Reason {
    /// Two records state two children of one birth.
    BirthOrder,
    /// The person is a young child and two records hold two numbers of one domain.
    TwoNumbers,
    /// Two newborns, neither with a name of its own, and nothing says that they are one.
    Unnamed,
    /// A record states a birth that is not read, and no name tells.
    BirthOrderUnsaid,
    /// A record states a gender that is not read beside one that states one, and no name
    /// tells.
    GenderUnread,
    /// Only a number joins two of the records.
    NumberAlone,
    /// A record states a birth or a gender that is not read, and a name alone tells. It may
    /// be a stand-in that came in when the child was older.
    NameAlone,
}

impl Reason {
    /// Returns the word the list prints.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::BirthOrder => "birth_order",
            Self::TwoNumbers => "two_numbers",
            Self::Unnamed => "unnamed",
            Self::BirthOrderUnsaid => "birth_order_unsaid",
            Self::GenderUnread => "gender_unread",
            Self::NumberAlone => "number_alone",
            Self::NameAlone => "name_alone",
        }
    }
}

/// A person joined with no steward whose records do not all agree.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Unconfirmed {
    /// The person.
    pub person: Uuid,
    /// How many current records it holds.
    pub records: usize,
    /// The latest merge a shared number or a score made into it that stands,
    /// which a steward undoes; none when each record joined as it arrived.
    pub merge: Option<Uuid>,
    /// Why it is listed, the most telling reason first.
    pub reasons: BTreeSet<Reason>,
}

/// A current record of a person.
struct Held {
    /// What it states.
    subject: Subject,
    /// Its own identifier.
    own: IdentifierKey,
    /// Every number it holds, its own among them, and none its Source took back.
    numbers: BTreeSet<IdentifierKey>,
    /// When it began.
    began: jiff::Timestamp,
}

/// A row of the read of the records: the person, the demographics, when the record began,
/// the packed keys of its own identifier and those it carries, and whether it is in use.
type HeldRow = (Uuid, String, i64, Vec<u8>, bool);

/// Reads the persons a shared number or a score joined whose records do not all
/// agree, by id.
///
/// # Errors
/// Returns [`StoreError`] when a statement fails or stored demographics are no
/// `Patient`.
pub async fn unconfirmed(store: &Store) -> Result<Vec<Unconfirmed>, StoreError> {
    let numbers = record::domains_seen(&mut *store.pool().acquire().await?)
        .await?
        .numbers;
    let mut found = Vec::new();
    let mut after = Uuid::nil();
    loop {
        let joined: Vec<(Uuid, Option<Uuid>, bool)> = sqlx::query_as(
            "SELECT p.id,
                    (SELECT m.id FROM pix.merge m
                     WHERE m.survivor_id = p.id
                       AND m.kind IN ('deterministic', 'probabilistic')
                       AND m.reverted_at IS NULL
                     ORDER BY m.made_at DESC, m.id DESC LIMIT 1),
                    EXISTS (SELECT 1 FROM pix.link l
                            WHERE l.person_id = p.id AND upper_inf(l.valid)
                              AND l.kind = 'deterministic')
                    OR EXISTS (SELECT 1 FROM pix.merge m
                               WHERE m.survivor_id = p.id AND m.kind = 'deterministic'
                                 AND m.reverted_at IS NULL)
             FROM pix.person p
             WHERE p.id > $1 AND p.status = 'active'
               AND (EXISTS (SELECT 1 FROM pix.link l
                            WHERE l.person_id = p.id AND upper_inf(l.valid)
                              AND l.kind IN ('deterministic', 'probabilistic'))
                    OR EXISTS (SELECT 1 FROM pix.merge m
                               WHERE m.survivor_id = p.id
                                 AND m.kind IN ('deterministic', 'probabilistic')
                                 AND m.reverted_at IS NULL))
             ORDER BY p.id LIMIT $2",
        )
        .bind(after)
        .bind(PAGE)
        .fetch_all(store.pool())
        .await?;
        let Some((last, _, _)) = joined.last() else {
            return Ok(found);
        };
        after = *last;
        let ids: Vec<Uuid> = joined.iter().map(|(person, _, _)| *person).collect();
        let heads: Vec<HeldRow> = sqlx::query_as(
            "SELECT l.person_id, v.demographics::text, extract(epoch FROM r.created_at)::bigint,
                    uuid_send(r.domain_id) || r.identifier_hmac
                        || coalesce(b.carried, ''::bytea),
                    r.active AND r.removed_at IS NULL
             FROM pix.link l
             JOIN pix.source_record r ON r.id = l.record_id
             JOIN pix.source_record_version v ON v.record_id = r.id AND v.version = r.head_version
             LEFT JOIN pix.record_block b ON b.record_id = r.id
             WHERE l.person_id = ANY($1) AND upper_inf(l.valid)
             ORDER BY l.person_id, r.id",
        )
        .bind(&ids)
        .fetch_all(store.pool())
        .await?;
        let mut held: BTreeMap<Uuid, Vec<Held>> = BTreeMap::new();
        for (person, text, began, keys, in_use) in heads {
            let patient = crate::store::demographics::patient(&text)?;
            let began = record::began(began)?;
            let keys = unpacked_keys(Some(&keys))
                .collect::<Result<Vec<_>, _>>()
                .map_err(StoreError::Seal)?;
            let own = *keys.first().ok_or(StoreError::Seal(SealError::Malformed))?;
            let carried = keys
                .into_iter()
                .filter(|key| in_use && !numbers.is_shared(key));
            held.entry(person).or_default().push(Held {
                subject: Subject::from_patient(&patient, BTreeSet::new()).begun(began),
                own,
                numbers: carried.collect(),
                began,
            });
        }
        for (person, merge, by_number) in joined {
            let records = held.remove(&person).unwrap_or_default();
            let reasons = reasons(&records, by_number);
            if !reasons.is_empty() {
                found.push(Unconfirmed {
                    person,
                    records: records.len(),
                    merge,
                    reasons,
                });
            }
        }
    }
}

/// Returns why the `records` of one person, joined `by_number` or by a score, may be of
/// two, none when nothing speaks against it.
fn reasons(records: &[Held], by_number: bool) -> BTreeSet<Reason> {
    let mut found = BTreeSet::new();
    let unread = |one: &Held| one.subject.multiple_birth == Some(MultipleBirth::Unread);
    for (index, a) in records.iter().enumerate() {
        for b in records.iter().skip(index + 1) {
            let (one, other) = (&a.subject, &b.subject);
            let named = conflict::named_alike(one, other);
            found.extend(
                [
                    (conflict::twins(one, other), Reason::BirthOrder),
                    (two_numbers(a, b), Reason::TwoNumbers),
                    ((unread(a) || unread(b)) && !named, Reason::BirthOrderUnsaid),
                    (conflict::gender_unread(one, other), Reason::GenderUnread),
                    (conflict::by_name_alone(one, other), Reason::NameAlone),
                ]
                .into_iter()
                .filter_map(|(holds, reason)| holds.then_some(reason)),
            );
        }
    }
    let linked = |a: &Held, b: &Held| conflict::may_link_alone(&a.subject, &b.subject);
    if !agree(records, linked) {
        found.extend(by_number.then_some(Reason::NumberAlone));
    } else if !agree(records, |a, b| linked(a, b) && tells(a, b)) {
        found.insert(Reason::Unnamed);
    }
    found
}

/// Returns whether `a` and `b` hold two numbers of one domain and are of a child that was
/// young when the later of the two began, which is when they could first be joined.
fn two_numbers(a: &Held, b: &Held) -> bool {
    was_young(a, b) && !own_in_other(a, b) && conflict::two_numbers(&a.numbers, &b.numbers)
}

/// Returns whether `a` and `b` are of a child that was young when the later of the two began.
fn was_young(a: &Held, b: &Held) -> bool {
    a.subject
        .birth
        .is_some_and(|birth| birth.young_at(a.began.max(b.began)))
}

/// Returns whether `a` or `b` holds the own number of the other, so that they are of one
/// patient.
fn own_in_other(a: &Held, b: &Held) -> bool {
    a.numbers.contains(&b.own) || b.numbers.contains(&a.own)
}

/// Returns whether a name, an order of birth or the own number of one in the other says
/// that `a` and `b` are of one child of a birth ([`conflict::unnamed`],
/// [`conflict::only_a_former_name`]).
fn tells(a: &Held, b: &Held) -> bool {
    own_in_other(a, b)
        || conflict::same_order(a.subject.births(), b.subject.births())
        || !(conflict::unnamed(&a.subject, &b.subject)
            || (was_young(a, b) && conflict::only_a_former_name(&a.subject, &b.subject)))
}

/// Returns whether each of `records` agrees with another one as `alike` says, and that one
/// with the next, until all are reached.
fn agree(records: &[Held], alike: impl Fn(&Held, &Held) -> bool) -> bool {
    let mut apart: Vec<&Held> = records.iter().collect();
    let Some(first) = apart.pop() else {
        return true;
    };
    let mut reached = vec![first];
    while let Some(from) = reached.pop() {
        let (joined, others): (Vec<&Held>, Vec<&Held>) =
            apart.into_iter().partition(|record| alike(from, record));
        reached.extend(joined);
        apart = others;
    }
    apart.is_empty()
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;

    use uuid::Uuid;

    use super::{Held, Reason, reasons};
    use crate::matching::subject::{Birth, IdentifierKey, MultipleBirth, Name, Subject};

    /// The number `value` of the domain `domain`.
    fn key(domain: u128, value: u8) -> IdentifierKey {
        IdentifierKey::new(Uuid::from_u128(domain), [value; 32])
    }

    /// Records of `subjects`, each of a domain of its own, that began in `year`.
    fn held_in(year: u16, subjects: &[Subject]) -> Vec<Held> {
        subjects
            .iter()
            .zip(1..)
            .map(|(subject, domain)| Held {
                subject: subject.clone(),
                own: key(domain, 1),
                numbers: BTreeSet::from([key(domain, 1)]),
                began: format!("{year}-06-01T00:00:00Z").parse().expect("a time"),
            })
            .collect()
    }

    /// Why a person of `subjects` joined by a number is listed.
    fn listed(subjects: &[Subject]) -> Vec<Reason> {
        reasons(&held_in(2026, subjects), true)
            .into_iter()
            .collect()
    }

    /// A subject of the family names `families`, known as Ada.
    fn ada(families: &[&str]) -> Subject {
        Subject {
            names: families
                .iter()
                .map(|family| Name {
                    family: Some((*family).to_owned()),
                    given: vec![String::from("ada")],
                })
                .collect(),
            birth: Some(Birth {
                year: 1958,
                day: Some((3, 14)),
            }),
            ..Subject::default()
        }
    }

    #[test]
    fn records_of_one_name_agree_and_another_name_does_not() {
        let proefsma = || ada(&["proefsma"]);
        assert_eq!(Vec::<Reason>::new(), listed(&[]));
        assert_eq!(Vec::<Reason>::new(), listed(&[proefsma()]));
        assert_eq!(Vec::<Reason>::new(), listed(&[proefsma(), proefsma()]));
        let other = [proefsma(), proefsma(), ada(&["voorbeeld"])];
        assert_eq!(vec![Reason::NumberAlone], listed(&other));
        let by_score = reasons(&held_in(2026, &other), false);
        assert_eq!(BTreeSet::new(), by_score, "no number joined them");
    }

    #[test]
    fn a_record_of_both_names_brings_the_two_together() {
        let three = [
            ada(&["proefsma"]),
            ada(&["voorbeeld"]),
            ada(&["voorbeeld", "proefsma"]),
        ];
        assert_eq!(Vec::<Reason>::new(), listed(&three));
    }

    #[test]
    fn a_record_without_an_order_does_not_hide_two_children() {
        let born = |order| Subject {
            multiple_birth: Some(MultipleBirth::Order(order)),
            ..ada(&["proefsma"])
        };
        let three = [born(1), ada(&["proefsma"]), born(2)];
        assert_eq!(vec![Reason::BirthOrder], listed(&three));
        let one = [born(1), ada(&["proefsma"]), born(1)];
        assert_eq!(Vec::<Reason>::new(), listed(&one));
    }

    #[test]
    fn a_birth_or_a_sex_that_is_not_read_is_listed_beside_another_record() {
        let unnamed = || Subject {
            stand_in: true,
            ..ada(&["proefsma"])
        };
        let unread = Subject {
            multiple_birth: Some(MultipleBirth::Unread),
            ..unnamed()
        };
        assert_eq!(Vec::<Reason>::new(), listed(std::slice::from_ref(&unread)));
        let named = [ada(&["proefsma"]), unread.clone()];
        assert_eq!(vec![Reason::NameAlone], listed(&named));
        let both = [unnamed(), unread];
        assert_eq!(
            vec![Reason::Unnamed, Reason::BirthOrderUnsaid],
            listed(&both)
        );
        let sex = |gender: Option<&str>| Subject {
            gender: gender.map(str::to_owned),
            gender_unread: gender.is_none(),
            ..unnamed()
        };
        let sexes = listed(&[sex(None), sex(Some("female"))]);
        assert!(sexes.contains(&Reason::GenderUnread), "{sexes:?}");
        let silent = listed(&[sex(None), unnamed()]);
        assert!(!silent.contains(&Reason::GenderUnread), "{silent:?}");
    }

    #[test]
    fn two_newborns_without_a_name_are_listed_until_a_record_tells() {
        let unnamed = || Subject {
            stand_in: true,
            ..ada(&["proefsma"])
        };
        assert_eq!(vec![Reason::Unnamed], listed(&[unnamed(), unnamed()]));
        let later = [unnamed(), unnamed(), ada(&["proefsma"])];
        assert_eq!(Vec::<Reason>::new(), listed(&later));
        let born = || Subject {
            multiple_birth: Some(MultipleBirth::Order(2)),
            ..unnamed()
        };
        assert_eq!(Vec::<Reason>::new(), listed(&[born(), born()]));
        let mut carrying = held_in(2026, &[unnamed(), unnamed()]);
        let own = carrying[0].own;
        carrying[1].numbers.insert(own);
        assert_eq!(BTreeSet::new(), reasons(&carrying, true));
    }

    #[test]
    fn two_numbers_of_one_domain_are_listed_for_a_child_that_was_young() {
        let twice = |year| {
            let mut records = held_in(year, &[ada(&["proefsma"]), ada(&["proefsma"])]);
            records[1].own = key(1, 2);
            records[1].numbers = BTreeSet::from([key(1, 2)]);
            reasons(&records, true)
        };
        assert_eq!(BTreeSet::from([Reason::TwoNumbers]), twice(1960));
        assert_eq!(BTreeSet::new(), twice(2026), "an adult registered twice");
        let mut of_mother = held_in(1960, &[ada(&["proefsma"]), ada(&["proefsma"])]);
        for (record, child) in of_mother.iter_mut().zip([1, 2]) {
            record.own = key(1, child);
            record.numbers = BTreeSet::from([key(1, child), key(1, 7)]);
        }
        let two = BTreeSet::from([Reason::TwoNumbers]);
        assert_eq!(two, reasons(&of_mother, true), "the mother's is in both");
        of_mother[1].numbers.insert(key(1, 1));
        assert_eq!(
            BTreeSet::new(),
            reasons(&of_mother, true),
            "one is the other's"
        );
    }

    #[test]
    fn two_records_that_state_nothing_do_not_agree() {
        let silent = [Subject::default(), Subject::default()];
        assert_eq!(vec![Reason::NumberAlone], listed(&silent));
    }
}
