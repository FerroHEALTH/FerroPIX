// SPDX-FileCopyrightText: Cadasto B.V.
// SPDX-License-Identifier: BUSL-1.1

//! What a steward keeps apart: a record taken out of a person, and the pairs
//! of persons no message joins again (`docs/architecture.md` §5.1).
//!
//! A steward takes persons apart in three ways: they undo a merge, they call
//! a pair two patients, or they take one record out of a person. Each says that
//! two patients are not one, which the matching cannot see when a number, a name
//! and a birth date agree. So neither tier joins such a pair again. A steward's
//! own link and a Source's own merge still do. PIXm 3.1.0 §2:3.104.4.1.3 leaves
//! the cross-referencing to the Manager, and PMIR 1.6.0 §2:3.93.4.1.3 the undo
//! to local policy: the rules are our own design.

use std::collections::BTreeSet;

use sqlx::{PgConnection, Postgres, Transaction};
use uuid::Uuid;

use crate::feed::announce::{self, Change};
use crate::feed::belonging::{self, Minted, Sides};
use crate::feed::merging::{self, Undo};
use crate::feed::steward::DecideError;
use crate::feed::write::{self, Subjects};
use crate::feed::{Context, FeedError, undone};
use crate::matching::conflict::Conflict;
use crate::store::record::{PersonId, RecordId};
use crate::store::{Store, StoreError, evidence};

/// The kind of the steward action that takes a record out of a person.
///
/// Its row names the person, the person the record got, and the record, which
/// is what the feed reads before it joins two persons.
pub const SEPARATE: &str = "separate";

/// The persons merged into each of `$1`, itself included.
///
/// A person kept apart from one that was merged since is kept apart from the
/// survivor.
macro_rules! within {
    () => {
        "WITH RECURSIVE within (head, id) AS (
             SELECT p, p FROM unnest($1::uuid[]) AS p
             UNION
             SELECT w.head, m.id FROM within w JOIN pix.person m ON m.merged_into = w.id
         )"
    };
}

/// The common table `held (person, id)` of a recursive `WITH`: the records of each of the
/// persons `$1`.
///
/// One its Source replaced has no open link, and is with the record that replaced it
/// until the merge is undone (#1385).
macro_rules! held_records {
    () => {
        "held (person, id) AS (
             SELECT l.person_id, l.record_id FROM pix.link l
             WHERE l.person_id = ANY($1) AND upper_inf(l.valid)
             UNION
             SELECT h.person, r.id FROM held h
             JOIN pix.merge_effect e ON e.replaced_by = h.id
             JOIN pix.source_record r ON r.id = e.record_id AND r.replaced_by = h.id
         )"
    };
}

pub(crate) use {held_records, within};

/// The pairs among persons that nothing but a steward or a Source brings together.
#[derive(Debug, Default)]
pub(super) struct Pairs {
    /// Those a steward keeps apart, each once in either order.
    pub apart: Vec<(PersonId, PersonId)>,
    /// Those that wait because they may be two children of one birth.
    waiting: Vec<(PersonId, PersonId)>,
    /// Those with an open question whether they are one of two children whom no name tells apart.
    asked: BTreeSet<PersonId>,
}

impl Pairs {
    /// Returns whether a person of `one` waits with one of `other`.
    pub(super) fn wait(&self, one: &BTreeSet<PersonId>, other: &BTreeSet<PersonId>) -> bool {
        self.waiting.iter().any(|(a, b)| {
            (one.contains(a) && other.contains(b)) || (one.contains(b) && other.contains(a))
        })
    }

    /// Takes each of `others` to wait with every one of `persons` who waits with any other: who
    /// waits as a child does so beside a third child as well.
    pub(super) fn wait_beside(
        &mut self,
        persons: &BTreeSet<PersonId>,
        others: &BTreeSet<PersonId>,
    ) {
        let waiting = persons.iter().filter(|person| self.waits(**person));
        let beside = waiting.flat_map(|one| others.iter().map(|other| (*one, *other)));
        let pairs: Vec<_> = beside.filter(|(one, other)| one != other).collect();
        self.waiting.extend(pairs);
    }

    /// Returns whether a steward is still asked which child `person` is. Nothing joins them to
    /// anybody by itself until the steward answers, whatever a message brings (#1509).
    pub(super) fn is_asked(&self, person: PersonId) -> bool {
        self.asked.contains(&person)
    }

    /// Returns whether `person` waits with any other.
    pub(super) fn waits(&self, person: PersonId) -> bool {
        let of = |(a, b): &(PersonId, PersonId)| *a == person || *b == person;
        self.waiting.iter().any(of)
    }
}

/// Returns the pairs among `persons` that a steward keeps apart, and those that wait since they
/// may be two children: a birthday does not say that they are one (#1421).
///
/// It says as well of whom a steward is still asked, also when the other one is not in `persons`.
///
/// A decision names records. One its Source merged since has no open link, so the
/// decision holds for the record that replaced it, until the merge is undone.
///
/// # Errors
///
/// Returns [`FeedError::Store`] when the statement fails.
pub(super) async fn kept(
    connection: &mut PgConnection,
    persons: &[PersonId],
) -> Result<Pairs, FeedError> {
    let ids: Vec<Uuid> = persons.iter().map(|person| person.uuid()).collect();
    let rows: Vec<(Uuid, Option<Uuid>, Option<Vec<u8>>)> = sqlx::query_as(concat!(
        within!(),
        ", ",
        held_records!(),
        ", decided (person, record) AS (
             SELECT a.head, s.record_id
             FROM pix.steward_action s JOIN within a ON a.id = s.person_id
             WHERE s.kind = 'separate'
             UNION
             SELECT h.person, c.record_b FROM held h
             JOIN pix.candidate c ON c.record_a = h.id AND c.status = 'not-a-match'
             UNION
             SELECT h.person, c.record_a FROM held h
             JOIN pix.candidate c ON c.record_b = h.id AND c.status = 'not-a-match'
         ), now (person, id, replaced_by) AS (
             SELECT d.person, r.id, r.replaced_by
             FROM decided d JOIN pix.source_record r ON r.id = d.record
             UNION
             SELECT n.person, r.id, r.replaced_by
             FROM now n JOIN pix.source_record r ON r.id = n.replaced_by
         )
         SELECT a.head, b.head, NULL::bytea
         FROM pix.merge m
         JOIN within a ON a.id = m.survivor_id
         JOIN within b ON b.id = m.merged_id
         WHERE m.reverted_at IS NOT NULL AND a.head <> b.head
         UNION
         SELECT n.person, l.person_id, NULL::bytea
         FROM now n JOIN pix.link l ON l.record_id = n.id AND upper_inf(l.valid)
         WHERE n.replaced_by IS NULL AND l.person_id = ANY($1) AND l.person_id <> n.person
         UNION ALL
         SELECT a.person, b.person, c.evidence FROM held a
         JOIN pix.candidate c ON c.record_a = a.id AND c.status IN ('open', 'deferred')
         LEFT JOIN held b ON b.id = c.record_b
         WHERE a.person IS DISTINCT FROM b.person
         UNION ALL
         SELECT b.person, NULL::uuid, c.evidence FROM held b
         JOIN pix.candidate c ON c.record_b = b.id AND c.status IN ('open', 'deferred')
         WHERE NOT EXISTS (SELECT 1 FROM held a WHERE a.id = c.record_a)"
    ))
    .bind(&ids)
    .fetch_all(&mut *connection)
    .await
    .map_err(StoreError::from)?;
    let mut pairs = Pairs::default();
    for (a, b, evidence) in rows {
        let (one, other) = (PersonId::from_uuid(a), b.map(PersonId::from_uuid));
        let Some(evidence) = evidence else {
            pairs.apart.extend(other.map(|other| (one, other)));
            continue;
        };
        let found = evidence::unpack(&evidence).map_err(|_unread| FeedError::Evidence)?;
        let children = |one: &Conflict| matches!(one, Conflict::Unnamed | Conflict::TwoNumbers);
        if found.conflicts.contains(&Conflict::Unnamed) {
            pairs.asked.extend(other.into_iter().chain([one]));
        }
        if found.conflicts.iter().any(children) {
            pairs.waiting.extend(other.map(|other| (one, other)));
        }
    }
    Ok(pairs)
}

/// A record to take out of a person, as a steward asked for it.
#[derive(Debug, Clone)]
pub struct Separation {
    /// The person the record is in.
    pub person: PersonId,
    /// The record.
    pub record: RecordId,
    /// The record's version as the steward read it.
    pub version: i32,
    /// Why.
    pub reason: String,
}

/// What a separation changed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Separated {
    /// The steward action that records it.
    pub action: Uuid,
    /// The person the record is in.
    pub person: PersonId,
    /// Both persons, the one the record was taken out of first.
    pub persons: [PersonId; 2],
    /// The pseudonyms made for a person who had none left.
    pub minted: Vec<Minted>,
    /// The open questions about whose their pseudonyms are.
    pub questions: Vec<Uuid>,
}

/// Why a record was not taken out of a person.
#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum SeparateError {
    /// The person holds no other record, so there is nothing to keep apart.
    #[error("the person holds no other record")]
    Alone,
    /// The record is the master identity's own, which only its Source moves
    /// (PMIR 1.6.0 §2:3.93.4.1.3).
    #[error("the record is the master identity's own")]
    Master,
    /// A later merge has to be undone before the one that brought the record.
    #[error("a later merge has to be undone first")]
    NotLatest,
    /// The record or the person moved, or is unknown.
    #[error(transparent)]
    Decide(#[from] DecideError),
}

impl From<sqlx::Error> for SeparateError {
    fn from(source: sqlx::Error) -> Self {
        Self::Decide(source.into())
    }
}

impl From<StoreError> for SeparateError {
    fn from(source: StoreError) -> Self {
        Self::Decide(source.into())
    }
}

/// Takes the record `asked` names out of its person, as `context`'s actor, and returns the
/// transaction open so the caller writes the audit record before it commits.
///
/// A record that is all one side of the latest merge brought is taken out by the undo of
/// that merge. Else the record gets a new person.
/// Either way a current pseudonym stays, and a steward is asked whose it is ([`belonging`]).
///
/// # Errors
///
/// Returns [`DecideError::NotFound`] when the person is unknown,
/// [`DecideError::Stale`] when it is no longer active, does not hold the record
/// or the record has another version, [`SeparateError::Alone`] and
/// [`SeparateError::Master`] for a record that cannot be taken out,
/// [`SeparateError::NotLatest`] when the merge that brought it is not the latest,
/// and [`DecideError::Feed`] when the store refuses a statement.
pub async fn separate(
    store: &Store,
    asked: &Separation,
    context: &Context,
) -> Result<(Transaction<'static, Postgres>, Separated), SeparateError> {
    let mut transaction = store.pool().begin().await?;
    merging::hold(&mut transaction, &[asked.person], vec![asked.record.uuid()]).await?;
    let others = others(&mut transaction, asked).await?;
    if let Some((undo, merged)) = brought(&mut transaction, asked, &others).await? {
        merging::hold(&mut transaction, &[merged], Vec::new()).await?;
        let sides = (asked.person, Some(merged));
        let change = merging::undo(&mut transaction, store, &undo, sides, context).await?;
        let person = in_person(&mut transaction, asked.record).await?;
        let separated = Separated {
            action: change.action,
            person,
            persons: [asked.person, merged],
            minted: change.minted,
            questions: change.questions,
        };
        return Ok((transaction, separated));
    }
    let held = belonging::read(&mut transaction, asked.person, &[asked.record], None).await?;
    let person: Uuid = sqlx::query_scalar("INSERT INTO pix.person DEFAULT VALUES RETURNING id")
        .fetch_one(&mut *transaction)
        .await?;
    let person = PersonId::from_uuid(person);
    let subjects = Subjects {
        person: Some(asked.person),
        second_person: Some(person),
        record: Some(asked.record),
        ..Subjects::default()
    };
    let reason = Some(asked.reason.as_str());
    let action = write::recorded(&mut transaction, SEPARATE, context, subjects, reason).await?;
    undone::close(&mut transaction, asked.record, asked.person, action)
        .await
        .map_err(DecideError::Feed)?;
    undone::reopen(&mut transaction, asked.record, person, context)
        .await
        .map_err(DecideError::Feed)?;
    let sides = Sides {
        staying: asked.person,
        leaving: person,
    };
    let minted = belonging::settle(&mut transaction, &held, sides, &[asked.record]).await?;
    let questions = belonging::asked(&mut transaction, &held).await?;
    let changes = [Change::Updated(asked.person), Change::Updated(person)];
    announce::announce(&mut transaction, store, &changes)
        .await
        .map_err(DecideError::Feed)?;
    let separated = Separated {
        action,
        person,
        persons: [asked.person, person],
        minted,
        questions,
    };
    Ok((transaction, separated))
}

/// Returns the other records of the person `asked` names, or why the record cannot be taken
/// out of it.
async fn others(
    connection: &mut PgConnection,
    asked: &Separation,
) -> Result<Vec<RecordId>, SeparateError> {
    let status: Option<String> = sqlx::query_scalar("SELECT status FROM pix.person WHERE id = $1")
        .bind(asked.person.uuid())
        .fetch_optional(&mut *connection)
        .await?;
    match status.as_deref() {
        None => return Err(DecideError::NotFound.into()),
        Some("active") => {}
        Some(_) => return Err(DecideError::Stale.into()),
    }
    let records: Vec<(Uuid, i32, bool)> = sqlx::query_as(
        "SELECT r.id, r.head_version, d.kind = 'master'
         FROM pix.link l
         JOIN pix.source_record r ON r.id = l.record_id
         JOIN pix.identifier_domain d ON d.id = r.domain_id
         WHERE l.person_id = $1 AND upper_inf(l.valid)
         ORDER BY r.id",
    )
    .bind(asked.person.uuid())
    .fetch_all(&mut *connection)
    .await?;
    let (own, others): (Vec<_>, Vec<_>) = records
        .into_iter()
        .partition(|(record, _, _)| *record == asked.record.uuid());
    match own.first() {
        Some((_, version, _)) if *version != asked.version => Err(DecideError::Stale.into()),
        None => Err(DecideError::Stale.into()),
        Some((_, _, true)) => Err(SeparateError::Master),
        Some(_) if others.is_empty() => Err(SeparateError::Alone),
        Some(_) => Ok(others
            .into_iter()
            .map(|(record, _, _)| RecordId::from_uuid(record))
            .collect()),
    }
}

/// Returns the undo that takes the record of `asked` out, with the person it brings back:
/// that of a merge which stands and has this record alone on one side.
async fn brought(
    connection: &mut PgConnection,
    asked: &Separation,
    others: &[RecordId],
) -> Result<Option<(Undo, PersonId)>, SeparateError> {
    let merges: Vec<(Uuid, Uuid)> = sqlx::query_as(
        "SELECT id, merged_id FROM pix.merge
         WHERE survivor_id = $1 AND merged_id IS NOT NULL AND reverted_at IS NULL
         ORDER BY made_at DESC, id DESC",
    )
    .bind(asked.person.uuid())
    .fetch_all(&mut *connection)
    .await?;
    let latest = merging::latest(&mut *connection, asked.person).await?;
    for (merge, merged) in merges {
        let effects = undone::returning(&mut *connection, merge).await?;
        let moved_back = effects
            .iter()
            .all(|effect| effect.moved_to().map(PersonId::uuid) == Some(merged));
        let back = |record: RecordId| effects.iter().any(|effect| effect.record() == record);
        let alone = effects.len() == 1 && back(asked.record);
        let rest = !back(asked.record)
            && effects.len() == others.len()
            && others.iter().all(|other| back(*other));
        if !moved_back || !(alone || rest) {
            continue;
        }
        if latest != Some(merge) {
            return Err(SeparateError::NotLatest);
        }
        let undo = Undo {
            merge,
            read: String::new(),
            reason: asked.reason.clone(),
        };
        return Ok(Some((undo, PersonId::from_uuid(merged))));
    }
    Ok(None)
}

/// Returns the person the open link of `record` names.
async fn in_person(
    connection: &mut PgConnection,
    record: RecordId,
) -> Result<PersonId, sqlx::Error> {
    sqlx::query_scalar("SELECT person_id FROM pix.link WHERE record_id = $1 AND upper_inf(valid)")
        .bind(record.uuid())
        .fetch_one(&mut *connection)
        .await
        .map(PersonId::from_uuid)
}
