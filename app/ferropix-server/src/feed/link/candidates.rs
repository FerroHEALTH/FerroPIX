// SPDX-FileCopyrightText: Cadasto B.V.
// SPDX-License-Identifier: BUSL-1.1

//! The other records a version is weighed against: those carrying one of
//! its authoritative identifiers, and those sharing a blocking key with
//! it in another person.

use sqlx::PgConnection;
use uuid::Uuid;

use crate::config::section::matching::BlockingKey;
use crate::feed::{FeedError, Feeder};
use crate::matching::features;
use crate::matching::subject::IdentifierKey;
use crate::store::blocking::{FEED_BY_IDENTIFIER, FEED_BY_KEYS, PhoneticBinds, carried_keys};
use crate::store::record::{PersonId, RecordId};

use super::{Head, Me, Other, store};

/// A row of a read of other records: id, head version or the transaction
/// that wrote the block row version read, person, scoring features and
/// their version, and the keys of the identifiers its head carries.
type OtherRow<H> = (Uuid, H, Uuid, Option<Vec<u8>>, Option<i16>, Option<Vec<u8>>);

/// Returns the records whose current version carries one of `me`'s
/// authoritative identifiers.
pub(super) async fn deterministic(
    connection: &mut PgConnection,
    me: &Me<'_>,
) -> Result<Vec<Other>, FeedError> {
    if me.authoritative.is_empty() {
        return Ok(Vec::new());
    }
    let (domains, hmacs) = split(&me.authoritative);
    let rows: Vec<OtherRow<i32>> = sqlx::query_as(FEED_BY_IDENTIFIER)
        .bind(&domains)
        .bind(&hmacs)
        .bind(me.record.uuid())
        .fetch_all(&mut *connection)
        .await
        .map_err(store)?;
    others(rows, Head::Read, me)
}

/// Returns the records in another person than `survivor` that share one of
/// the configured blocking keys with `me`, each once, ordered by id, in one
/// statement.
pub(super) async fn blocked(
    connection: &mut PgConnection,
    feeder: &Feeder,
    me: &Me<'_>,
    survivor: PersonId,
) -> Result<Vec<Other>, FeedError> {
    let configured = |key| feeder.blocking.contains(&key);
    let phonetic = PhoneticBinds::of(
        me.phonetic
            .as_ref()
            .filter(|_| configured(BlockingKey::BirthYearFamilyPhonetic)),
    );
    let postal = me
        .postal
        .as_deref()
        .filter(|_| configured(BlockingKey::PostalCodeBirthDate));
    let shared: &[IdentifierKey] = if configured(BlockingKey::SharedIdentifier) {
        &me.local
    } else {
        &[]
    };
    if phonetic == PhoneticBinds::default() && postal.is_none() && shared.is_empty() {
        return Ok(Vec::new());
    }
    let (domains, hmacs) = split(shared);
    let rows: Vec<OtherRow<i64>> = sqlx::query_as(FEED_BY_KEYS)
        .bind(phonetic.narrow)
        .bind(phonetic.month)
        .bind(phonetic.initial)
        .bind(phonetic.whole)
        .bind(postal)
        .bind(&domains)
        .bind(&hmacs)
        .bind(me.record.uuid())
        .bind(survivor.uuid())
        .fetch_all(&mut *connection)
        .await
        .map_err(store)?;
    others(rows, Head::Unread, me)
}

/// Reads each row's scoring features and the identifiers its head carries
/// in the `local` domains of `me` into an [`Other`], whose head `head`
/// gives from the row's second column.
fn others<H>(
    rows: Vec<OtherRow<H>>,
    head: impl Fn(H) -> Head,
    me: &Me<'_>,
) -> Result<Vec<Other>, FeedError> {
    rows.into_iter()
        .map(|(record, given, person, stored, stored_version, keys)| {
            let local = carried_keys(keys.as_deref(), &me.local_domains)
                .map_err(|error| FeedError::Store(crate::store::StoreError::Seal(error)))?;
            let subject = features::decode(stored.as_deref(), stored_version, local)
                .map_err(|error| FeedError::Store(error.into()))?;
            Ok(Other {
                record: RecordId::from_uuid(record),
                head: head(given),
                person: PersonId::from_uuid(person),
                subject,
            })
        })
        .collect()
}

/// Splits `keys` into the domain and HMAC arrays a statement binds.
pub(super) fn split(keys: &[IdentifierKey]) -> (Vec<Uuid>, Vec<Vec<u8>>) {
    keys.iter()
        .map(|key| (key.domain(), key.hmac().to_vec()))
        .unzip()
}
