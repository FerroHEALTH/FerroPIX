// SPDX-FileCopyrightText: Cadasto B.V.
// SPDX-License-Identifier: BUSL-1.1

//! The other records a version is weighed against: those carrying one of
//! its authoritative identifiers, and those sharing a blocking key with
//! it in another person, read in one statement (#1078).

use std::fmt;

use sqlx::postgres::{PgArguments, PgRow};
use sqlx::query::Query;
use sqlx::{FromRow as _, PgConnection, Postgres};
use uuid::Uuid;

use crate::config::section::matching::BlockingKey;
use crate::feed::{FeedError, Feeder};
use crate::matching::features;
use crate::matching::subject::{IdentifierKey, Subject};
use crate::store::StoreError;
use crate::store::blocking::{FEED_OTHERS, PhoneticBinds, carried_keys, unpacked_keys};
use crate::store::held;
use crate::store::record::{PersonId, RecordId};
use crate::store::seal::SealError;

use super::{Head, Me, Other, Own, store};

/// A row of [`FEED_OTHERS`]: tier, id, head version or the transaction that
/// wrote the block row version read, person, scoring features and their
/// version, and the keys of the identifiers its head carries, in tier `0` after
/// that of its own.
///
/// The features and the keys are read where the row holds them, so scoring a block copies
/// neither.
type OtherRow<'r> = (
    i32,
    Uuid,
    i64,
    Uuid,
    Option<&'r [u8]>,
    Option<i16>,
    Option<&'r [u8]>,
);

/// A record that shares a blocking key with a version, its features not
/// read yet, so a pair graded `certainly-not` reads them into a subject
/// that is reused.
pub(in crate::feed) struct Blocked {
    /// The record.
    pub record: RecordId,
    /// The transaction that wrote the version of its block row read.
    pub written_by: i64,
    /// The person its open link names.
    pub person: PersonId,
    /// The row it was read in, with its scoring features and the keys of the identifiers
    /// its head carries.
    row: PgRow,
}

impl fmt::Debug for Blocked {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Blocked")
            .field("record", &self.record)
            .field("person", &self.person)
            .finish_non_exhaustive()
    }
}

impl Blocked {
    /// Reads the record's demographics into `subject`, with the identifiers
    /// its head carries in the `local` domains of `me`.
    pub(super) fn read_into(&self, subject: &mut Subject, me: &Me<'_>) -> Result<(), FeedError> {
        let (.., features, version, keys) = OtherRow::from_row(&self.row).map_err(store)?;
        read_into(subject, (features, version), keys, me)
    }

    /// Returns the record as an [`Other`] of demographics `subject`, compared
    /// with `me`.
    pub(super) fn other(&self, subject: Subject, me: &Me<'_>) -> Result<Other, FeedError> {
        let (.., keys) = OtherRow::from_row(&self.row).map_err(store)?;
        Ok(Other {
            record: self.record,
            head: Head::Unread(self.written_by),
            person: self.person,
            subject,
            contradicts: contradicts(keys, me)?,
            shares: Vec::new(),
            own: Own::Unsaid,
        })
    }
}

/// What the read of the other records found.
#[derive(Debug, Default)]
pub(in crate::feed) struct Read {
    /// The records whose current version carries one of the version's
    /// authoritative identifiers, ordered by id.
    pub(super) deterministic: Vec<Other>,
    /// The records in a person other than the version's that share one of
    /// the configured blocking keys with it, each once, ordered by id.
    pub(super) blocked: Vec<Blocked>,
}

/// The values [`FEED_OTHERS`] binds for a version, `$1` to `$11`.
#[derive(Debug)]
pub(in crate::feed) struct Binds<'m> {
    /// The phonetic key's values.
    phonetic: PhoneticBinds<'m>,
    /// The postal key.
    postal: Option<&'m str>,
    /// The domains of the local identifiers it blocks on.
    domains: Vec<Uuid>,
    /// Their HMACs.
    hmacs: Vec<&'m [u8]>,
    /// The version's record.
    record: Uuid,
    /// The person whose records the blocking read leaves out.
    person: Option<Uuid>,
    /// The domains of its authoritative identifiers.
    authoritative: Vec<Uuid>,
    /// Their HMACs.
    authoritative_hmacs: Vec<&'m [u8]>,
}

impl<'m> Binds<'m> {
    /// Returns what the read of the records the deterministic tier and the
    /// probabilistic tier of `me` weigh binds, the second in a person other
    /// than `current`, or `None` when `me` has no key to read by.
    pub(in crate::feed) fn of(
        feeder: &Feeder,
        me: &'m Me<'_>,
        current: Option<PersonId>,
    ) -> Option<Self> {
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
            return None;
        }
        let (domains, hmacs) = split(shared.into_iter().flatten());
        let (authoritative, authoritative_hmacs) = split(&me.authoritative);
        Some(Self {
            phonetic,
            postal,
            domains,
            hmacs,
            record: me.record.uuid(),
            person: current.map(PersonId::uuid),
            authoritative,
            authoritative_hmacs,
        })
    }

    /// Binds the values to `query`, in the order of [`FEED_OTHERS`].
    pub(in crate::feed) fn bind<'q>(
        &'q self,
        query: Query<'q, Postgres, PgArguments>,
    ) -> Query<'q, Postgres, PgArguments> {
        query
            .bind(self.phonetic.narrow)
            .bind(self.phonetic.month)
            .bind(self.phonetic.initial.as_deref())
            .bind(self.phonetic.whole)
            .bind(self.postal)
            .bind(&self.domains)
            .bind(&self.hmacs)
            .bind(self.record)
            .bind(self.person)
            .bind(&self.authoritative)
            .bind(&self.authoritative_hmacs)
    }
}

/// Reads the records the deterministic tier and the probabilistic tier of
/// `me` weigh, the second in a person other than `current`.
pub(super) async fn read(
    connection: &mut PgConnection,
    feeder: &Feeder,
    me: &Me<'_>,
    current: Option<PersonId>,
) -> Result<Read, FeedError> {
    let Some(binds) = Binds::of(feeder, me, current) else {
        return Ok(Read::default());
    };
    let rows = binds
        .bind(sqlx::query(FEED_OTHERS))
        .fetch_all(&mut *connection)
        .await
        .map_err(store)?;
    others(rows.into_iter(), me)
}

/// Reads `rows`, each in the shape of a row of [`FEED_OTHERS`], for `me`.
///
/// # Errors
/// Returns [`FeedError::Store`] when a row does not read.
pub(in crate::feed) fn others(
    rows: impl ExactSizeIterator<Item = PgRow>,
    me: &Me<'_>,
) -> Result<Read, FeedError> {
    let mut read = Read {
        deterministic: Vec::new(),
        blocked: Vec::with_capacity(rows.len()),
    };
    for row in rows {
        let (tier, record, head, person, features, version, keys) =
            OtherRow::from_row(&row).map_err(store)?;
        let record = RecordId::from_uuid(record);
        let person = PersonId::from_uuid(person);
        if tier == 0 {
            let (own, keys) = own_first(keys)?;
            let mut subject = Subject::default();
            read_into(&mut subject, (features, version), keys, me)?;
            let own = whose(own, keys, me)?;
            let head = i32::try_from(head)
                .map_err(|_wide| FeedError::Store(StoreError::VersionOverflow))?;
            read.deterministic.push(Other {
                record,
                head: Head::Read(head),
                person,
                subject,
                contradicts: contradicts(keys, me)?,
                shares: shares(keys, me)?,
                own,
            });
        } else {
            read.blocked.push(Blocked {
                record,
                written_by: head,
                person,
                row,
            });
        }
    }
    Ok(read)
}

/// Lets each of `others` that contradicted `me` by a number that is over pass.
///
/// The rows of [`FEED_OTHERS`] hold the numbers as they were last written, and the pass of
/// [`crate::feed::ended`] writes a change after its moment. Those that contradict are
/// read again as they are now, so a feed with none pays no statement. A number that
/// began and contradicts is found with the locks of the merge, over every record.
///
/// # Errors
/// Returns [`FeedError::Store`] when the statement fails or stored keys do not read.
pub(super) async fn contradict_now(
    connection: &mut PgConnection,
    me: &Me<'_>,
    others: impl Iterator<Item = &mut Other>,
) -> Result<(), FeedError> {
    let mut others: Vec<&mut Other> = others.filter(|other| other.contradicts).collect();
    if others.is_empty() {
        return Ok(());
    }
    let records: Vec<Uuid> = others.iter().map(|other| other.record.uuid()).collect();
    let carried = held::carried_by(connection, &records).await?;
    for other in &mut others {
        let keys = carried.get(&other.record.uuid()).and_then(Option::as_deref);
        other.contradicts = contradicts(keys, me)?;
    }
    Ok(())
}

/// Reads the scoring features `features` and the identifier keys `keys` a
/// record's head carries in the `local` domains of `me` into `subject`.
fn read_into(
    subject: &mut Subject,
    (features, version): (Option<&[u8]>, Option<i16>),
    keys: Option<&[u8]>,
    me: &Me<'_>,
) -> Result<(), FeedError> {
    carried_keys(keys, me.local_domains, &mut subject.local_identifiers)
        .map_err(|error| FeedError::Store(StoreError::Seal(error)))?;
    features::decode_into(subject, features, version)
        .map_err(|error| FeedError::Store(error.into()))
}

/// Splits the packed keys `keys` of a row of tier `0` into that of the record's own
/// identifier and those its head carries.
fn own_first(keys: Option<&[u8]>) -> Result<(IdentifierKey, Option<&[u8]>), FeedError> {
    let own = unpacked_keys(keys)
        .next()
        .unwrap_or(Err(SealError::Malformed))
        .map_err(StoreError::Seal)?;
    Ok((own, keys.and_then(|keys| keys.get(IdentifierKey::PACKED..))))
}

/// Returns what `own`, the own identifier of another record, and the packed keys `keys` that
/// record carries say beside the numbers of `me`. When one carries that of the other, the one
/// Source then says which patient of the other it means, as a laboratory does with the
/// hospital's number.
///
/// Another number both carry says less: it may be the mother's.
fn whose(own: IdentifierKey, keys: Option<&[u8]>, me: &Me<'_>) -> Result<Own, FeedError> {
    let mut said = Own::Unsaid;
    for mine in me.subject.local_identifiers.iter().chain(&me.authoritative) {
        if *mine == own {
            return Ok(Own::Theirs);
        }
        if mine.domain() == own.domain() {
            said = Own::Another;
        }
    }
    for theirs in unpacked_keys(keys) {
        if me.own == Some(theirs.map_err(StoreError::Seal)?) {
            return Ok(Own::Mine);
        }
    }
    Ok(said)
}

/// Returns the authoritative identifiers of `me` among the packed keys `keys`.
fn shares(keys: Option<&[u8]>, me: &Me<'_>) -> Result<Vec<IdentifierKey>, FeedError> {
    let mut shared = Vec::new();
    for theirs in unpacked_keys(keys) {
        let theirs = theirs.map_err(StoreError::Seal)?;
        if me.authoritative.contains(&theirs) {
            shared.push(theirs);
        }
    }
    Ok(shared)
}

/// Returns whether one of the packed keys `keys` a record's head carries is
/// another identifier than `me` holds in a domain that gives a person one, a
/// number many persons hold aside.
fn contradicts(keys: Option<&[u8]>, me: &Me<'_>) -> Result<bool, FeedError> {
    for theirs in unpacked_keys(keys) {
        let theirs = theirs.map_err(StoreError::Seal)?;
        if me.numbers.names_one(&theirs) && me.single().any(|mine| mine.contradicts(&theirs)) {
            return Ok(true);
        }
    }
    Ok(false)
}

/// Splits `keys` into the domain and HMAC arrays a statement binds.
fn split<'k>(keys: impl IntoIterator<Item = &'k IdentifierKey>) -> (Vec<Uuid>, Vec<&'k [u8]>) {
    keys.into_iter()
        .map(|key| (key.domain(), key.hmac().as_slice()))
        .unzip()
}
