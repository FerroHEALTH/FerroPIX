// SPDX-FileCopyrightText: Cadasto B.V.
// SPDX-License-Identifier: BUSL-1.1

//! The answer that what waits is of neither patient (#1515): a number that was mistyped, or messages
//! of more than one patient that wait together. No specification governs this: our own design.

use sqlx::{Postgres, Transaction};

use super::answer::{Answer, Answered, asked, last, passes, recorded};
use super::stand;
use crate::feed::Context;
use crate::feed::steward::DecideError;
use crate::store::Store;

/// The action of the answer that what waits is of neither patient.
const NEITHER: &str = "neither-patient";

/// Says that what waits for a question that asks whose the number is, is of neither patient:
/// deletes it, and leaves the number and each record as they are. The caller commits.
///
/// # Errors
/// As [`super::answer::one`], and [`DecideError::Stale`] also for a question that asks something
/// else or whose number is no longer the patient's: [`super::answer::another`] stores nothing of it
/// then.
pub async fn neither(
    store: &Store,
    answer: &Answer,
    context: &Context,
) -> Result<(Transaction<'static, Postgres>, Answered), DecideError> {
    let mut transaction = store.pool().begin().await?;
    let asked = asked(&mut transaction, answer.question, "open").await?;
    let whose = passes(&mut transaction, answer.question).await?.is_some();
    let last = last(&mut transaction, answer.question).await?;
    if !whose || asked.version != answer.version || last != Some(answer.message) {
        return Err(DecideError::Stale);
    }
    sqlx::query("DELETE FROM pix.waiting_message WHERE question_id = $1")
        .bind(answer.question)
        .execute(&mut *transaction)
        .await?;
    sqlx::query(
        "UPDATE pix.holder_question
         SET state = 'neither', answered_at = now(), death = false, denied = '{}'
         WHERE id = $1",
    )
    .bind(answer.question)
    .execute(&mut *transaction)
    .await?;
    stand(&mut transaction, asked.record).await?;
    let answered = recorded(&mut transaction, (NEITHER, &asked), &answer.reason, context).await?;
    Ok((
        transaction,
        Answered {
            written: false,
            ..answered
        },
    ))
}
