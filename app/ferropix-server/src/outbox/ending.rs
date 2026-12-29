// SPDX-FileCopyrightText: Cadasto B.V.
// SPDX-License-Identifier: BUSL-1.1

//! The subscriptions that somebody other than their subscriber ended, once they took the
//! message of an erasure or their time for it is over ([`ending`]).

use super::PmirChannel;
use crate::audit::Unrecorded;
use crate::audit::records::{self, Call};
use crate::store::{Store, StoreError, ending};

/// Why an ended subscriber is not told of an erasure, as its audit record says it.
const TIME_OVER: &str = "it did not take the message of an erasure in time";

/// Stops the sending to each ended subscription that took what it was to be told, or whose
/// time is over ([`ending::over`]).
pub(super) async fn end(store: &Store, channel: &PmirChannel) {
    loop {
        match ended(store, channel).await {
            Ok(true) => {}
            Ok(false) => return,
            Err(error) => {
                tracing::error!(error = %ferrohealth_server::run::chain(&error), "the sending to an ended subscription could not be stopped");
                return;
            }
        }
    }
}

/// Why the sending to an ended subscription was not stopped.
#[derive(Debug, thiserror::Error)]
enum EndError {
    /// The store refused.
    #[error("the store refused")]
    Store(#[from] StoreError),
    /// Its audit record could not be kept.
    #[error("its audit record could not be kept")]
    Audit(#[from] Unrecorded),
}

/// Stops the sending to one ended subscription, and returns whether one was due. One that
/// is not told of an erasure has its audit record in the same commit.
async fn ended(store: &Store, channel: &PmirChannel) -> Result<bool, EndError> {
    let mut transaction = store.pool().begin().await.map_err(StoreError::from)?;
    let Some(over) = ending::over(&mut transaction).await? else {
        return Ok(false);
    };
    if !over.acts.is_empty() {
        let call = Call::of_server(&channel.registry);
        let exchange = records::operator::subscription_end(&call, &over, TIME_OVER);
        channel.audit.enlist(&mut transaction, &[exchange]).await?;
        tracing::error!(subscription = %over.id, "an ended subscriber did not take the message of an erasure in time and is not told; its audit record names it");
    }
    transaction.commit().await.map_err(StoreError::from)?;
    channel.audit.committed();
    Ok(true)
}
