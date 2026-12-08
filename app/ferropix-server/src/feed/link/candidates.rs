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
use crate::store::blocking::{FEED_BY_IDENTIFIER, FEED_BY_KEYS, carried_keys};
use crate::store::record::{PersonId, RecordId};

use super::{Me, Other, store};

/// A row of another record: id, current version, person, scoring features
/// and their version, and its local identifiers' keys.
pub(super) type OtherRow = (
    Uuid,
    i32,
    Uuid,
    Option<String>,
    Option<i16>,
    Option<Vec<u8>>,
);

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
    let rows: Vec<OtherRow> = sqlx::query_as(FEED_BY_IDENTIFIER)
        .bind(&domains)
        .bind(&hmacs)
        .bind(me.record.uuid())
        .fetch_all(&mut *connection)
        .await
        .map_err(store)?;
    others(rows, me)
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
    let phonetic = me
        .phonetic
        .as_deref()
        .filter(|_| configured(BlockingKey::BirthYearFamilyPhonetic));
    let postal = me
        .postal
        .as_deref()
        .filter(|_| configured(BlockingKey::PostalCodeBirthDate));
    let shared: &[IdentifierKey] = if configured(BlockingKey::SharedIdentifier) {
        &me.local
    } else {
        &[]
    };
    if phonetic.is_none() && postal.is_none() && shared.is_empty() {
        return Ok(Vec::new());
    }
    let (domains, hmacs) = split(shared);
    let rows: Vec<OtherRow> = sqlx::query_as(FEED_BY_KEYS)
        .bind(phonetic)
        .bind(postal)
        .bind(&domains)
        .bind(&hmacs)
        .bind(me.record.uuid())
        .bind(survivor.uuid())
        .fetch_all(&mut *connection)
        .await
        .map_err(store)?;
    others(rows, me)
}

/// Reads each row's scoring features and the identifiers its version
/// carries in the `local` domains of `me` into an [`Other`].
pub(super) fn others(rows: Vec<OtherRow>, me: &Me<'_>) -> Result<Vec<Other>, FeedError> {
    rows.into_iter()
        .map(|(record, version, person, stored, stored_version, keys)| {
            let mut local = carried_keys(keys.as_deref())
                .map_err(|error| FeedError::Store(crate::store::StoreError::Seal(error)))?;
            local.retain(|key| me.local_domains.contains(&key.domain()));
            let subject = features::decode(stored.as_deref(), stored_version, local)
                .map_err(|error| FeedError::Store(error.into()))?;
            Ok(Other {
                record: RecordId::from_uuid(record),
                version,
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
