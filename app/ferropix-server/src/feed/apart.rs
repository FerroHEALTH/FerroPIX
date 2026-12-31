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

use sqlx::{PgConnection, Postgres, Transaction};
use uuid::Uuid;

use crate::feed::announce::{self, Change};
use crate::feed::belonging::{self, Held, Minted, Sides, Whose};
use crate::feed::merging::{self, Undo};
use crate::feed::steward::DecideError;
use crate::feed::write::{self, Subjects};
use crate::feed::{Context, FeedError, undone};
use crate::store::record::{PersonId, RecordId};
use crate::store::{Store, StoreError};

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

/// Returns the pairs among `persons` that a steward keeps apart, each once in
/// either order.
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
) -> Result<Vec<(PersonId, PersonId)>, FeedError> {
    let ids: Vec<Uuid> = persons.iter().map(|person| person.uuid()).collect();
    let pairs: Vec<(Uuid, Uuid)> = sqlx::query_as(concat!(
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
         SELECT a.head, b.head
         FROM pix.merge m
         JOIN within a ON a.id = m.survivor_id
         JOIN within b ON b.id = m.merged_id
         WHERE m.reverted_at IS NOT NULL AND a.head <> b.head
         UNION
         SELECT n.person, l.person_id
         FROM now n JOIN pix.link l ON l.record_id = n.id AND upper_inf(l.valid)
         WHERE n.replaced_by IS NULL AND l.person_id = ANY($1) AND l.person_id <> n.person"
    ))
    .bind(&ids)
    .fetch_all(&mut *connection)
    .await
    .map_err(StoreError::from)?;
    Ok(pairs
        .into_iter()
        .map(|(a, b)| (PersonId::from_uuid(a), PersonId::from_uuid(b)))
        .collect())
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
    /// Whose a pseudonym is that can be of either, the record's patient being the one who
    /// leaves.
    pub whose: Option<Whose>,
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
/// that merge. Else the pseudonym says who keeps the person: when every one was made for
/// the record taken out, the other records get the new person.
///
/// # Errors
///
/// Returns [`DecideError::NotFound`] when the person is unknown,
/// [`DecideError::Stale`] when it is no longer active, does not hold the record
/// or the record has another version, [`SeparateError::Alone`] and
/// [`SeparateError::Master`] for a record that cannot be taken out,
/// [`SeparateError::NotLatest`] when the merge that brought it is not the latest,
/// [`DecideError::WhosePseudonym`] when a pseudonym can be of either patient and `asked`
/// does not say whose, and [`DecideError::Feed`] when the store refuses a statement.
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
        };
        return Ok((transaction, separated));
    }
    let held = belonging::read(&mut transaction, asked.person, &[asked.record]).await?;
    if asked.whose.is_none() && belonging::in_doubt(&held) {
        return Err(DecideError::WhosePseudonym.into());
    }
    let person: Uuid = sqlx::query_scalar("INSERT INTO pix.person DEFAULT VALUES RETURNING id")
        .fetch_one(&mut *transaction)
        .await?;
    let person = PersonId::from_uuid(person);
    let stays = keeps(&mut transaction, asked, &held, &others).await?;
    let moved: Vec<RecordId> = if stays {
        others.iter().map(|other| other.record).collect()
    } else {
        vec![asked.record]
    };
    let mut action = Uuid::nil();
    for record in moved {
        let subjects = Subjects {
            person: Some(asked.person),
            second_person: Some(person),
            record: Some(record),
            ..Subjects::default()
        };
        let reason = Some(asked.reason.as_str());
        action = write::recorded(&mut transaction, SEPARATE, context, subjects, reason).await?;
        undone::close(&mut transaction, record, asked.person, action)
            .await
            .map_err(DecideError::Feed)?;
        undone::reopen(&mut transaction, record, person, context)
            .await
            .map_err(DecideError::Feed)?;
    }
    let (sides, got) = if stays {
        let sides = Sides {
            staying: person,
            leaving: asked.person,
        };
        (sides, asked.person)
    } else {
        let sides = Sides {
            staying: asked.person,
            leaving: person,
        };
        (sides, person)
    };
    let said = asked.whose.unwrap_or(Whose::Unknown);
    let minted = belonging::settle(&mut transaction, &held, sides, said).await?;
    let changes = [Change::Updated(asked.person), Change::Updated(person)];
    announce::announce(&mut transaction, store, &changes)
        .await
        .map_err(DecideError::Feed)?;
    let separated = Separated {
        action,
        person: got,
        persons: [asked.person, person],
        minted,
    };
    Ok((transaction, separated))
}

/// Another record of the person a record is taken out of.
#[derive(Debug, Clone, Copy)]
struct Other {
    /// The record.
    record: RecordId,
    /// Whether it is a master identity's own.
    master: bool,
}

/// Returns the other records of the person `asked` names, or why the record cannot be taken
/// out of it.
async fn others(
    connection: &mut PgConnection,
    asked: &Separation,
) -> Result<Vec<Other>, SeparateError> {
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
            .map(|(record, _, master)| Other {
                record: RecordId::from_uuid(record),
                master,
            })
            .collect()),
    }
}

/// Returns the undo that takes the record of `asked` out, with the person it brings back:
/// that of a merge which stands and has this record alone on one side.
async fn brought(
    connection: &mut PgConnection,
    asked: &Separation,
    others: &[Other],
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
            && others.iter().all(|other| back(other.record));
        if !moved_back || !(alone || rest) {
            continue;
        }
        if latest != Some(merge) {
            return Err(SeparateError::NotLatest);
        }
        let whose = asked
            .whose
            .map(|whose| if alone { whose } else { whose.turned() });
        let undo = Undo {
            merge,
            read: String::new(),
            reason: asked.reason.clone(),
            whose,
        };
        return Ok(Some((undo, PersonId::from_uuid(merged))));
    }
    Ok(None)
}

/// Returns whether the record taken out keeps the person, and the `others` get the new one:
/// every pseudonym of `held` was made for that record, and nothing else ties the person.
async fn keeps(
    connection: &mut PgConnection,
    asked: &Separation,
    held: &[Held],
    others: &[Other],
) -> Result<bool, SeparateError> {
    let whole = !held.is_empty()
        && held
            .iter()
            .all(|one| one.holder == asked.person.uuid() && one.whose() == Some(Whose::Leaving));
    if !whole || others.iter().any(|other| other.master) {
        return Ok(false);
    }
    let merged: bool =
        sqlx::query_scalar("SELECT EXISTS (SELECT 1 FROM pix.person WHERE merged_into = $1)")
            .bind(asked.person.uuid())
            .fetch_one(&mut *connection)
            .await?;
    Ok(!merged)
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
