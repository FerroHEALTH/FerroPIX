// SPDX-FileCopyrightText: Cadasto B.V.
// SPDX-License-Identifier: BUSL-1.1

//! A steward's decision on a candidate, in one transaction
//! (`docs/architecture.md` §4.3 and §5.3).
//!
//! The candidate is locked, and the decision is refused as stale when it is
//! no longer waiting or when either record's head states other
//! demographics than the version the steward read. What the candidate was
//! scored on plays no part: a pair whose record changed before the steward read
//! it is renewed on the versions they read ([`crate::feed::pair`]) and decided. A link of two records in
//! two persons merges the persons, the older surviving, and is refused when
//! they hold different identifiers in a domain that gives a person one; not
//! a match and a deferral settle the candidate.
//! Each decision is one steward action with its reason, and nothing is
//! deleted. No specification governs the decisions: our own design.

use sqlx::{PgConnection, Postgres, Transaction};
use uuid::Uuid;

use crate::feed::link::merge::Recording;
use crate::feed::link::{self, MergeKind};
use crate::feed::write::{self, Subjects};
use crate::feed::{Context, FeedError, announce, pair};
use crate::matching::scorer::Scorer;
use crate::store::record::{PersonId, RecordId};
use crate::store::{Store, StoreError, held};

/// What a steward decides.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Verdict {
    /// The records are one patient.
    Link,
    /// The records are two patients.
    NotAMatch,
    /// Decide on the day `until`, `YYYY-MM-DD`.
    Defer {
        /// The day the candidate comes back.
        until: jiff::civil::Date,
    },
}

/// One decision, as the steward made it.
#[derive(Debug, Clone)]
pub struct Decision {
    /// The candidate.
    pub candidate: Uuid,
    /// What the steward decides.
    pub verdict: Verdict,
    /// The version of the first record the steward read.
    pub a_version: i32,
    /// The version of the second record the steward read.
    pub b_version: i32,
    /// Why.
    pub reason: String,
}

/// What a decision did.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Decided {
    /// The steward action that records it.
    pub action: Uuid,
    /// The merge a link made.
    pub merge: Option<Uuid>,
    /// The person both records are in after a link.
    pub person: Option<PersonId>,
    /// The two records' persons before the decision, the first record's
    /// first.
    pub persons: Vec<PersonId>,
}

/// Why a decision was not made.
#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum DecideError {
    /// No candidate has the id.
    #[error("no candidate has the id")]
    NotFound,
    /// The candidate was decided, or a record moved, since the steward read
    /// it, or a link names a record its Source removed.
    #[error("the candidate changed since it was read")]
    Stale,
    /// The two persons hold different identifiers in a domain that gives a
    /// person one, so nothing makes them one person.
    #[error("the two persons hold different identifiers in a domain that gives a person one")]
    IdentifierConflict,
    /// Another record of the person has a number the answer takes from this one, so two
    /// patients would stay one person.
    #[error("another record of the person has a number the answer takes away")]
    StillJoined,
    /// A pseudonym was made while the two patients were one person, so a steward has to say
    /// whose it is.
    #[error("a pseudonym can be of either patient")]
    WhosePseudonym,
    /// The store refused the decision.
    #[error("the store refused the decision")]
    Feed(#[from] FeedError),
}

impl From<StoreError> for DecideError {
    fn from(source: StoreError) -> Self {
        Self::Feed(FeedError::Store(source))
    }
}

impl From<sqlx::Error> for DecideError {
    fn from(source: sqlx::Error) -> Self {
        Self::Feed(FeedError::Store(source.into()))
    }
}

/// Makes `decision` as `context`'s actor in one transaction on `store`, a
/// changed pair scored again by `scorer`, and returns the transaction open, so the caller writes the audit record
/// before it commits.
///
/// # Errors
///
/// Returns [`DecideError::NotFound`] for an unknown candidate,
/// [`DecideError::Stale`] when it was decided or either record's head
/// states other demographics than the versions the decision carries,
/// [`DecideError::IdentifierConflict`] for a link of two persons that hold
/// different identifiers in a domain that gives a person one, and
/// [`DecideError::Feed`] when the store refuses a statement.
pub async fn decide(
    store: &Store,
    scorer: &Scorer,
    decision: &Decision,
    context: &Context,
) -> Result<(Transaction<'static, Postgres>, Decided), DecideError> {
    let mut transaction = store.pool().begin().await?;
    let decided = settle(&mut transaction, scorer, decision, context).await?;
    if let (Some(_), Some(person)) = (decided.merge, decided.person) {
        let mut changes: Vec<announce::Change> = decided
            .persons
            .iter()
            .copied()
            .filter(|other| *other != person)
            .map(announce::Change::Merged)
            .collect();
        changes.push(announce::Change::Updated(person));
        announce::announce(&mut transaction, store, &changes).await?;
    }
    Ok((transaction, decided))
}

/// Settles `decision` on `connection`, inside its transaction.
async fn settle(
    connection: &mut PgConnection,
    scorer: &Scorer,
    decision: &Decision,
    context: &Context,
) -> Result<Decided, DecideError> {
    // NOTE: docs/architecture.md §4.3, the lock order: the records before the candidate, as a
    // feed locks them, so neither is revised between this check and the commit.
    let records: Vec<Uuid> = sqlx::query_scalar(
        "SELECT unnest(ARRAY[record_a, record_b]) FROM pix.candidate WHERE id = $1",
    )
    .bind(decision.candidate)
    .fetch_all(&mut *connection)
    .await?;
    write::hold_records(connection, &records).await?;
    let status: Option<String> =
        sqlx::query_scalar("SELECT status FROM pix.candidate WHERE id = $1 FOR UPDATE")
            .bind(decision.candidate)
            .fetch_optional(&mut *connection)
            .await?;
    let (Some(status), Some(pair)) = (status, pair::read(connection, decision.candidate).await?)
    else {
        return Err(DecideError::NotFound);
    };
    let waiting = status == "open" || status == "deferred";
    let read = (decision.a_version, decision.b_version);
    if !waiting || !pair::stands(connection, &pair, read).await? {
        return Err(DecideError::Stale);
    }
    if pair.gone() && decision.verdict == Verdict::Link {
        return Err(DecideError::Stale);
    }
    if pair.changed() {
        pair::renew(connection, scorer, &pair).await?;
    }
    let (a, b) = (
        RecordId::from_uuid(pair.a.record),
        RecordId::from_uuid(pair.b.record),
    );
    let persons: Vec<PersonId> = [
        link::open_person(connection, a).await?,
        link::open_person(connection, b).await?,
    ]
    .into_iter()
    .flatten()
    .collect();
    let reason = Some(decision.reason.as_str());
    match decision.verdict {
        Verdict::Link => {
            let (merge, person, action) =
                link_pair(connection, decision.candidate, a, &persons, context, reason).await?;
            Ok(Decided {
                action,
                merge,
                person: Some(person),
                persons,
            })
        }
        Verdict::NotAMatch => {
            sqlx::query(
                "UPDATE pix.candidate
                 SET status = 'not-a-match', decided_by = $2, decided_at = now(),
                     reason = $3, deferred_until = NULL
                 WHERE id = $1",
            )
            .bind(decision.candidate)
            .bind(&context.actor)
            .bind(reason)
            .execute(&mut *connection)
            .await?;
            let action =
                recorded(connection, "not-a-match", decision, (a, &persons), context).await?;
            Ok(Decided {
                action,
                merge: None,
                person: None,
                persons,
            })
        }
        Verdict::Defer { until } => {
            sqlx::query(
                "UPDATE pix.candidate
                 SET status = 'deferred', decided_by = $2, decided_at = now(),
                     reason = $3, deferred_until = ($4::date)::timestamptz
                 WHERE id = $1",
            )
            .bind(decision.candidate)
            .bind(&context.actor)
            .bind(reason)
            .bind(until.to_string())
            .execute(&mut *connection)
            .await?;
            let action = recorded(connection, "defer", decision, (a, &persons), context).await?;
            Ok(Decided {
                action,
                merge: None,
                person: None,
                persons,
            })
        }
    }
}

/// Links the pair of the candidate `candidate`: merges the two persons of
/// `persons` into the older, or settles the candidate when both records are
/// in one person, and returns the merge, the person and the action.
async fn link_pair(
    connection: &mut PgConnection,
    candidate: Uuid,
    a: RecordId,
    persons: &[PersonId],
    context: &Context,
    reason: Option<&str>,
) -> Result<(Option<Uuid>, PersonId, Uuid), DecideError> {
    let mut sorted = persons.to_vec();
    sorted.sort_unstable();
    sorted.dedup();
    match sorted.as_slice() {
        [survivor, merged] => {
            link::lock_persons(connection, &sorted)
                .await
                .map_err(stale)?;
            refuse_contradicting(connection, *survivor, *merged).await?;
            let recording = Recording {
                context,
                kind: "link",
                names: Subjects {
                    candidate: Some(candidate),
                    ..Subjects::default()
                },
                reason,
            };
            let made = link::merge::merge_recorded(
                connection,
                *merged,
                *survivor,
                MergeKind::Steward,
                recording,
            )
            .await
            .map_err(stale)?;
            sqlx::query("UPDATE pix.candidate SET reason = $2 WHERE id = $1")
                .bind(candidate)
                .bind(reason)
                .execute(&mut *connection)
                .await?;
            Ok((Some(made.merge), *survivor, made.action))
        }
        [person] => {
            sqlx::query(
                "UPDATE pix.candidate
                 SET status = 'linked', decided_by = $2, decided_at = now(),
                     reason = $3, deferred_until = NULL
                 WHERE id = $1",
            )
            .bind(candidate)
            .bind(&context.actor)
            .bind(reason)
            .execute(&mut *connection)
            .await?;
            let action = write::recorded(
                connection,
                "link",
                context,
                Subjects {
                    person: Some(*person),
                    record: Some(a),
                    candidate: Some(candidate),
                    ..Subjects::default()
                },
                reason,
            )
            .await?;
            Ok((None, *person, action))
        }
        _ => Err(DecideError::Stale),
    }
}

/// Refuses to make `survivor` and `merged`, both locked, one person when they
/// hold different identifiers in a domain that gives a person one.
pub(super) async fn refuse_contradicting(
    connection: &mut PgConnection,
    survivor: PersonId,
    merged: PersonId,
) -> Result<(), DecideError> {
    let domains = held::contradictions(connection, survivor, merged).await?;
    if domains.is_empty() {
        Ok(())
    } else {
        Err(DecideError::IdentifierConflict)
    }
}

/// Records the steward action `kind` of `decision` on the record `a` and the
/// `persons` of both records, who are one only when the pair is in one person.
async fn recorded(
    connection: &mut PgConnection,
    kind: &'static str,
    decision: &Decision,
    (a, persons): (RecordId, &[PersonId]),
    context: &Context,
) -> Result<Uuid, DecideError> {
    let person = persons.first().copied();
    let action = write::recorded(
        connection,
        kind,
        context,
        Subjects {
            person,
            second_person: persons.last().copied().filter(|last| Some(*last) != person),
            record: Some(a),
            candidate: Some(decision.candidate),
            merge: None,
            pseudonym_domain: None,
        },
        Some(decision.reason.as_str()),
    )
    .await?;
    Ok(action)
}

/// Reads a person no longer active, or a merge a concurrent transaction
/// made first, as a stale decision.
fn stale(error: FeedError) -> DecideError {
    match error {
        FeedError::Contention => DecideError::Stale,
        other => DecideError::Feed(other),
    }
}
