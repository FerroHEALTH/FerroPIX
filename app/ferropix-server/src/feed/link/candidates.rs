// SPDX-FileCopyrightText: Cadasto B.V.
// SPDX-License-Identifier: BUSL-1.1

//! The other records a version is weighed against: those carrying one of
//! its authoritative identifiers, and those sharing a blocking key with
//! it in another person, read in one statement (#1078).

use sqlx::PgConnection;
use uuid::Uuid;

use crate::config::section::matching::BlockingKey;
use crate::feed::{FeedError, Feeder};
use crate::matching::features;
use crate::matching::subject::{IdentifierKey, Subject};
use crate::store::StoreError;
use crate::store::blocking::{FEED_OTHERS, PhoneticBinds, carried_keys};
use crate::store::record::{PersonId, RecordId};

use super::{Head, Me, Other, store};

/// A row of [`FEED_OTHERS`]: tier, id, head version or the transaction that
/// wrote the block row version read, person, scoring features and their
/// version, and the keys of the identifiers its head carries.
type OtherRow = (
    i32,
    Uuid,
    i64,
    Uuid,
    Option<Vec<u8>>,
    Option<i16>,
    Option<Vec<u8>>,
);

/// A record that shares a blocking key with a version, its features not
/// read yet, so a pair graded `certainly-not` reads them into a subject
/// that is reused.
#[derive(Debug)]
pub(super) struct Blocked {
    /// The record.
    pub record: RecordId,
    /// The transaction that wrote the version of its block row read.
    pub written_by: i64,
    /// The person its open link names.
    pub person: PersonId,
    /// Its scoring features and their version.
    features: (Option<Vec<u8>>, Option<i16>),
    /// The keys of the identifiers its head carries.
    keys: Option<Vec<u8>>,
}

impl Blocked {
    /// Reads the record's demographics into `subject`, with the identifiers
    /// its head carries in the `local` domains of `me`.
    pub(super) fn read_into(&self, subject: &mut Subject, me: &Me<'_>) -> Result<(), FeedError> {
        read_into(subject, &self.features, self.keys.as_deref(), me)
    }

    /// Returns the record as an [`Other`] of demographics `subject`.
    pub(super) fn other(&self, subject: Subject) -> Other {
        Other {
            record: self.record,
            head: Head::Unread(self.written_by),
            person: self.person,
            subject,
        }
    }
}

/// What the read of the other records found.
#[derive(Debug, Default)]
pub(super) struct Read {
    /// The records whose current version carries one of the version's
    /// authoritative identifiers, ordered by id.
    pub deterministic: Vec<Other>,
    /// The records in a person other than the version's that share one of
    /// the configured blocking keys with it, each once, ordered by id.
    pub blocked: Vec<Blocked>,
}

/// Reads the records the deterministic tier and the probabilistic tier of
/// `me` weigh, the second in a person other than `current`.
pub(super) async fn read(
    connection: &mut PgConnection,
    feeder: &Feeder,
    me: &Me<'_>,
    current: Option<PersonId>,
) -> Result<Read, FeedError> {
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
    let shared = configured(BlockingKey::SharedIdentifier)
        .then_some(&me.subject.local_identifiers)
        .filter(|keys| !keys.is_empty());
    if me.authoritative.is_empty()
        && phonetic == PhoneticBinds::default()
        && postal.is_none()
        && shared.is_none()
    {
        return Ok(Read::default());
    }
    let (domains, hmacs) = split(shared.into_iter().flatten());
    let (authoritative, authoritative_hmacs) = split(&me.authoritative);
    let rows: Vec<OtherRow> = sqlx::query_as(FEED_OTHERS)
        .bind(phonetic.narrow)
        .bind(phonetic.month)
        .bind(phonetic.initial)
        .bind(phonetic.whole)
        .bind(postal)
        .bind(&domains)
        .bind(&hmacs)
        .bind(me.record.uuid())
        .bind(current.map(PersonId::uuid))
        .bind(&authoritative)
        .bind(&authoritative_hmacs)
        .fetch_all(&mut *connection)
        .await
        .map_err(store)?;
    let mut read = Read {
        deterministic: Vec::new(),
        blocked: Vec::with_capacity(rows.len()),
    };
    for (tier, record, head, person, features, version, keys) in rows {
        let record = RecordId::from_uuid(record);
        let person = PersonId::from_uuid(person);
        if tier == 0 {
            let mut subject = Subject::default();
            read_into(&mut subject, &(features, version), keys.as_deref(), me)?;
            let head = i32::try_from(head)
                .map_err(|_wide| FeedError::Store(StoreError::VersionOverflow))?;
            read.deterministic.push(Other {
                record,
                head: Head::Read(head),
                person,
                subject,
            });
        } else {
            read.blocked.push(Blocked {
                record,
                written_by: head,
                person,
                features: (features, version),
                keys,
            });
        }
    }
    Ok(read)
}

/// Reads the scoring features `features` and the identifier keys `keys` a
/// record's head carries in the `local` domains of `me` into `subject`.
fn read_into(
    subject: &mut Subject,
    features: &(Option<Vec<u8>>, Option<i16>),
    keys: Option<&[u8]>,
    me: &Me<'_>,
) -> Result<(), FeedError> {
    carried_keys(keys, me.local_domains, &mut subject.local_identifiers)
        .map_err(|error| FeedError::Store(StoreError::Seal(error)))?;
    features::decode_into(subject, features.0.as_deref(), features.1)
        .map_err(|error| FeedError::Store(error.into()))
}

/// Splits `keys` into the domain and HMAC arrays a statement binds.
fn split<'k>(keys: impl IntoIterator<Item = &'k IdentifierKey>) -> (Vec<Uuid>, Vec<&'k [u8]>) {
    keys.into_iter()
        .map(|key| (key.domain(), key.hmac().as_slice()))
        .unzip()
}
