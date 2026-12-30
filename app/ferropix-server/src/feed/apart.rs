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
}

/// What a separation changed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Separated {
    /// The steward action that records it.
    pub action: Uuid,
    /// The person the record got.
    pub person: PersonId,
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

/// Takes the record `asked` names out of its person into a new one, as
/// `context`'s actor, and returns the transaction open so the caller writes the
/// audit record before it commits.
///
/// The pseudonyms stay with the person the record leaves, since each names that
/// person to its consumer.
///
/// # Errors
///
/// Returns [`DecideError::NotFound`] when the person is unknown,
/// [`DecideError::Stale`] when it is no longer active, does not hold the record
/// or the record has another version, [`SeparateError::Alone`] and
/// [`SeparateError::Master`] for a record that cannot be taken out, and
/// [`DecideError::Feed`] when the store refuses a statement.
pub async fn separate(
    store: &Store,
    asked: &Separation,
    context: &Context,
) -> Result<(Transaction<'static, Postgres>, Separated), SeparateError> {
    let mut transaction = store.pool().begin().await?;
    write::hold_records(&mut transaction, &[asked.record.uuid()]).await?;
    write::advisory(&mut transaction, vec![write::person_key(asked.person)]).await?;
    let status: Option<String> = sqlx::query_scalar("SELECT status FROM pix.person WHERE id = $1")
        .bind(asked.person.uuid())
        .fetch_optional(&mut *transaction)
        .await?;
    match status.as_deref() {
        None => return Err(DecideError::NotFound.into()),
        Some("active") => {}
        Some(_) => return Err(DecideError::Stale.into()),
    }
    let held: Option<(i32, bool, i64)> = sqlx::query_as(
        "SELECT r.head_version, d.kind = 'master',
                (SELECT count(*) FROM pix.link o
                 WHERE o.person_id = l.person_id AND upper_inf(o.valid))
         FROM pix.link l
         JOIN pix.source_record r ON r.id = l.record_id
         JOIN pix.identifier_domain d ON d.id = r.domain_id
         WHERE l.record_id = $1 AND l.person_id = $2 AND upper_inf(l.valid)",
    )
    .bind(asked.record.uuid())
    .bind(asked.person.uuid())
    .fetch_optional(&mut *transaction)
    .await?;
    match held {
        Some((version, _, _)) if version != asked.version => return Err(DecideError::Stale.into()),
        None => return Err(DecideError::Stale.into()),
        Some((_, true, _)) => return Err(SeparateError::Master),
        Some((_, _, records)) if records < 2 => return Err(SeparateError::Alone),
        Some(_) => {}
    }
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
    let changes = [Change::Updated(asked.person), Change::Updated(person)];
    announce::announce(&mut transaction, store, &changes)
        .await
        .map_err(DecideError::Feed)?;
    Ok((transaction, Separated { action, person }))
}
