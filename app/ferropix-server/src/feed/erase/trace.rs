// SPDX-FileCopyrightText: Cadasto B.V.
// SPDX-License-Identifier: BUSL-1.1

//! The trace of an erased number, which refuses the number when a source sends it again.
//!
//! Without it the next load of a source brings the patient back, and nobody sees that
//! the erasure was undone. Only the own number of a record leaves one: a national number
//! that a new record carries refuses nothing. The trace is an HMAC under a key of its
//! own, so the store alone cannot say whose it is, and it goes when nobody has sent the
//! number for as long as the site keeps it. It is personal data still, whose ground the
//! site names (GDPR Art. 9(2)(h), 17(3)). No specification says how an index remembers
//! an erasure: our own design (#1352).

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;
use std::sync::Arc;
use std::time::Duration;

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use serde::{Deserialize, Serialize};
use sqlx::PgConnection;
use uuid::Uuid;

use crate::config::section::db::SealingKey;
use crate::feed::FeedError;
use crate::feed::erase::Pseudonym;
use crate::store::StoreError;
use crate::store::seal::{HMAC_LEN, IdentifierValue, SealError, Sealer};

/// What a source is told that sends an erased number, on every face alike.
pub(crate) const ERASED: &str =
    "the record of this identifier was erased, and the identifier is not taken again";

/// The trace of one number.
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct Trace([u8; HMAC_LEN]);

impl fmt::Debug for Trace {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Trace(***)")
    }
}

/// What makes the traces of a site.
#[derive(Debug, Clone)]
pub struct Traces(Arc<Sealer>);

/// The traces an erasure leaves, as the line of the journal holds them.
#[derive(Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Left {
    /// The id of the key they are made with, as base64.
    pub key: String,
    /// The traces of the numbers, as base64.
    pub traces: BTreeSet<String>,
    /// The traces of the pseudonyms, as base64, by the namespace of their domain.
    pub pseudonyms: BTreeMap<String, BTreeSet<String>>,
}

impl Traces {
    /// Returns what makes traces under `key`.
    ///
    /// # Errors
    /// Returns [`SealError::Crypto`] when the key cannot be derived.
    pub fn new(key: &SealingKey) -> Result<Self, SealError> {
        Sealer::new(key).map(|sealer| Self(Arc::new(sealer)))
    }

    /// The trace of the number `value` of the domain `system`.
    fn of(&self, system: &str, value: &IdentifierValue) -> Result<Trace, SealError> {
        // The length parts the two, so no other pair reads the same.
        let text = format!("{}:{system}{}", system.len(), value.expose());
        let text = IdentifierValue::new(text).ok_or(SealError::Malformed)?;
        Ok(Trace(self.0.hmac(Uuid::nil(), &text)))
    }

    /// The trace of the number `value` of the domain `system`, as base64.
    pub(super) fn text(&self, system: &str, value: &IdentifierValue) -> Result<String, SealError> {
        self.of(system, value).map(|trace| STANDARD.encode(trace.0))
    }

    /// Holds that the number `value` of the domain `system`, which the store has no
    /// record of, was not erased.
    ///
    /// The caller holds the lock of the number, which an erasure keeps until it commits.
    ///
    /// # Errors
    /// Returns [`FeedError::Erased`] when it was.
    pub(in crate::feed) async fn admit(
        &self,
        connection: &mut PgConnection,
        system: &str,
        value: &IdentifierValue,
    ) -> Result<(), FeedError> {
        let trace = self.of(system, value).map_err(StoreError::from)?;
        let erased: bool =
            sqlx::query_scalar("SELECT EXISTS (SELECT 1 FROM pix.erased_number WHERE trace = $1)")
                .bind(trace.0.as_slice())
                .fetch_one(connection)
                .await
                .map_err(StoreError::from)?;
        if erased {
            Err(FeedError::Erased(trace))
        } else {
            Ok(())
        }
    }

    /// Returns the traces of `numbers`, which are of the domain `system`, and of
    /// `pseudonyms`.
    pub(super) fn left(
        &self,
        system: &str,
        numbers: &[IdentifierValue],
        pseudonyms: &BTreeSet<Pseudonym>,
    ) -> Result<Left, SealError> {
        let mut left = Left {
            key: self.key(),
            ..Left::default()
        };
        for number in numbers {
            left.traces.insert(self.text(system, number)?);
        }
        for pseudonym in pseudonyms {
            let value = IdentifierValue::new(&pseudonym.value).ok_or(SealError::Malformed)?;
            let trace = self.text(&pseudonym.namespace, &value)?;
            let of = left.pseudonyms.entry(pseudonym.namespace.clone());
            of.or_default().insert(trace);
        }
        Ok(left)
    }

    /// The id of the key, as base64.
    pub(super) fn key(&self) -> String {
        STANDARD.encode(self.0.key_id().as_bytes())
    }
}

impl Trace {
    /// Records that a source sent the number again, so that its trace does not lapse.
    ///
    /// # Errors
    /// Returns the [`StoreError`] of the statement.
    pub(in crate::feed) async fn sent_again<'c, E>(self, executor: E) -> Result<(), StoreError>
    where
        E: sqlx::PgExecutor<'c>,
    {
        sqlx::query(
            "UPDATE pix.erased_number SET refused_on = (now() AT TIME ZONE 'UTC')::date
             WHERE trace = $1 AND refused_on IS DISTINCT FROM (now() AT TIME ZONE 'UTC')::date",
        )
        .bind(self.0.as_slice())
        .execute(executor)
        .await?;
        Ok(())
    }
}

/// Has the store refuse the numbers of `left`, which are of the domain `system`, for the
/// whole time from now, and its pseudonyms for good. Returns false, and keeps none, when
/// they are of another key than `key`: the server would refuse to start beside them.
pub(super) async fn keep(
    connection: &mut PgConnection,
    system: &str,
    left: &Left,
    key: &Traces,
) -> Result<bool, StoreError> {
    if left.key != key.key() {
        return Ok(left.traces.is_empty() && left.pseudonyms.is_empty());
    }
    let numbers = std::iter::once((system, &left.traces, false));
    let pseudonyms = left.pseudonyms.iter();
    let pseudonyms = pseudonyms.map(|(namespace, traces)| (namespace.as_str(), traces, true));
    for (system, traces, lasting) in numbers.chain(pseudonyms) {
        let traces: Vec<&str> = traces.iter().map(String::as_str).collect();
        sqlx::query(
            "INSERT INTO pix.erased_number (trace, key_id, system, lasting)
             SELECT decode(t, 'base64'), decode($2, 'base64'), $3, $4 FROM unnest($1::text[]) t
             ON CONFLICT (trace) DO UPDATE SET erased_on = excluded.erased_on",
        )
        .bind(&traces)
        .bind(&left.key)
        .bind(system)
        .bind(lasting)
        .execute(&mut *connection)
        .await?;
    }
    Ok(true)
}

/// Deletes each trace whose number nobody sent for `keep`, by the clock of the database,
/// and returns how many went.
pub(super) async fn lapse<'c, E>(executor: E, keep: Duration) -> Result<u64, StoreError>
where
    E: sqlx::PgExecutor<'c>,
{
    let gone = sqlx::query(
        "DELETE FROM pix.erased_number
         WHERE NOT lasting AND greatest(erased_on, refused_on)
             < ((now() - $1 * interval '1 second') AT TIME ZONE 'UTC')::date",
    )
    .bind(i64::try_from(keep.as_secs()).unwrap_or(i64::MAX))
    .execute(executor)
    .await?;
    Ok(gone.rows_affected())
}

/// The traces of the store that `key` did not make, all of them when there is none.
pub(super) async fn strange(
    connection: &mut PgConnection,
    key: Option<&Traces>,
) -> Result<i64, StoreError> {
    let count = sqlx::query_scalar(
        "SELECT count(*) FROM pix.erased_number WHERE key_id IS DISTINCT FROM $1",
    )
    .bind(key.map(|key| key.0.key_id().as_bytes().to_vec()))
    .fetch_one(connection)
    .await?;
    Ok(count)
}

/// Deletes the traces [`strange`] counts: no number can be held against them any more.
pub(super) async fn drop_strange(
    connection: &mut PgConnection,
    key: Option<&Traces>,
) -> Result<(), StoreError> {
    sqlx::query("DELETE FROM pix.erased_number WHERE key_id IS DISTINCT FROM $1")
        .bind(key.map(|key| key.0.key_id().as_bytes().to_vec()))
        .execute(connection)
        .await?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::Traces;
    use crate::config::section::db::SealingKey;
    use crate::store::seal::IdentifierValue;

    /// What makes traces under the key of `byte`.
    fn traces(byte: u8) -> Traces {
        use base64::Engine as _;
        let key = base64::engine::general_purpose::STANDARD.encode([byte; 32]);
        Traces::new(&SealingKey::from_base64(&key).expect("a key")).expect("the keys derive")
    }

    #[test]
    fn a_trace_is_of_one_number_in_one_domain_under_one_key() {
        let of = |byte, system: &str, value: &str| {
            let value = IdentifierValue::new(value).expect("a value");
            traces(byte).of(system, &value).expect("a trace")
        };
        let one = of(1, "urn:oid:2.999.1", "1");
        assert_eq!(one, of(1, "urn:oid:2.999.1", "1"));
        for (byte, system, value) in [
            (2, "urn:oid:2.999.1", "1"),
            (1, "urn:oid:2.999.1", "2"),
            (1, "urn:oid:2.999", ".11"),
        ] {
            assert_ne!(one, of(byte, system, value));
        }
        assert_eq!("Trace(***)", format!("{one:?}"));
    }
}
