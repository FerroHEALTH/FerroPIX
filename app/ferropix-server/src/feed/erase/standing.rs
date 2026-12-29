// SPDX-FileCopyrightText: Cadasto B.V.
// SPDX-License-Identifier: BUSL-1.1

//! Whether the store and the journal of erasures hold the same acts.
//!
//! The store says in one row which journal it keeps and how far it came, so a store
//! that was restored, or whose replay was cut off, is not served whatever the
//! configuration says. The row is compared under its lock, so an erasure that another
//! replica is about to commit is never taken for one the store lacks. No specification
//! governs it: our own design (#1353).

use std::time::Duration;

use ferropix_operator_api::pseudonym::MAX_REASON;
use sqlx::PgConnection;
use uuid::Uuid;

use crate::audit::{self, Unrecorded, records};
use crate::feed::erase::journal::compared::{Compared, Lapsed};
use crate::feed::erase::journal::{Files, Head, Journal, JournalError, Newest};
use crate::feed::erase::trace;
use crate::store::{Store, StoreError};

/// How often a server that runs holds its store against the journal.
const LOOK: Duration = Duration::from_secs(30);

/// How many looks lie between two that take the content of old lines away: a day.
const LOOKS_A_DAY: u32 = 2880;

/// Reads the store's row, which no other transaction then changes.
pub(super) async fn read(connection: &mut PgConnection) -> Result<Head, StoreError> {
    let (journal, number, name, next_journal): (Option<Uuid>, i64, Option<String>, Uuid) =
        sqlx::query_as(
            "SELECT journal, number, name, next_journal FROM pix.erasure_journal FOR SHARE",
        )
        .fetch_one(connection)
        .await?;
    Ok(Head {
        journal,
        number: number.unsigned_abs(),
        name,
        next_journal,
    })
}

/// Reads the store's row for a transaction that is going to change it.
pub(super) async fn read_for_change(connection: &mut PgConnection) -> Result<Head, StoreError> {
    // Taken in one step: two transactions that shared it first would wait for each other.
    sqlx::query("SELECT 1 FROM pix.erasure_journal FOR UPDATE")
        .execute(&mut *connection)
        .await?;
    read(connection).await
}

/// Takes the store's row for an erasure, and returns it once the store and `journal`
/// hold the same acts.
pub(super) async fn take(
    connection: &mut PgConnection,
    journal: &Journal,
) -> Result<Head, JournalError> {
    let head = read_for_change(connection).await?;
    whole(journal, &head).await?;
    Ok(head)
}

/// Moves the store's row on to the line `number` of `journal`, which has `name`.
pub(super) async fn moved(
    connection: &mut PgConnection,
    journal: Uuid,
    number: u64,
    name: &str,
) -> Result<(), StoreError> {
    // A backup from before the journal has its id as the next one, which is used now.
    sqlx::query(
        "UPDATE pix.erasure_journal SET journal = $1, number = $2, name = $3,
             next_journal = CASE WHEN next_journal = $1 THEN uuidv7() ELSE next_journal END",
    )
    .bind(journal)
    .bind(i64::try_from(number).unwrap_or(i64::MAX))
    .bind(name)
    .execute(connection)
    .await?;
    Ok(())
}

/// Holds `journal` against `head`, whose row the caller has locked, says which erasures
/// were asked for and not done, and returns the newest line.
///
/// The files of those go in a step of their own. The lock held while they were listed, so
/// none is of an erasure under way, also when the volume answers late.
pub(super) async fn whole(journal: &Journal, head: &Head) -> Result<Newest, JournalError> {
    let head = head.clone();
    let Compared { newest, undone } = journal.work(move |files| files.against(&head)).await?;
    if undone.is_empty() {
        return Ok(newest);
    }
    let lines: Vec<String> = undone
        .iter()
        .filter_map(|name| name.split('.').next().map(str::to_owned))
        .collect();
    journal.work(move |files| files.forget(&undone)).await?;
    for line in lines {
        tracing::warn!(
            line,
            "an erasure ended before it was committed: nothing was erased and nobody was told it was; it has to be asked for again"
        );
    }
    Ok(newest)
}

/// Whether `store` may be served beside `journal`, the one the configuration names, with
/// the newest line of it; `None` when the store keeps no journal and none is named.
///
/// A store without patients begins a journal by itself. One with patients does not: it
/// can be a backup from before the journal, whose lines lie in a directory that was not
/// mounted, so a person says that it is not. Neither goes on with a journal that another
/// store began.
///
/// # Errors
/// Returns the [`JournalError`] that says what the operator has to do.
pub async fn admitted(
    store: &Store,
    journal: Option<&Journal>,
) -> Result<Option<Newest>, JournalError> {
    let mut transaction = store.pool().begin().await.map_err(StoreError::from)?;
    let head = read(&mut transaction).await?;
    let Some(journal) = journal else {
        return if head.journal.is_some() {
            Err(JournalError::NotNamed)
        } else {
            Ok(None)
        };
    };
    own(&mut transaction, journal, &head).await?;
    if trace::strange(&mut transaction, Some(journal.traces())).await? > 0 {
        return Err(JournalError::NumberKey);
    }
    match whole(journal, &head).await {
        Err(JournalError::NotBegun) => {}
        known => return known.map(Some),
    }
    drop(transaction);
    // Under the row's lock one of several replicas writes line 0, and the others find it.
    let mut transaction = store.pool().begin().await.map_err(StoreError::from)?;
    let head = read_for_change(&mut transaction).await?;
    if head.journal.is_none() {
        let next = beginning(journal, &head).await?;
        if unused(&mut transaction).await? {
            begin(&mut transaction, Some(journal), Some(next)).await?;
            tracing::info!("the store is empty and begins a journal of erasures");
        }
    }
    let head = read(&mut transaction).await?;
    let newest = whole(journal, &head).await?;
    transaction.commit().await.map_err(StoreError::from)?;
    Ok(Some(newest))
}

/// Whether the store never held a patient.
async fn unused(connection: &mut PgConnection) -> Result<bool, StoreError> {
    let unused = sqlx::query_scalar(
        "SELECT NOT EXISTS (SELECT 1 FROM pix.source_record)
            AND NOT EXISTS (SELECT 1 FROM pix.erasure)",
    )
    .fetch_one(connection)
    .await?;
    Ok(unused)
}

/// Holds that a store which keeps no journal and never held a patient is not beside the
/// journal of another store, whose erasures it would be told to do.
///
/// One with patients can be a backup from before the row had the id of its next journal,
/// so the lines of the journal decide there.
pub(super) async fn own(
    connection: &mut PgConnection,
    journal: &Journal,
    head: &Head,
) -> Result<(), JournalError> {
    if head.journal.is_none() && unused(connection).await? {
        beginning(journal, head).await?;
    }
    Ok(())
}

/// The id the store of `head` begins its next journal under. A line 0 that is there has
/// to be of that id: a beginning that was cut off leaves it without the row.
async fn beginning(journal: &Journal, head: &Head) -> Result<Uuid, JournalError> {
    match journal.work(Files::begun).await? {
        Some(line) if line.journal != head.next_journal => Err(JournalError::Foreign),
        _ => Ok(head.next_journal),
    }
}

/// Has the store keep `next`, whose line 0 is in the directory of `journal` first, or no
/// journal.
async fn begin(
    connection: &mut PgConnection,
    journal: Option<&Journal>,
    next: Option<Uuid>,
) -> Result<(), JournalError> {
    if let (Some(journal), Some(next)) = (journal, next) {
        journal.work(move |files| files.begin(next)).await?;
    }
    sqlx::query(
        "UPDATE pix.erasure_journal SET journal = $1, number = 0, name = NULL,
             next_journal = CASE WHEN next_journal = $1 THEN uuidv7() ELSE next_journal END",
    )
    .bind(next)
    .execute(connection)
    .await
    .map_err(StoreError::from)?;
    Ok(())
}

/// Holds `store` against `journal` for as long as the server runs, and returns when the
/// store was restored under it. Once a day the lines past their time lose what they say.
///
/// A journal that cannot be used, or was lost, ends no server that serves a whole
/// store: it is logged, and every erasure is refused until it is back. So is a file among
/// the lines that is none of them.
pub async fn watch(store: Store, journal: Journal) -> JournalError {
    let mut looks = 0_u32;
    loop {
        let daily = looks.is_multiple_of(LOOKS_A_DAY);
        if daily {
            forgotten(&store, &journal).await;
        }
        match admitted(&store, Some(&journal)).await {
            Err(restored @ JournalError::Restored { .. }) => return restored,
            Err(error) => {
                let error = ferrohealth_server::run::chain(&error);
                tracing::error!(error = %error, "no record can be erased: the journal of erasures is not whole");
            }
            Ok(_) if daily => lapsed(&journal).await,
            Ok(_) => {}
        }
        looks = looks.wrapping_add(1);
        tokio::time::sleep(LOOK).await;
    }
}

/// Forgets the numbers nobody sent for their time, whatever became of the journal, and
/// logs how many.
async fn forgotten(store: &Store, journal: &Journal) {
    match trace::lapse(store.pool(), journal.keep()).await {
        Ok(0) => {}
        Ok(numbers) => tracing::info!(numbers, "erased numbers are past their time"),
        Err(error) => {
            let error = ferrohealth_server::run::chain(&error);
            tracing::error!(error = %error, "erased numbers past their time are kept still");
        }
    }
}

/// Takes away what the lines past their time say, and logs how many.
async fn lapsed(journal: &Journal) {
    match journal
        .work(|files| files.lapse(jiff::Timestamp::now()))
        .await
    {
        Ok(Lapsed { lines, damaged }) => {
            if lines > 0 {
                tracing::info!(
                    lines,
                    "lines of the journal of erasures are past their time"
                );
            }
            for line in damaged {
                tracing::error!(
                    line,
                    "a line of the journal of erasures is damaged or missing: no replay can do it, so put a whole copy of the directory back while you have one"
                );
            }
        }
        Err(error) => {
            let error = ferrohealth_server::run::chain(&error);
            tracing::error!(error = %error, "the journal of erasures cannot be shortened");
        }
    }
}

/// Why no new journal was begun.
#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum AnewError {
    /// No administrator is named.
    #[error("--administrator names nobody")]
    Administrator,
    /// The reason is blank or too long.
    #[error("--reason says why, in at most 500 characters")]
    Reason,
    /// The journal cannot be used.
    #[error("no new journal of erasures is begun")]
    Journal(#[from] JournalError),
    /// The store refused.
    #[error("the store refused")]
    Store(#[from] StoreError),
    /// The audit record could not be kept, so nothing changed.
    #[error("the audit record could not be kept")]
    Audit(#[from] Unrecorded),
}

impl From<sqlx::Error> for AnewError {
    fn from(error: sqlx::Error) -> Self {
        Self::Store(error.into())
    }
}

/// Has `store` begin a journal in the empty directory of `journal`, or keep none when
/// the configuration names none, and hands what that means to `say`.
///
/// A store goes on with a journal that it began there itself and that has no line yet:
/// the beginning was cut off, or the store was restored from a backup made before it.
///
/// The erasures of the journal before it cannot be replayed on this store any more, so
/// `administrator` says why, and the audit trail keeps it. Without `apply` it only says
/// what the store holds.
///
/// # Errors
/// Returns [`JournalError::NotEmpty`] when the directory holds lines, which may be the
/// very journal the store lacks, [`JournalError::Foreign`] when another store began the
/// one in it, and the other [`AnewError`]s as they say.
pub async fn anew(
    (store, journal): (&Store, Option<&Journal>),
    public_base_url: &url::Url,
    (administrator, reason): (&str, &str),
    apply: bool,
    say: &mut (dyn FnMut(String) + Send),
) -> Result<(), AnewError> {
    let (administrator, reason) = (administrator.trim(), reason.trim());
    if administrator.is_empty() {
        return Err(AnewError::Administrator);
    }
    if reason.is_empty() || reason.chars().count() > MAX_REASON {
        return Err(AnewError::Reason);
    }
    let mut transaction = store.pool().begin().await?;
    let head = read_for_change(&mut transaction).await?;
    let mut next = None;
    if let Some(journal) = journal {
        let begun = journal.work(Files::begun).await?.map(|line| line.journal);
        let kept = begun.is_some() && begun == head.journal;
        if kept || journal.work(Files::newest).await? > 0 {
            return Err(JournalError::NotEmpty.into());
        }
        next = Some(beginning(journal, &head).await?);
    }
    let last: Option<String> = sqlx::query_scalar(
        "SELECT to_char(max(at) AT TIME ZONE 'UTC', 'YYYY-MM-DD\"T\"HH24:MI:SS\"Z\"') FROM pix.erasure",
    )
    .fetch_one(&mut *transaction)
    .await?;
    let last = last.unwrap_or_else(|| String::from("none"));
    say(format!(
        "the store holds {} line(s) of its journal; its last erasure: {last}",
        head.number
    ));
    say(String::from(
        "an erasure that a restore of this store undid is known here no more: ask the audit repository for those after the backup, and do them again",
    ));
    if next.is_some() {
        say(format!(
            "make a new backup now, and let the older ones go as soon as you may: {}",
            if head.journal.is_some() {
                "no replay goes from one of them to an erasure after this"
            } else {
                "restored without [erasure], none of them is known to lack an erasure"
            }
        ));
    }
    let key = journal.map(Journal::traces);
    let taken = trace::strange(&mut transaction, key).await?;
    if taken > 0 {
        say(format!(
            "{taken} erased number(s) can be refused no more, since their key is not named: a source that sends one brings the patient back"
        ));
    }
    if apply {
        trace::drop_strange(&mut transaction, key).await?;
        let call = records::Call::of_command(administrator, public_base_url);
        let outcome = if next.is_some() { "begun" } else { "ended" };
        let details = [
            ("line", head.number.to_string()),
            ("outcome", outcome.to_owned()),
            ("numbers", taken.to_string()),
            ("reason", reason.to_owned()),
        ];
        let exchange = records::erasure_journal(&call, &details);
        audit::enlist_for(&mut transaction, store, public_base_url, &[exchange]).await?;
        begin(&mut transaction, journal, next).await?;
        transaction.commit().await?;
    }
    say(String::from(match (next, apply) {
        (Some(_), true) => "a new journal is begun",
        (Some(_), false) => "with --apply a new journal is begun",
        (None, true) => "the store keeps no journal, and nothing can be erased",
        (None, false) => "with --apply the store keeps no journal, and nothing can be erased",
    }));
    Ok(())
}
