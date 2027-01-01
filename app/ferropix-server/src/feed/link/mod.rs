// SPDX-FileCopyrightText: Cadasto B.V.
// SPDX-License-Identifier: BUSL-1.1

//! The cross-referencing a feed runs over one record version, inside its
//! transaction.
//!
//! The deterministic tier (`docs/architecture.md` §5.1): every other record
//! whose current version carries one of this version's `authoritative`
//! identifiers is the same patient when it states the same name and birth
//! date too. A number alone, or a hard conflict, becomes a candidate instead. The persons named are locked in key
//! order, the oldest survives, and every other is merged into it, unless
//! the two persons hold different identifiers where a domain gives a person
//! one. The probabilistic tier (§5.2): every record sharing a blocking key
//! with this version, in another person, is scored, and a pair graded
//! `possible` or better is an open candidate, linked alone only when
//! `auto_link` is on, the pair grades `certain`, no hard conflict stands
//! between them and they agree on enough
//! ([`conflict::may_link_alone`]). PIXm leaves the cross-referencing to the
//! Manager (PIXm 3.1.0 §2:3.104.4.1.3): the rules are our own design.

use std::collections::{BTreeMap, BTreeSet};

use sqlx::PgConnection;
use uuid::Uuid;

use crate::config::section::matching::BlockingKey;
use crate::feed::belonging::Minted;
use crate::feed::version::Written;
use crate::feed::write::{self, Subjects};
use crate::feed::{CandidateId, Context, FeedError, Feeder, apart};
use crate::matching::blocking::{self, Phonetic};
use crate::matching::conflict::{self, Conflict};
use crate::matching::features::{self, FeaturesError};
use crate::matching::scorer::{Grade, Scored};
use crate::matching::subject::{IdentifierKey, MultipleBirth, Subject};
use crate::store::StoreError;
use crate::store::blocking::unpacked_keys;
use crate::store::evidence::open_unnamed;
use crate::store::held::{Held, held_keys};
use crate::store::record::{PersonId, RecordId};
use crate::store::shared_number::Numbers;

pub(in crate::feed) mod candidates;
mod corrected;
mod counted;
mod deterministic;
pub(in crate::feed) mod merge;
mod once;
pub(in crate::feed) mod passed;
mod third;
pub(in crate::feed) mod withdrawn;

use self::candidates::{Blocked, Read};
use self::deterministic::{Joined, join};
use self::merge::{Moved, Recording, candidates, merge_moving};

/// The kinds of link the feed opens, as the schema spells them.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum LinkKind {
    /// The record's first person, made when it arrived alone.
    Feed,
    /// An authoritative identifier agreed.
    Deterministic,
    /// Moved by a person merge.
    Merge,
    /// The scorer graded the pair certain with `auto_link` on.
    Probabilistic,
}

impl LinkKind {
    /// Returns the stored spelling.
    const fn as_str(self) -> &'static str {
        match self {
            Self::Feed => "feed",
            Self::Deterministic => "deterministic",
            Self::Merge => "merge",
            Self::Probabilistic => "probabilistic",
        }
    }
}

/// Why two persons are merged, as the schema spells it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum MergeKind {
    /// The Source resolved a duplicate (PIXm 3.1.0 §2:3.104.4.2.3).
    Source,
    /// A shared authoritative identifier.
    Deterministic,
    /// An automatic probabilistic link.
    Probabilistic,
    /// A steward's decision.
    Steward,
}

impl MergeKind {
    /// Returns the stored spelling.
    const fn as_str(self) -> &'static str {
        match self {
            Self::Source => "source",
            Self::Deterministic => "deterministic",
            Self::Probabilistic => "probabilistic",
            Self::Steward => "steward",
        }
    }
}

/// The version the cross-referencing runs over.
#[derive(Debug, Clone)]
pub(super) struct Me<'a> {
    /// The record.
    pub record: RecordId,
    /// Its version.
    pub version: i32,
    /// Whether it is a record of the master domain, a master identity.
    pub master: bool,
    /// The person a master record names by its value, which an ITI-93
    /// create links it to, made with this id when the store lacks it.
    pub identity: Option<PersonId>,
    /// Its demographics as the scorer compares them.
    pub subject: &'a Subject,
    /// The identifiers it carries in `authoritative` domains, one many
    /// persons hold aside.
    pub authoritative: Vec<IdentifierKey>,
    /// The record's own identifier, which its body need not repeat.
    pub own: Option<IdentifierKey>,
    /// Which numbers of the store say who a record is about.
    pub numbers: &'a Numbers,
    /// The `local` domains of the store, which an identifier another
    /// record's head carries is compared in.
    pub local_domains: &'a BTreeSet<Uuid>,
    /// Its phonetic blocking key.
    pub phonetic: Option<Phonetic>,
    /// Its `(postal code, birth date)` blocking key.
    pub postal: Option<String>,
    /// Whether the version states the demographics of the head before it,
    /// so a pair it scores as its open candidate holds is left as it is.
    pub unchanged: bool,
    /// Whether the head before it carried identifiers, and others than it does.
    pub renumbered: bool,
    /// The person its open link names, as the record's lock read it.
    pub current: Current,
    /// The records of the other patients who had its own identifier ([`passed::holders`]).
    pub holders: Vec<RecordId>,
}

impl Me<'_> {
    /// Returns it with what the write of its version read of the head before it. A record whose
    /// patient a steward or its Source `said` is not weighed by the numbers it had.
    pub(super) fn after(self, written: &Written, said: bool) -> Self {
        Self {
            unchanged: written.unchanged,
            renumbered: written.renumbered && !said,
            ..self
        }
    }

    /// Returns the identifiers it holds in the domains that give a person
    /// one.
    pub(super) fn single(&self) -> impl Iterator<Item = &IdentifierKey> {
        self.authoritative
            .iter()
            .chain(self.own.as_ref())
            .filter(|key| self.numbers.names_one(key))
    }
}

/// What the cross-referencing knows of the person a record's open link
/// names before it starts.
#[derive(Debug, Clone, Copy)]
pub(super) enum Current {
    /// The record's lock read it: the person, or none.
    Read(Option<PersonId>),
    /// Not read yet: the cross-referencing reads it.
    Unread,
}

/// What the cross-referencing did.
#[derive(Debug, Clone, Default, PartialEq)]
pub(super) struct Linked {
    /// The person the record is in afterwards.
    pub person: Option<PersonId>,
    /// The persons merged into it.
    pub merged: Vec<PersonId>,
    /// The person it was in before its Source corrected the number that put it there.
    pub left: Option<PersonId>,
    /// The pseudonyms made for one of the two then ([`corrected::settled`]).
    pub minted: Vec<Minted>,
    /// The candidates recorded or refreshed.
    pub candidates: Vec<CandidateId>,
    /// The pairs the probabilistic tier scored.
    pub scored: usize,
}

/// Another record the cross-referencing compares with.
#[derive(Debug, Clone)]
struct Other {
    /// The record.
    record: RecordId,
    /// What the read gave of its head.
    head: Head,
    /// The person its open link names.
    person: PersonId,
    /// Its current demographics.
    subject: Subject,
    /// Whether it holds a different identifier than the version in a domain
    /// that gives a person one.
    contradicts: bool,
    /// The authoritative identifiers of the version that it carries, in tier `0` alone.
    shares: Vec<IdentifierKey>,
    /// What the own identifiers of the two say, read of a record that shares an
    /// authoritative one.
    own: Own,
}

/// What the own identifiers of a version and of another record say of whose the two are.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Own {
    /// Nothing.
    Unsaid,
    /// The version carries another number of the domain the record is fed in.
    Another,
    /// The version carries that of the record.
    Theirs,
    /// The record carries that of the version.
    Mine,
}

impl Other {
    /// Returns whether one of the two carries the own identifier of the other.
    const fn names_own(&self) -> bool {
        matches!(self.own, Own::Theirs | Own::Mine)
    }

    /// Returns the hard conflicts between `me` and the record, in order.
    fn conflicts(&self, me: &Me<'_>) -> Vec<Conflict> {
        let mut found = conflict::conflicts(me.subject, &self.subject);
        if self.contradicts {
            found.insert(0, Conflict::AuthoritativeIdentifier);
        }
        found
    }

    /// Returns whether the name, the order of birth or a number says that `me` and the
    /// record are of one child of a birth and not of two ([`conflict::unnamed`]). The name of
    /// a young child does not where it may be of two ([`conflict::of_two_children`]).
    fn tells(&self, me: &Me<'_>) -> bool {
        self.names_own()
            || conflict::same_order(me.subject.births(), self.subject.births())
            || !(conflict::unnamed(me.subject, &self.subject)
                || (young(me.subject) && conflict::of_two_children(me.subject, &self.subject)))
    }

    /// Returns the conflicts the evidence of the pair names when it grades
    /// `grade`: every one of a pair that could link alone, and of any other
    /// the identifiers, the birth order and a gender that is not read alone, since
    /// its fields show the rest. A pair with none names a birth order one of the two leaves
    /// out, or that neither has a name of its own.
    fn named(&self, me: &Me<'_>, grade: Grade) -> Vec<Conflict> {
        let mut found = self.conflicts(me);
        if found.is_empty() {
            found.extend(conflict::births_between(me.subject, &self.subject));
        }
        if grade != Grade::Certain {
            found.retain(|conflict| {
                matches!(
                    conflict,
                    Conflict::AuthoritativeIdentifier
                        | Conflict::BirthOrder
                        | Conflict::BirthOrderUnsaid
                        | Conflict::GenderUnread
                        | Conflict::Unnamed
                )
            });
        }
        if me.holders.contains(&self.record) {
            found.insert(0, Conflict::NumberPassedOn);
        }
        found
    }
}

/// What a read of another record gave of its head, which a candidate for
/// the pair names.
#[derive(Debug, Clone, Copy)]
enum Head {
    /// The head version, read with the record.
    Read(i32),
    /// The transaction that wrote the version of the head's block row the
    /// blocking read scored, which reads no record (#1021): the candidates
    /// statement reads the head version, and writes the pair only while
    /// that row version stands.
    Unread(i64),
}

/// Runs both tiers over `me` for `feeder`, over the other records `read`
/// when the version's statement read them and over a read of its own
/// otherwise, recording each system action as `context`'s.
pub(super) async fn cross_reference(
    connection: &mut PgConnection,
    feeder: &Feeder,
    me: &Me<'_>,
    read: Option<Read>,
    context: &Context,
) -> Result<Linked, FeedError> {
    let current = match me.current {
        Current::Read(current) => current,
        Current::Unread => open_person(connection, me.record).await?,
    };
    let read = match read {
        Some(read) => read,
        None => candidates::read(connection, feeder, me, current).await?,
    };
    if let Some(person) = current
        && let Some(left) = corrected::left(connection, me, (person, &read), context).await?
    {
        let mut me = me.clone();
        (me.current, me.unchanged, me.renumbered) = (Current::Read(None), false, false);
        let read = candidates::read(connection, feeder, &me, None).await?;
        let linked = Box::pin(cross_reference(
            connection,
            feeder,
            &me,
            Some(read),
            context,
        ));
        let mut linked = linked.await?;
        linked.minted = corrected::settled(connection, (person, &left), &linked, context).await?;
        linked.left = Some(person);
        return Ok(linked);
    }
    let noted = counted::noted(connection, me, current, &read).await?;
    if noted.is_empty() {
        return weigh(connection, feeder, me, (current, read), context).await;
    }
    let numbers = me.numbers.with(noted);
    let mut me: Me<'_> = me.clone();
    me.authoritative.retain(|key| !numbers.is_shared(key));
    me.numbers = &numbers;
    let read = candidates::read(connection, feeder, &me, current).await?;
    weigh(connection, feeder, &me, (current, read), context).await
}

/// Runs both tiers over `me`, in the person `current`, and the other records
/// `read`.
async fn weigh(
    connection: &mut PgConnection,
    feeder: &Feeder,
    me: &Me<'_>,
    (current, mut read): (Option<PersonId>, Read),
    context: &Context,
) -> Result<Linked, FeedError> {
    candidates::contradict_now(connection, me, read.deterministic.iter_mut()).await?;
    let mut linked = Linked::default();
    let joined = join(
        connection,
        feeder,
        me,
        (current, &read.deterministic),
        context,
        &mut linked,
    )
    .await?;
    let survivor = probabilistic(
        connection,
        feeder,
        me,
        (&joined, &read.blocked),
        context,
        &mut linked,
    )
    .await?;
    linked.person = Some(survivor);
    Ok(linked)
}

/// The probabilistic tier: scores `me` against each record of `blocked`
/// outside the person `joined` names, the persons merged into it and the
/// records the deterministic tier recorded, records each pair graded
/// `possible` or better as a candidate, or with `auto_link` merges the
/// persons of a `certain` pair that may link alone, and returns the person
/// `me` is in.
///
/// Whether the two persons hold different identifiers is read with the
/// locks of the merge, over every record of both, so the comparison costs a
/// feed no statement.
///
/// Whether each person is a master identity is read once for every person
/// a graded pair names, and the candidates are written together, before
/// each merge and at the end, so a revision spends a statement on each
/// and not four on every graded pair. No pair is of two master identities
/// while the person `joined` names is none, whose locks the join holds, so
/// then nothing is read (#1016).
async fn probabilistic(
    connection: &mut PgConnection,
    feeder: &Feeder,
    me: &Me<'_>,
    (joined, blocked): (&Joined, &[Blocked]),
    context: &Context,
    linked: &mut Linked,
) -> Result<PersonId, FeedError> {
    let mut survivor = joined.person;
    // Whether the survivor is known to be no master identity; a merge moves
    // records into it, so after one it is read with each pair again.
    let mut plain = !joined.master;
    let mut merged_away: BTreeSet<PersonId> = BTreeSet::new();
    let mut pairs = graded(feeder, me, blocked, |row| {
        row.person != survivor
            && !linked.merged.contains(&row.person)
            && !joined.recorded.contains(&row.record)
    })?;
    let scored = pairs.iter_mut().filter_map(|(_, other)| other.as_mut());
    candidates::contradict_now(connection, me, scored).await?;
    let mut graded: Vec<PersonId> = pairs
        .iter()
        .filter(|(_, other)| other.is_some())
        .map(|(person, _)| *person)
        .collect();
    let mut masters: Option<BTreeMap<PersonId, bool>> = None;
    if !graded.is_empty() && !plain {
        graded.push(survivor);
        graded.sort_unstable();
        graded.dedup();
        masters = Some(
            by_survival(connection, &graded)
                .await?
                .into_iter()
                .collect(),
        );
    }
    let mut pending: Vec<(&Other, Scored)> = Vec::new();
    for (person, other) in &pairs {
        if *person == survivor || merged_away.contains(person) {
            continue;
        }
        linked.scored = linked.scored.saturating_add(1);
        let Some(other) = other else {
            continue;
        };
        let mut scored = score_pair(feeder, me, other);
        scored.evidence.blocking_key = other_key(feeder, me, other);
        let mut pair = [other.person, survivor];
        pair.sort_unstable();
        let both_masters = match &masters {
            _ if plain => false,
            Some(known) => pair
                .iter()
                .filter_map(|person| known.get(person))
                .all(|master| *master),
            None => by_survival(connection, &pair)
                .await?
                .iter()
                .all(|(_, master)| *master),
        };
        if both_masters {
            scored.evidence.conflicts = vec![Conflict::MasterIdentities];
            pending.push((other, scored));
            continue;
        }
        scored.evidence.conflicts = other.named(me, scored.grade);
        if feeder.auto_link && scored.evidence.conflicts.is_empty() && fits_two(me, other, &pairs) {
            scored.evidence.conflicts.push(Conflict::TwoNumbers);
        }
        if feeder.auto_link
            && scored.grade == Grade::Certain
            && scored.evidence.conflicts.is_empty()
            && !joined.apart.contains(person)
            && conflict::may_link_alone(me.subject, &other.subject)
        {
            linked
                .candidates
                .extend(candidates(connection, me, &pending, context).await?);
            pending.clear();
            let (older, younger) =
                match link_alone(connection, (me, other), &pair, &scored, context).await? {
                    Ok(joined) => joined,
                    Err(conflict) => {
                        scored.evidence.conflicts = vec![conflict];
                        pending.push((other, scored));
                        continue;
                    }
                };
            linked.merged.push(younger);
            merged_away.insert(younger);
            survivor = older;
            // A merge moves records between persons, so whether a person
            // holds a master record is read again for each pair after it.
            masters = None;
            plain = false;
            continue;
        }
        pending.push((other, scored));
    }
    linked
        .candidates
        .extend(candidates(connection, me, &pending, context).await?);
    Ok(survivor)
}

/// Merges the younger person of `pair` into the older on the score `scored` of
/// `me` and `other` with no steward, and returns the older and the younger, or merges nothing
/// and returns the conflict that forbids it: the two hold different identifiers
/// in a domain that gives a person one, a steward keeps them apart, or they may be two
/// children of one birth.
async fn link_alone(
    connection: &mut PgConnection,
    (me, other): (&Me<'_>, &Other),
    pair: &[PersonId; 2],
    scored: &Scored,
    context: &Context,
) -> Result<Result<(PersonId, PersonId), Conflict>, FeedError> {
    let ranked = lock_ranked(connection, pair, Some(me.numbers)).await?;
    let [older, younger] = ranked.as_slice() else {
        return Err(FeedError::Contention);
    };
    if older.held.contradicts(&younger.held) {
        return Ok(Err(Conflict::AuthoritativeIdentifier));
    }
    let kept = apart::kept(connection, pair).await?;
    if !kept.apart.is_empty() {
        return Ok(Err(Conflict::KeptApart));
    }
    let stated = (older.births.as_slice(), younger.births.as_slice());
    let found = conflict::unless_named(conflict::births(stated.0, stated.1), stated, || {
        conflict::named_alike(me.subject, &other.subject)
    });
    if let Some(conflict) = found {
        return Ok(Err(conflict));
    }
    let waits = kept.waits(older.person);
    if (waits || young(me.subject))
        && conflict::two_numbers(
            &older.every_number(me.numbers)?,
            &younger.every_number(me.numbers)?,
        )
    {
        return Ok(Err(Conflict::TwoNumbers));
    }
    let asked = (older.asked || younger.asked) && !other.names_own();
    if asked || !other.tells(me) || (waits && conflict::of_two_children(me.subject, &other.subject))
    {
        return Ok(Err(Conflict::Unnamed));
    }
    let (older, younger) = (older.person, younger.person);
    let recording = Recording {
        context,
        kind: "auto-link",
        names: Subjects::default(),
        reason: None,
    };
    merge_moving(
        connection,
        (younger, older),
        MergeKind::Probabilistic,
        recording,
        Moved::Scored(scored),
    )
    .await?;
    Ok(Ok((older, younger)))
}

/// Returns whether `subject` is a child so young that two numbers of one domain may be of
/// two children of one birth ([`conflict::two_numbers`]).
fn young(subject: &Subject) -> bool {
    subject
        .birth
        .is_some_and(|birth| birth.young_at(jiff::Timestamp::now()))
}

/// Returns whether `me` is a young child that could link alone to `other` and to another
/// record of `pairs` that holds another number of one domain, and carries no number of
/// `other` alone that says which of the two it is. One both hold may be their mother's.
fn fits_two(me: &Me<'_>, other: &Other, pairs: &[(PersonId, Option<Other>)]) -> bool {
    let numbers = &other.subject.local_identifiers;
    let shared = &me.subject.local_identifiers & numbers;
    young(me.subject)
        && pairs
            .iter()
            .filter_map(|(_, beside)| beside.as_ref())
            .any(|beside| {
                let theirs = &beside.subject.local_identifiers;
                shared.is_subset(theirs)
                    && conflict::may_link_alone(me.subject, &beside.subject)
                    && conflict::two_numbers(numbers, theirs)
            })
}

/// Grades `me` against each record of `blocked` that `kept` keeps, and
/// returns each record's person, with the record when the pair grades
/// `possible` or better.
///
/// A record graded `certainly-not` is read into a subject the next record
/// reuses, so its texts cost no allocation (#1078).
fn graded(
    feeder: &Feeder,
    me: &Me<'_>,
    blocked: &[Blocked],
    kept: impl Fn(&Blocked) -> bool,
) -> Result<Vec<(PersonId, Option<Other>)>, FeedError> {
    let mut subject = Subject::default();
    let mut pairs = Vec::with_capacity(blocked.len());
    for row in blocked.iter().filter(|row| kept(row)) {
        row.read_into(&mut subject, me)?;
        let graded = grade_pair(feeder, me, row.record, &subject) != Grade::CertainlyNot;
        let other = if graded {
            Some(row.other(std::mem::take(&mut subject), me)?)
        } else {
            None
        };
        pairs.push((row.person, other));
    }
    Ok(pairs)
}

/// Returns `persons` in the order they survive one another, each with
/// whether it is a master identity: a master identity first, then the one
/// created first, the smaller id breaking a tie. The id's format orders
/// nothing, since a Source may assign a master identity's id.
pub(super) async fn by_survival(
    connection: &mut PgConnection,
    persons: &[PersonId],
) -> Result<Vec<(PersonId, bool)>, FeedError> {
    let ids: Vec<Uuid> = persons.iter().map(|person| person.uuid()).collect();
    let rows: Vec<(Uuid, bool)> = sqlx::query_as(
        "SELECT p.id, EXISTS (
             SELECT 1 FROM pix.link l
             JOIN pix.source_record r ON r.id = l.record_id
             JOIN pix.identifier_domain d ON d.id = r.domain_id
             WHERE l.person_id = p.id AND upper_inf(l.valid) AND d.kind = 'master'
         ) AS master
         FROM pix.person p WHERE p.id = ANY($1)
         ORDER BY master DESC, p.created_at, p.id",
    )
    .bind(&ids)
    .fetch_all(&mut *connection)
    .await
    .map_err(store)?;
    Ok(rows
        .into_iter()
        .map(|(id, master)| (PersonId::from_uuid(id), master))
        .collect())
}

/// A person locked for the transaction, as [`lock_ranked`] reads it.
#[derive(Debug)]
pub(super) struct Ranked {
    /// The person.
    pub person: PersonId,
    /// Whether it is a master identity.
    pub master: bool,
    /// The identifiers it holds in the domains asked for, none when none
    /// were.
    pub held: Held,
    /// The packed keys `held` is read from, of every identifier it holds.
    keys: Option<Vec<u8>>,
    /// The demographics of each of its records, read with the identifiers.
    records: Vec<(RecordId, Subject)>,
    /// What its records state of a multiple birth.
    pub births: Vec<MultipleBirth>,
    /// Whether a question is open which of two children one of its records is about, `false` when
    /// no identifiers were asked for. Until it ends, nothing but an own number joins it (#1509).
    pub asked: bool,
}

impl Ranked {
    /// Returns every number it holds in any domain, one many persons hold by `numbers`
    /// left out.
    fn every_number(&self, numbers: &Numbers) -> Result<BTreeSet<IdentifierKey>, FeedError> {
        unpacked_keys(self.keys.as_deref())
            .filter(|key| !key.as_ref().is_ok_and(|key| numbers.is_shared(key)))
            .collect::<Result<_, _>>()
            .map_err(|error| FeedError::Store(StoreError::Seal(error)))
    }
}

/// A person as [`lock_ranked`] reads it: its id, whether it is a master identity,
/// whether it is active, its packed identifiers and the features of its records,
/// each behind the record's id and the two bytes of their version, and whether a
/// question is open about one ([`Ranked::asked`]).
type RankedRow = (
    Uuid,
    bool,
    bool,
    Option<Vec<u8>>,
    Option<Vec<Vec<u8>>>,
    bool,
);

/// Takes the advisory lock of each of `persons` in key order, refuses with
/// [`FeedError::Contention`] when one is gone or no longer active, and returns them
/// in the order [`by_survival`] gives, read in the statement that checks
/// them (#1016), each with the identifiers it holds that name one person by
/// `numbers`, when they are given.
pub(super) async fn lock_ranked(
    connection: &mut PgConnection,
    persons: &[PersonId],
    numbers: Option<&Numbers>,
) -> Result<Vec<Ranked>, FeedError> {
    write::advisory(
        connection,
        persons.iter().map(|p| write::person_key(*p)).collect(),
    )
    .await?;
    let ids: Vec<Uuid> = persons.iter().map(|person| person.uuid()).collect();
    let rows: Vec<RankedRow> = sqlx::query_as(concat!(
        "SELECT p.id, EXISTS (
             SELECT 1 FROM pix.link l
             JOIN pix.source_record r ON r.id = l.record_id
             JOIN pix.identifier_domain d ON d.id = r.domain_id
             WHERE l.person_id = p.id AND upper_inf(l.valid) AND d.kind = 'master'
         ) AS master, p.status = 'active', CASE WHEN $2 THEN ",
        held_keys!(),
        " END, CASE WHEN $2 THEN (
             SELECT array_agg(uuid_send(b.record_id)
                              || int2send(coalesce(b.features_version, 0::smallint)) || b.features)
             FROM pix.link l JOIN pix.record_block b ON b.record_id = l.record_id
             WHERE l.person_id = p.id AND upper_inf(l.valid)
               AND b.features IS NOT NULL
         ) END, $2 AND EXISTS (
             SELECT 1 FROM pix.link l
             WHERE l.person_id = p.id AND upper_inf(l.valid) AND (EXISTS (
                 SELECT 1 FROM pix.candidate c WHERE c.record_a = l.record_id AND ",
        open_unnamed!("c"),
        ") OR EXISTS (
                 SELECT 1 FROM pix.candidate c WHERE c.record_b = l.record_id AND ",
        open_unnamed!("c"),
        "))
         )
         FROM pix.person p WHERE p.id = ANY($1)
         ORDER BY master DESC, p.created_at, p.id"
    ))
    .bind(&ids)
    .bind(numbers.is_some())
    .fetch_all(&mut *connection)
    .await
    .map_err(store)?;
    if rows.len() < persons.len() || rows.iter().any(|(_, _, active, ..)| !active) {
        return Err(FeedError::Contention);
    }
    rows.into_iter()
        .map(|(id, master, _, keys, features, asked)| {
            let held = match numbers {
                Some(numbers) => Held::read(keys.as_deref(), numbers)?,
                None => Held::default(),
            };
            let records = features
                .unwrap_or_default()
                .iter()
                .map(|row| {
                    let (id, versioned) = row
                        .split_first_chunk::<16>()
                        .ok_or(FeaturesError::Malformed)?;
                    let subject = features::decode_versioned(versioned)?;
                    Ok((RecordId::from_uuid(Uuid::from_bytes(*id)), subject))
                })
                .collect::<Result<Vec<_>, FeaturesError>>()
                .map_err(StoreError::from)?;
            Ok(Ranked {
                person: PersonId::from_uuid(id),
                master,
                held,
                keys,
                births: records
                    .iter()
                    .flat_map(|(_, record)| record.births())
                    .copied()
                    .collect(),
                records,
                asked,
            })
        })
        .collect()
}

/// Takes the advisory lock of each of `persons` in key order and refuses
/// with [`FeedError::Contention`] when one is no longer active.
pub(super) async fn lock_persons(
    connection: &mut PgConnection,
    persons: &[PersonId],
) -> Result<(), FeedError> {
    write::advisory(
        connection,
        persons.iter().map(|p| write::person_key(*p)).collect(),
    )
    .await?;
    if all_active(connection, persons).await? {
        Ok(())
    } else {
        Err(FeedError::Contention)
    }
}

/// Grades `me` against the record `other` of demographics `subject` as
/// [`score_pair`] scores them, without the evidence.
fn grade_pair(feeder: &Feeder, me: &Me<'_>, other: RecordId, subject: &Subject) -> Grade {
    if me.record < other {
        feeder.scorer.grade_of(me.subject, subject)
    } else {
        feeder.scorer.grade_of(subject, me.subject)
    }
}

/// Scores `me` against `other`, in the candidate's order: the record with
/// the lower id is `a`.
fn score_pair(feeder: &Feeder, me: &Me<'_>, other: &Other) -> Scored {
    if me.record < other.record {
        feeder.scorer.score(me.subject, &other.subject, None)
    } else {
        feeder.scorer.score(&other.subject, me.subject, None)
    }
}

/// Returns the first blocking key, in the configured order, that `me` and
/// `other` share.
fn other_key(feeder: &Feeder, me: &Me<'_>, other: &Other) -> Option<BlockingKey> {
    feeder.blocking.iter().copied().find(|key| match key {
        BlockingKey::SharedIdentifier => !me
            .subject
            .local_identifiers
            .is_disjoint(&other.subject.local_identifiers),
        BlockingKey::BirthYearFamilyPhonetic => me
            .phonetic
            .as_ref()
            .zip(blocking::phonetic_key(&other.subject))
            .is_some_and(|(mine, theirs)| mine.shares(&theirs)),
        BlockingKey::PostalCodeBirthDate => me
            .postal
            .as_ref()
            .is_some_and(|mine| Some(mine) == blocking::postal_key(&other.subject).as_ref()),
    })
}

/// Returns the person `record`'s open link names.
pub(super) async fn open_person(
    connection: &mut PgConnection,
    record: RecordId,
) -> Result<Option<PersonId>, FeedError> {
    let person: Option<Uuid> = sqlx::query_scalar(
        "SELECT person_id FROM pix.link WHERE record_id = $1 AND upper_inf(valid)",
    )
    .bind(record.uuid())
    .fetch_optional(&mut *connection)
    .await
    .map_err(store)?;
    Ok(person.map(PersonId::from_uuid))
}

/// Returns whether every one of `persons` is still there and active.
async fn all_active(
    connection: &mut PgConnection,
    persons: &[PersonId],
) -> Result<bool, FeedError> {
    let ids: BTreeSet<Uuid> = persons.iter().map(|p| p.uuid()).collect();
    let ids: Vec<Uuid> = ids.into_iter().collect();
    let active: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM pix.person WHERE id = ANY($1) AND status = 'active'",
    )
    .bind(&ids)
    .fetch_one(&mut *connection)
    .await
    .map_err(store)?;
    Ok(usize::try_from(active).is_ok_and(|active| active == ids.len()))
}

/// Inserts a new person and returns it.
async fn new_person(connection: &mut PgConnection) -> Result<PersonId, FeedError> {
    let id: Uuid = sqlx::query_scalar("INSERT INTO pix.person DEFAULT VALUES RETURNING id")
        .fetch_one(&mut *connection)
        .await
        .map_err(store)?;
    Ok(PersonId::from_uuid(id))
}

/// Opens a link of `record` to `person` and records the system action.
pub(super) async fn open_link(
    connection: &mut PgConnection,
    record: RecordId,
    person: PersonId,
    kind: LinkKind,
    score: Option<f64>,
    context: &Context,
) -> Result<(), FeedError> {
    sqlx::query(
        "WITH block AS (UPDATE pix.record_block SET person_id = $2 WHERE record_id = $1)
         INSERT INTO pix.link (record_id, person_id, kind, score, valid, made_by)
         VALUES ($1, $2, $3, $4, tstzrange(clock_timestamp(), NULL), $5)",
    )
    .bind(record.uuid())
    .bind(person.uuid())
    .bind(kind.as_str())
    .bind(score)
    .bind(&context.actor)
    .execute(&mut *connection)
    .await
    .map_err(store)?;
    write::recorded(
        connection,
        "link",
        context,
        Subjects {
            person: Some(person),
            record: Some(record),
            ..Subjects::default()
        },
        None,
    )
    .await?;
    Ok(())
}

/// Closes `record`'s open link, ended by the action `action`, and returns
/// the person it named.
pub(super) async fn close_link(
    connection: &mut PgConnection,
    record: RecordId,
    action: Uuid,
) -> Result<Option<PersonId>, FeedError> {
    let person: Option<Uuid> = sqlx::query_scalar(
        "WITH block AS (UPDATE pix.record_block SET person_id = NULL WHERE record_id = $1)
         UPDATE pix.link SET valid = tstzrange(lower(valid), clock_timestamp()), ended_by_action = $2
         WHERE record_id = $1 AND upper_inf(valid)
         RETURNING person_id",
    )
    .bind(record.uuid())
    .bind(action)
    .fetch_optional(&mut *connection)
    .await
    .map_err(store)?;
    Ok(person.map(PersonId::from_uuid))
}

/// Wraps a driver error.
fn store(source: sqlx::Error) -> FeedError {
    FeedError::Store(source.into())
}

#[cfg(test)]
mod e2e;
