// SPDX-FileCopyrightText: Cadasto B.V.
// SPDX-License-Identifier: BUSL-1.1

//! The deterministic tier: the persons a shared authoritative identifier
//! joins, and those a hard conflict keeps apart (`docs/architecture.md`
//! §5.1). No specification governs the rules: our own design (PIXm 3.1.0
//! §2:3.104.4.1.3 leaves the cross-referencing to the Manager).

use std::collections::{BTreeMap, BTreeSet};

use sqlx::PgConnection;
use uuid::Uuid;

use crate::feed::{Context, FeedError, Feeder, apart};
use crate::matching::conflict::{self, Conflict};
use crate::matching::scorer::{Grade, Scored};
use crate::matching::subject::{IdentifierKey, MultipleBirth};
use crate::store::held::Held;
use crate::store::record::{PersonId, RecordId};

use super::merge::{candidates, merge};
use super::{
    LinkKind, Linked, Me, MergeKind, Other, Ranked, lock_ranked, new_person, open_link, score_pair,
    young,
};

/// What the deterministic tier did.
#[derive(Debug)]
pub(super) struct Joined {
    /// The person the version is in.
    pub(super) person: PersonId,
    /// Whether that person is a master identity.
    pub(super) master: bool,
    /// The persons a hard conflict keeps from being merged into it.
    pub(super) apart: BTreeSet<PersonId>,
    /// The records it recorded as candidates.
    pub(super) recorded: BTreeSet<RecordId>,
}

/// Runs the deterministic tier and returns what it did.
///
/// It links `me`, in the person `current` before it, into the person that
/// survives the others its authoritative identifiers name in `matches`, merges
/// those into it, and records a candidate for each record a conflict holds
/// apart.
///
/// A number alone joins nobody: a person `me` is not in yet is joined only
/// when one of its records that share the number also states the same name and
/// birth date ([`conflict::may_link_alone`]), and is held apart with the
/// [`Conflict::NumberAlone`] conflict otherwise. A person `me` is in already
/// stays whole, so what a steward linked is never asked again.
///
/// The conflict of two identifiers is one of persons: a person is held apart
/// when any of its records holds another value than `me`, than a record of
/// the person `me` is in, or than one of a person joined before it, since
/// the merge would give one person both.
///
/// Nor is a person of whom nothing says that it is the same child of a birth
/// ([`Conflict::Unnamed`]), nor while the child is young one that holds another number of
/// one domain ([`Conflict::TwoNumbers`]).
///
/// A person a steward keeps apart from one that is joined ([`apart::kept`]) is
/// held apart too, with the [`Conflict::KeptApart`] conflict.
///
/// A master identity is never merged into another by matching: a master
/// record keeps its own person, a second master person the identifiers name
/// is held apart as a candidate with the [`Conflict::MasterIdentities`]
/// conflict, and only the Source's own merge joins them (PMIR 1.6.0
/// §2:3.93.4.1.3).
pub(super) async fn join(
    connection: &mut PgConnection,
    feeder: &Feeder,
    me: &Me<'_>,
    (current, matches): (Option<PersonId>, &[Other]),
    context: &Context,
    linked: &mut Linked,
) -> Result<Joined, FeedError> {
    let mut conflicting = conflicting(me, current, matches);
    let mut conflicted: BTreeSet<PersonId> =
        conflicting.iter().map(|(other, _)| other.person).collect();
    let joinable: BTreeSet<PersonId> = matches
        .iter()
        .map(|other| other.person)
        .filter(|person| !conflicted.contains(person))
        .collect();
    let identity = match (current, me.identity) {
        (None, Some(identity)) => {
            Some(crate::feed::master::person_with_id(connection, identity).await?)
        }
        _ => None,
    };
    let mut persons: Vec<PersonId> = joinable
        .iter()
        .copied()
        .chain(current)
        .chain(identity)
        .collect();
    persons.sort_unstable();
    persons.dedup();
    let stays = |person: PersonId| current == Some(person) || identity == Some(person);
    let compared = joinable.iter().any(|person| !stays(*person));
    let mut ranked = lock_ranked(connection, &persons, compared.then_some(me.numbers)).await?;
    let taken_out = if compared {
        hold_apart(connection, &mut ranked, (me, matches), &persons, stays).await?
    } else {
        BTreeMap::new()
    };
    let (survivor, survivor_master) =
        surviving(connection, me, (current, identity), &ranked).await?;
    let held: BTreeSet<PersonId> = ranked
        .iter()
        .filter(|ranked| ranked.master && survivor_master && ranked.person != survivor)
        .map(|ranked| ranked.person)
        .collect();
    if current.is_none() {
        let kind = if joinable.iter().all(|person| taken_out.contains_key(person)) {
            LinkKind::Feed
        } else {
            LinkKind::Deterministic
        };
        open_link(connection, me.record, survivor, kind, None, context).await?;
    }
    for person in ranked
        .iter()
        .map(|ranked| ranked.person)
        .filter(|person| *person != survivor && !held.contains(person))
    {
        merge(
            connection,
            person,
            survivor,
            MergeKind::Deterministic,
            context,
        )
        .await?;
        linked.merged.push(person);
    }
    conflicting.extend(
        matches
            .iter()
            .filter(|other| held.contains(&other.person))
            .map(|other| (other, vec![Conflict::MasterIdentities])),
    );
    conflicting.extend(matches.iter().filter_map(|other| {
        let conflict = taken_out.get(&other.person)?;
        Some((other, vec![*conflict]))
    }));
    conflicted.extend(taken_out.into_keys());
    let held_apart: Vec<(&Other, Scored)> = conflicting
        .into_iter()
        .map(|(other, found)| (other, held_for_review(feeder, me, other, found)))
        .collect();
    linked
        .candidates
        .extend(candidates(connection, me, &held_apart, context).await?);
    Ok(Joined {
        person: survivor,
        master: survivor_master,
        apart: conflicted,
        recorded: held_apart.iter().map(|(other, _)| other.record).collect(),
    })
}

/// Returns the records of `matches` a conflict keeps from joining `me`, in the
/// person `current`, each with its conflicts.
fn conflicting<'o>(
    me: &Me<'_>,
    current: Option<PersonId>,
    matches: &'o [Other],
) -> Vec<(&'o Other, Vec<Conflict>)> {
    let confirmed: BTreeSet<PersonId> = matches
        .iter()
        .filter(|other| conflict::may_link_alone(me.subject, &other.subject))
        .map(|other| other.person)
        .chain(current)
        .chain(me.identity)
        .collect();
    matches
        .iter()
        .filter_map(|other| {
            let mut found = other.conflicts(me);
            if found.is_empty() && !confirmed.contains(&other.person) {
                found.push(Conflict::NumberAlone);
            }
            (!found.is_empty()).then_some((other, found))
        })
        .collect()
}

/// Returns the person of `ranked` that survives, a new one when there is
/// none, and whether it is a master identity: the person `me` is in, or the
/// one `identity` names, when either is one, and the first ranked otherwise.
async fn surviving(
    connection: &mut PgConnection,
    me: &Me<'_>,
    (current, identity): (Option<PersonId>, Option<PersonId>),
    ranked: &[Ranked],
) -> Result<(PersonId, bool), FeedError> {
    let master = |person: PersonId| {
        ranked
            .iter()
            .any(|ranked| ranked.person == person && ranked.master)
    };
    let kept = if me.master || current.is_some_and(master) {
        current.or(identity)
    } else {
        ranked.first().map(|first| first.person)
    };
    let survivor = match kept {
        Some(kept) => kept,
        None => new_person(connection).await?,
    };
    Ok((survivor, me.master || master(survivor)))
}

/// Scores `me` against `other`, held apart by `conflicts`: graded at least
/// `possible`, so a steward sees the pair whatever it scores.
pub(super) fn held_for_review(
    feeder: &Feeder,
    me: &Me<'_>,
    other: &Other,
    conflicts: Vec<Conflict>,
) -> Scored {
    let mut scored = score_pair(feeder, me, other);
    scored.evidence.conflicts = conflicts;
    scored.grade = scored.grade.max(Grade::Possible);
    scored.evidence.grade = scored.grade;
    scored
}

/// Takes out of `ranked`, which holds `persons`, each one that may not join, and
/// returns them with why: a steward keeps it apart, it holds another identifier,
/// it is another child of one birth or may be, or one Source knows it by another number. A person that `stays` is never
/// taken out.
async fn hold_apart(
    connection: &mut PgConnection,
    ranked: &mut Vec<Ranked>,
    (me, matches): (&Me<'_>, &[Other]),
    persons: &[PersonId],
    stays: impl Fn(PersonId) -> bool,
) -> Result<BTreeMap<PersonId, Conflict>, FeedError> {
    let kept = if persons.len() > 1 {
        keep_apart(ranked, &apart::kept(connection, persons).await?, &stays)
    } else {
        BTreeSet::new()
    };
    let mut taken_out: BTreeMap<PersonId, Conflict> = kept
        .into_iter()
        .map(|person| (person, Conflict::KeptApart))
        .collect();
    taken_out.extend(
        set_apart(ranked, me, &stays)
            .into_iter()
            .map(|person| (person, Conflict::AuthoritativeIdentifier)),
    );
    taken_out.extend(births_apart(ranked, (me, matches), &stays));
    if young(me.subject) {
        taken_out.extend(
            numbers_apart(ranked, (me, matches), &stays)?
                .into_iter()
                .map(|person| (person, Conflict::TwoNumbers)),
        );
    }
    Ok(taken_out)
}

/// Takes out of `ranked` each person that is another child of one birth than
/// `me`, a person that `stays` or one kept before it, or that may be, and returns
/// those it took out with which of the two it is ([`conflict::births`]). A value that is
/// not read holds none of whom a record of `matches` bears the name of `me`
/// ([`conflict::unless_named`]). A person of whom nothing is said of a birth is held too
/// unless one of its records that may link to `me` alone tells (`Other::tells`).
/// Two persons who may be two children of one birth by their own records join `me` neither,
/// but for one whose own number `me` carries.
fn births_apart(
    ranked: &mut Vec<Ranked>,
    (me, matches): (&Me<'_>, &[Other]),
    stays: impl Fn(PersonId) -> bool,
) -> BTreeMap<PersonId, Conflict> {
    let mut births: Vec<MultipleBirth> = me.subject.births().to_vec();
    for person in ranked.iter().filter(|ranked| stays(ranked.person)) {
        births.extend(&person.births);
    }
    let undecided = undecided(ranked, matches);
    let mut apart = BTreeMap::new();
    ranked.retain(|person| {
        if stays(person.person) {
            return true;
        }
        let named = || {
            matches.iter().any(|other| {
                other.person == person.person && conflict::named_alike(me.subject, &other.subject)
            })
        };
        let stated = (births.as_slice(), person.births.as_slice());
        let tells = || {
            matches.iter().any(|other| {
                other.person == person.person
                    && conflict::may_link_alone(me.subject, &other.subject)
                    && other.tells(me)
            })
        };
        let found = conflict::unless_named(conflict::births(stated.0, stated.1), stated, named)
            .or_else(|| {
                let own = matches
                    .iter()
                    .any(|other| other.person == person.person && other.names_own);
                let named = tells() && (own || !undecided.contains(&person.person));
                (!conflict::same_order(stated.0, stated.1) && !named).then_some(Conflict::Unnamed)
            });
        if let Some(conflict) = found {
            apart.insert(person.person, conflict);
        } else {
            births.extend(&person.births);
        }
        found.is_none()
    });
    apart
}

/// Returns the persons of `ranked` who may be another child of one birth than another of them,
/// as each two of their records in `matches` that share a name are ([`conflict::unnamed`]).
///
/// A record that fits both says nothing of the two, so it does not end their wait.
fn undecided(ranked: &[Ranked], matches: &[Other]) -> BTreeSet<PersonId> {
    let of = |person: PersonId| matches.iter().filter(move |other| other.person == person);
    let mut found = BTreeSet::new();
    for (index, one) in ranked.iter().enumerate() {
        for other in ranked.iter().skip(index + 1) {
            let two = of(one.person)
                .any(|a| of(other.person).any(|b| conflict::unnamed(&a.subject, &b.subject)));
            let named = of(one.person)
                .any(|a| of(other.person).any(|b| conflict::named_alike(&a.subject, &b.subject)));
            if two && !named && !conflict::same_order(&one.births, &other.births) {
                found.extend([one.person, other.person]);
            }
        }
    }
    found
}

/// Takes out of `ranked` each person that may be another child of one birth than `me` by the
/// numbers of one domain, and returns those it took out ([`conflict::two_numbers`]).
///
/// Where `me`, a person that `stays` and the others hold two numbers of a domain between
/// them, the name and the shared number fit two children. A person is then the same one only
/// when a record of `matches` carries the own number of `me`, or `me` that of the record, or
/// when it holds such a number of `me` in common, so a record that carries none of them
/// joins nobody and brings no two together. A number two such persons hold is of neither:
/// it may be their mother's.
fn numbers_apart(
    ranked: &mut Vec<Ranked>,
    (me, matches): (&Me<'_>, &[Other]),
    stays: impl Fn(PersonId) -> bool,
) -> Result<BTreeSet<PersonId>, FeedError> {
    let mut mine: BTreeSet<IdentifierKey> = me
        .subject
        .local_identifiers
        .iter()
        .chain(&me.authoritative)
        .chain(me.own.as_ref())
        .filter(|key| !me.numbers.is_shared(key))
        .copied()
        .collect();
    let mut others = Vec::with_capacity(ranked.len());
    for person in ranked.iter() {
        let numbers = person.every_number(me.numbers)?;
        if stays(person.person) {
            mine.extend(numbers);
        } else {
            others.push((person.person, numbers));
        }
    }
    let mut contested: BTreeSet<Uuid> = BTreeSet::new();
    for (index, (_, numbers)) in others.iter().enumerate() {
        contested.extend(conflict::contested(&mine, numbers));
        for (_, other) in others.iter().skip(index + 1) {
            contested.extend(conflict::contested(numbers, other));
        }
    }
    let of_two = |key: &IdentifierKey, numbers: &BTreeSet<IdentifierKey>| {
        others
            .iter()
            .any(|(_, theirs)| theirs.contains(key) && conflict::two_numbers(numbers, theirs))
    };
    let same = |person: PersonId, numbers: &BTreeSet<IdentifierKey>| {
        let named = matches
            .iter()
            .any(|other| other.person == person && other.names_own);
        named
            || (!conflict::two_numbers(&mine, numbers)
                && (contested.is_empty()
                    || numbers
                        .intersection(&mine)
                        .any(|key| contested.contains(&key.domain()) && !of_two(key, numbers))))
    };
    let apart: BTreeSet<PersonId> = others
        .iter()
        .filter(|(person, numbers)| !same(*person, numbers))
        .map(|(person, _)| *person)
        .collect();
    ranked.retain(|person| !apart.contains(&person.person));
    Ok(apart)
}

/// Takes out of `ranked` each person a steward keeps apart, as the pairs `kept`
/// say, from a person that `stays` or one kept before it, and returns those it
/// took out.
fn keep_apart(
    ranked: &mut Vec<Ranked>,
    kept: &[(PersonId, PersonId)],
    stays: impl Fn(PersonId) -> bool,
) -> BTreeSet<PersonId> {
    let mut joined: Vec<PersonId> = ranked
        .iter()
        .map(|ranked| ranked.person)
        .filter(|person| stays(*person))
        .collect();
    let mut apart = BTreeSet::new();
    ranked.retain(|ranked| {
        let person = ranked.person;
        if stays(person) {
            return true;
        }
        let refused = joined
            .iter()
            .any(|other| kept.contains(&(person, *other)) || kept.contains(&(*other, person)));
        if refused {
            apart.insert(person);
        } else {
            joined.push(person);
        }
        !refused
    });
    apart
}

/// Takes out of `ranked` each person that holds another identifier, in a
/// domain that gives a person one, than `me`, a person that `stays` or one
/// kept before it, and returns those it took out.
fn set_apart(
    ranked: &mut Vec<Ranked>,
    me: &Me<'_>,
    stays: impl Fn(PersonId) -> bool,
) -> BTreeSet<PersonId> {
    let mut held: Held = me.single().collect();
    for person in ranked.iter_mut().filter(|ranked| stays(ranked.person)) {
        held.absorb(std::mem::take(&mut person.held));
    }
    let mut apart = BTreeSet::new();
    ranked.retain_mut(|person| {
        if held.contradicts(&person.held) {
            apart.insert(person.person);
            return false;
        }
        held.absorb(std::mem::take(&mut person.held));
        true
    });
    apart
}
