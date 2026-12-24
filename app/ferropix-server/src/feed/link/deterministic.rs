// SPDX-FileCopyrightText: Cadasto B.V.
// SPDX-License-Identifier: BUSL-1.1

//! The deterministic tier: the persons a shared authoritative identifier
//! joins, and those a hard conflict keeps apart (`docs/architecture.md`
//! §5.1). No specification governs the rules: our own design (PIXm 3.1.0
//! §2:3.104.4.1.3 leaves the cross-referencing to the Manager).

use std::collections::BTreeSet;

use sqlx::PgConnection;

use crate::feed::{Context, FeedError, Feeder};
use crate::matching::conflict::Conflict;
use crate::matching::scorer::{Grade, Scored};
use crate::store::held::Held;
use crate::store::record::{PersonId, RecordId};

use super::merge::{candidates, merge};
use super::{
    LinkKind, Linked, Me, MergeKind, Other, Ranked, lock_ranked, new_person, open_link, score_pair,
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

/// The deterministic tier: links `me`, in the person `current` before it,
/// into the person that survives the others its authoritative identifiers
/// name in `matches`, merges those into it, records a candidate for each
/// record a hard conflict holds apart, and returns what it did.
///
/// The conflict of two identifiers is one of persons: a person is held apart
/// when any of its records holds another value than `me`, than a record of
/// the person `me` is in, or than one of a person joined before it, since
/// the merge would give one person both.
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
    let mut conflicted: BTreeSet<PersonId> = BTreeSet::new();
    let mut conflicting = Vec::new();
    for other in matches {
        let found = other.conflicts(me);
        if !found.is_empty() {
            conflicted.insert(other.person);
            conflicting.push((other, found));
        }
    }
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
    let mut ranked =
        lock_ranked(connection, &persons, compared.then_some(me.single_domains)).await?;
    let contradicting = if compared {
        set_apart(&mut ranked, me, stays)
    } else {
        BTreeSet::new()
    };
    let (survivor, survivor_master) =
        surviving(connection, me, (current, identity), &ranked).await?;
    let held: BTreeSet<PersonId> = ranked
        .iter()
        .filter(|ranked| ranked.master && survivor_master && ranked.person != survivor)
        .map(|ranked| ranked.person)
        .collect();
    if current.is_none() {
        let kind = if joinable.is_subset(&contradicting) {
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
    let because = |persons: BTreeSet<PersonId>, conflict: Conflict| {
        matches
            .iter()
            .filter(move |other| persons.contains(&other.person))
            .map(move |other| (other, vec![conflict]))
    };
    conflicting.extend(because(held, Conflict::MasterIdentities));
    conflicting.extend(because(
        contradicting.clone(),
        Conflict::AuthoritativeIdentifier,
    ));
    conflicted.extend(contradicting);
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
fn held_for_review(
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
