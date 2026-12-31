// SPDX-FileCopyrightText: Cadasto B.V.
// SPDX-License-Identifier: BUSL-1.1

//! A steward's merge of two persons and its revert, each in one transaction
//! (`docs/architecture.md` §4.3).
//!
//! The records of both persons are locked, then both persons, and the change
//! is refused as stale when a person is no longer in the state the steward
//! read. The state is named by [`version`], which holds the person's id, so
//! the version of one person never stands for another.
//!
//! A merge moves every open link of the merged person onto the
//! survivor with a `merge_effect` row; a revert gives those records back
//! ([`crate::feed::undone`]) and is allowed only for the latest unreverted
//! merge the survivor is in, so reverts unwind in order. PMIR 1.6.0
//! §2:3.93.4.1.3 admits a local unmerge policy: a steward may unmerge here
//! and a Source may not through the feed. The rest is our own design.

use sqlx::{PgConnection, Postgres, Transaction};
use uuid::Uuid;

use crate::feed::belonging::{self, Minted, Sides, Whose};
use crate::feed::link::merge::Recording;
use crate::feed::link::{self, MergeKind};
use crate::feed::steward::{DecideError, refuse_contradicting};
use crate::feed::write::{self, Subjects};
use crate::feed::{Context, FeedError, announce, gained, placed, undone};
use crate::store::pseudonym::withdrawn;
use crate::store::record::{PersonId, RecordId};
use crate::store::{Store, StoreError};

/// A merge as the steward asked for it.
#[derive(Debug, Clone)]
pub struct MergeRequest {
    /// The person that survives.
    pub survivor: PersonId,
    /// The survivor's version as the steward read it.
    pub survivor_version: String,
    /// The person merged into it.
    pub merged: PersonId,
    /// The merged person's version as the steward read it.
    pub merged_version: String,
    /// Why.
    pub reason: String,
}

/// The undo of a merge as the steward asked for it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Undo {
    /// The merge.
    pub merge: Uuid,
    /// The survivor's version as the steward read it.
    pub read: String,
    /// Why.
    pub reason: String,
    /// Whose a pseudonym is that was made while the merge stood, as the steward says.
    pub whose: Option<Whose>,
}

/// What a merge or a revert changed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Change {
    /// The merge made or reverted.
    pub merge: Uuid,
    /// The steward action that records it.
    pub action: Uuid,
    /// The surviving person.
    pub survivor: PersonId,
    /// The person merged, or reactivated; `None` for the revert of a merge
    /// that joined no two persons.
    pub merged: Option<PersonId>,
    /// How many records moved.
    pub moved: u64,
    /// How many records a revert removed, known from the merge message alone.
    pub removed: u64,
    /// The pseudonyms a revert made for a person who had none left.
    pub minted: Vec<Minted>,
}

/// Why a revert was not made, beyond a decision's reasons.
#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum RevertError {
    /// A later merge of the survivor, into it or into another person, has to
    /// be reverted first.
    #[error("a later merge of the survivor has to be reverted first")]
    NotLatest {
        /// That later merge.
        latest: Uuid,
    },
    /// The merge is not known, was reverted, or a person moved.
    #[error(transparent)]
    Decide(#[from] DecideError),
}

impl From<sqlx::Error> for RevertError {
    fn from(source: sqlx::Error) -> Self {
        Self::Decide(source.into())
    }
}

/// Returns the version of `person`, or `None` for an unknown person.
///
/// The version is a digest of what the person is: its id and status, and
/// each open link with its record's head version and state. Two persons never
/// share one, and every link opened or closed and every version fed to a
/// record changes it. A merge and a revert compare it with what the steward
/// read.
///
/// # Errors
///
/// Returns [`FeedError::Store`] when the statement fails.
pub async fn version(
    connection: &mut PgConnection,
    person: PersonId,
) -> Result<Option<String>, FeedError> {
    // NOTE: no specification governs this: our own design; a time cannot be the version, since
    // one transaction gives two persons the same and a slower one commits an earlier time.
    sqlx::query_scalar(
        "SELECT encode(sha256(convert_to(concat_ws('|', p.id, p.status, p.merged_into,
                    (SELECT string_agg(concat_ws(':', l.id, r.id, r.head_version, r.active,
                                                 r.removed_at IS NOT NULL), ',' ORDER BY l.id)
                     FROM pix.link l JOIN pix.source_record r ON r.id = l.record_id
                     WHERE l.person_id = p.id AND upper_inf(l.valid))
                ), 'UTF8')), 'hex')
         FROM pix.person p WHERE p.id = $1",
    )
    .bind(person.uuid())
    .fetch_optional(&mut *connection)
    .await
    .map_err(|error| FeedError::Store(error.into()))
}

/// Locks the records of `persons` and the records `taken` by a merge, then
/// the persons, for the transaction.
///
/// A feed that revises a record already linked locks the record and no
/// person, so the persons' locks alone would let its version commit between
/// the check of the persons and the commit of their merge. The records come
/// first, the order a feed locks in (`docs/architecture.md` §4.3); a record
/// linked after they were locked changes the person's [`version`].
pub(super) async fn hold(
    connection: &mut PgConnection,
    persons: &[PersonId],
    taken: Vec<Uuid>,
) -> Result<(), StoreError> {
    let ids: Vec<Uuid> = persons.iter().map(|person| person.uuid()).collect();
    let mut records: Vec<Uuid> = sqlx::query_scalar(
        "SELECT record_id FROM pix.link WHERE person_id = ANY($1) AND upper_inf(valid)",
    )
    .bind(&ids)
    .fetch_all(&mut *connection)
    .await?;
    records.extend(taken);
    write::hold_records(connection, &records).await?;
    let keys = persons.iter().map(|person| write::person_key(*person));
    write::advisory(connection, keys.collect()).await
}

/// Merges as `request` asks, as `context`'s actor, and returns the
/// transaction open so the caller writes the audit record before it
/// commits.
///
/// # Errors
///
/// Returns [`DecideError::NotFound`] when either person is unknown,
/// [`DecideError::Stale`] when either is no longer active or its version
/// moved, [`DecideError::IdentifierConflict`] when they hold different
/// identifiers in a domain that gives a person one, and
/// [`DecideError::Feed`] when the store refuses a statement.
pub async fn merge(
    store: &Store,
    request: &MergeRequest,
    context: &Context,
) -> Result<(Transaction<'static, Postgres>, Change), DecideError> {
    let mut transaction = store.pool().begin().await?;
    let persons = [request.survivor, request.merged];
    hold(&mut transaction, &persons, Vec::new()).await?;
    for (person, read) in [
        (request.survivor, &request.survivor_version),
        (request.merged, &request.merged_version),
    ] {
        let status = status(&mut transaction, person).await?;
        let Some((status, _merged_into)) = status else {
            return Err(DecideError::NotFound);
        };
        let current = version(&mut transaction, person).await?;
        if status != "active" || current.as_ref() != Some(read) {
            return Err(DecideError::Stale);
        }
    }
    refuse_contradicting(&mut transaction, request.survivor, request.merged).await?;
    let recording = Recording {
        context,
        kind: "merge",
        names: Subjects::default(),
        reason: Some(request.reason.as_str()),
    };
    let made = link::merge::merge_recorded(
        &mut transaction,
        request.merged,
        request.survivor,
        MergeKind::Steward,
        recording,
    )
    .await
    .map_err(|error| match error {
        FeedError::Contention => DecideError::Stale,
        other => DecideError::Feed(other),
    })?;
    let moved = effects(&mut transaction, made.merge).await?;
    let changes = [
        announce::Change::Merged(request.merged),
        announce::Change::Updated(request.survivor),
    ];
    announce::announce(&mut transaction, store, &changes).await?;
    Ok((
        transaction,
        Change {
            merge: made.merge,
            action: made.action,
            survivor: request.survivor,
            merged: Some(request.merged),
            moved,
            removed: 0,
            minted: Vec::new(),
        },
    ))
}

/// Reverts a merge as `asked`, as `context`'s actor, and returns the transaction
/// open so the caller writes the audit record before it commits.
///
/// # Errors
///
/// Returns [`RevertError::NotLatest`] when a later merge of the survivor,
/// into it or into another person, is unreverted,
/// [`DecideError::NotFound`] for an unknown merge,
/// [`DecideError::Stale`] when the merge was reverted, a person moved or a
/// moved record's link changed since, [`DecideError::WhosePseudonym`] when a pseudonym
/// can be of either and `asked` does not say whose, and [`DecideError::Feed`] when the
/// store refuses a statement.
pub async fn revert(
    store: &Store,
    asked: &Undo,
    context: &Context,
) -> Result<(Transaction<'static, Postgres>, Change), RevertError> {
    let merge = asked.merge;
    let mut transaction = store.pool().begin().await?;
    let row: Option<(Uuid, Option<Uuid>, bool)> = sqlx::query_as(
        "SELECT survivor_id, merged_id, reverted_at IS NOT NULL FROM pix.merge WHERE id = $1 FOR UPDATE",
    )
    .bind(merge)
    .fetch_optional(&mut *transaction)
    .await?;
    let Some((survivor, merged, reverted)) = row else {
        return Err(DecideError::NotFound.into());
    };
    if reverted {
        return Err(DecideError::Stale.into());
    }
    let survivor = PersonId::from_uuid(survivor);
    let merged = merged.map(PersonId::from_uuid);
    let persons: Vec<PersonId> = std::iter::once(survivor).chain(merged).collect();
    let mut taken = undone::taken(&mut transaction, merge).await?;
    let holders = gained::holders(&mut transaction, merge).await?;
    taken.extend(holders.into_iter().map(|(record, _, _)| record));
    hold(&mut transaction, &persons, taken)
        .await
        .map_err(DecideError::from)?;
    if let Some(latest) = latest(&mut transaction, survivor).await?
        && latest != merge
    {
        return Err(RevertError::NotLatest { latest });
    }
    let in_place = in_place(&mut transaction, survivor, merged).await?;
    let current = version(&mut transaction, survivor)
        .await
        .map_err(DecideError::Feed)?;
    if !in_place || current.as_ref() != Some(&asked.read) {
        return Err(DecideError::Stale.into());
    }
    let change = undo(&mut transaction, store, asked, (survivor, merged), context).await?;
    Ok((transaction, change))
}

/// Undoes the merge of `asked`, the latest of `survivor`, which took `merged`.
///
/// The caller holds the records and both persons.
///
/// # Errors
///
/// As [`revert`], without the checks of what the steward read.
pub(super) async fn undo(
    connection: &mut PgConnection,
    store: &Store,
    asked: &Undo,
    (survivor, merged): (PersonId, Option<PersonId>),
    context: &Context,
) -> Result<Change, DecideError> {
    let merge = asked.merge;
    let reason = asked.reason.as_str();
    let effects = undone::returning(&mut *connection, merge).await?;
    let back: Vec<RecordId> = effects.iter().map(undone::Effect::record).collect();
    let held = if merged.is_some() && !back.is_empty() {
        belonging::read(&mut *connection, survivor, &back).await?
    } else {
        Vec::new()
    };
    if asked.whose.is_none() && belonging::in_doubt(&held) {
        return Err(DecideError::WhosePseudonym);
    }
    let action = write::recorded(
        &mut *connection,
        "unmerge",
        context,
        Subjects {
            person: Some(merged.unwrap_or(survivor)),
            merge: Some(merge),
            ..Subjects::default()
        },
        Some(reason),
    )
    .await?;
    let ended = (survivor, action);
    let given = undone::give_back(&mut *connection, store, &effects, ended, context)
        .await
        .map_err(DecideError::Feed)?;
    gained::take_back(&mut *connection, store, merge, context)
        .await
        .map_err(DecideError::Feed)?;
    sqlx::query("UPDATE pix.person SET status = 'active', merged_into = NULL WHERE id = $1")
        .bind(merged.map(PersonId::uuid))
        .execute(&mut *connection)
        .await?;
    let mut minted = Vec::new();
    let mut asked_again = None;
    if let Some(leaving) = merged {
        let sides = Sides {
            staying: survivor,
            leaving,
        };
        let said = asked.whose.unwrap_or(Whose::Unknown);
        minted = belonging::settle(&mut *connection, &held, sides, said).await?;
        asked_again = placed::reopened(&mut *connection, merge, leaving).await?;
    }
    let mut changes = Vec::new();
    for person in std::iter::once(survivor).chain(merged) {
        if Some(person) != merged || !holds_withdrawn(&mut *connection, person).await? {
            changes.push(announce::Change::Updated(person));
        }
    }
    announce::announce(&mut *connection, store, &changes)
        .await
        .map_err(DecideError::Feed)?;
    if let Some((mut others, domain)) = asked_again {
        // The other patient the pseudonym can be of hears that the question is open again.
        others.retain(|other| *other != survivor);
        announce::pseudonyms(&mut *connection, store, &others, domain)
            .await
            .map_err(DecideError::Feed)?;
    }
    sqlx::query(
        "UPDATE pix.merge SET reverted_at = now(), reverted_by = $2, revert_reason = $3 WHERE id = $1",
    )
    .bind(merge)
    .bind(&context.actor)
    .bind(reason)
    .execute(&mut *connection)
    .await?;
    Ok(Change {
        merge,
        action,
        survivor,
        merged,
        moved: given.moved,
        removed: given.removed,
        minted,
    })
}

/// Returns whether `person` holds a pseudonym that was given back
/// ([`crate::feed::returned`]) and taken away again: it is no patient to tell
/// anyone of.
async fn holds_withdrawn(
    connection: &mut PgConnection,
    person: PersonId,
) -> Result<bool, sqlx::Error> {
    sqlx::query_scalar(concat!(
        "SELECT EXISTS (SELECT 1 FROM pix.pseudonym s WHERE s.person_id = $1 AND ",
        withdrawn!("s"),
        ")"
    ))
    .bind(person.uuid())
    .fetch_one(&mut *connection)
    .await
}

/// Returns the latest unreverted merge that `survivor` is in, the one a
/// revert undoes first: a merge into it, or the merge of it into another
/// person.
///
/// # Errors
///
/// Returns the driver's error when the statement fails.
pub async fn latest(
    connection: &mut PgConnection,
    survivor: PersonId,
) -> Result<Option<Uuid>, sqlx::Error> {
    sqlx::query_scalar(
        "SELECT id FROM pix.merge WHERE (survivor_id = $1 OR merged_id = $1) AND reverted_at IS NULL
         ORDER BY made_at DESC, id DESC LIMIT 1",
    )
    .bind(survivor.uuid())
    .fetch_optional(&mut *connection)
    .await
}

/// Returns whether `survivor` is active and `merged`, when there is one,
/// merged into it.
async fn in_place(
    connection: &mut PgConnection,
    survivor: PersonId,
    merged: Option<PersonId>,
) -> Result<bool, sqlx::Error> {
    let stands = status(connection, survivor).await?;
    if !matches!(stands, Some((ref status, None)) if status == "active") {
        return Ok(false);
    }
    let Some(merged) = merged else {
        return Ok(true);
    };
    let into = status(connection, merged).await?;
    Ok(
        matches!(into, Some((ref status, Some(into))) if status == "merged" && into == survivor.uuid()),
    )
}

/// Returns the status of `person` and the survivor it was merged into.
async fn status(
    connection: &mut PgConnection,
    person: PersonId,
) -> Result<Option<(String, Option<Uuid>)>, sqlx::Error> {
    sqlx::query_as("SELECT status, merged_into FROM pix.person WHERE id = $1")
        .bind(person.uuid())
        .fetch_optional(&mut *connection)
        .await
}

/// Returns how many records `merge` moved.
async fn effects(connection: &mut PgConnection, merge: Uuid) -> Result<u64, sqlx::Error> {
    let moved: i64 =
        sqlx::query_scalar("SELECT count(*) FROM pix.merge_effect WHERE merge_id = $1")
            .bind(merge)
            .fetch_one(&mut *connection)
            .await?;
    Ok(moved.unsigned_abs())
}
