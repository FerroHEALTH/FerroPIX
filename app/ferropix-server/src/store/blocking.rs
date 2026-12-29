// SPDX-FileCopyrightText: Cadasto B.V.
// SPDX-License-Identifier: BUSL-1.1

//! The blocking reads: the current records that carry a text blocking key.
//!
//! The two text keys of `docs/architecture.md` §5.2 live in `record_block`,
//! one row per record written by the statement that moves its head, so each
//! read is one probe of the key's index and touches only the heads that
//! carry the key, whatever the history behind them. The same row holds the
//! head's scoring features ([`crate::matching::features`]), so no read
//! reaches a version's demographics. The feed weighs a version against
//! records in other persons; an ITI-119 match reads every record of an
//! unretired domain. Each read also carries the identifiers the head of
//! each record it finds holds, which the scorer compares in `local`
//! domains. Both read them, the person, the record's flags and, for
//! ITI-119, its domain from the block row alone, with no read of the record
//! (#1021, #1017). No specification governs the blocking: our own design.

use std::collections::BTreeSet;

use uuid::Uuid;

use crate::matching::blocking::Phonetic;
use crate::matching::subject::IdentifierKey;
use crate::store::seal::SealError;

/// The columns the feed's blocking read takes of each head's block row
/// `b`: id, the transaction that wrote the row version read, person,
/// scoring features and their version, and the keys of every identifier the
/// head carries.
macro_rules! feed_columns {
    () => {
        "SELECT b.record_id AS id, b.xmin::text::bigint AS written_by, b.person_id, b.features,
                b.features_version, b.carried"
    };
}

/// The block rows `b` of the phonetic block `$block` that agree with the
/// birth month `$month` or the given-name initial `$initial`, or lack
/// either.
///
/// Each side is one array probe of `record_block_phonetic_idx`, which keeps
/// an absent month as `0` and an absent initial as `''`, so the planner can
/// join the two bitmaps and fetch only the rows they return (#1115).
macro_rules! narrow {
    ($block:literal, $month:literal, $initial:literal) => {
        concat!(
            "b.block_phonetic = ",
            $block,
            " AND (coalesce(b.block_month, 0::smallint) = ANY(ARRAY[",
            $month,
            ", 0::smallint]) OR coalesce(b.block_initial, '') = ANY(ARRAY[",
            $initial,
            ", '']))"
        )
    };
}

/// The heads whose key `$column` is `$value`, in a person other than
/// `$person` and other than `$record`, active and not removed: one index
/// probe of the key and one block row a record (#1021). The head version
/// stays on the record, which every revision writes anyway, so a revision
/// that changes nothing the block row holds leaves the row unwritten; the
/// candidates statement reads it for the pairs it writes.
macro_rules! feed_heads {
    ($column:literal, $value:literal, $record:literal, $person:literal) => {
        $crate::store::blocking::feed_where!(
            concat!("b.", $column, " = ", $value),
            $record,
            $person
        )
    };
}

/// The heads whose block row meets `$condition`, in a person other than
/// `$person`, which may be null, and other than `$record`, active and not
/// removed.
macro_rules! feed_where {
    ($condition:expr, $record:literal, $person:literal) => {
        concat!(
            $crate::store::blocking::feed_columns!(),
            "
             FROM pix.record_block b
             WHERE ",
            $condition,
            " AND b.record_id <> ",
            $record,
            " AND b.person_id IS DISTINCT FROM ",
            $person,
            " AND b.person_id IS NOT NULL AND b.active AND NOT b.removed"
        )
    };
}

/// The current records in a person other than `$person`, other than
/// `$record`, whose head carries one of the local identifiers `($domains,
/// $hmacs)`, read as [`feed_heads`] reads them.
///
/// The identifier's own rows leave `$record` out before the joins: the
/// planner does not carry an inequality across a join, and a revision's own
/// record carries its identifiers in every version (#1021).
macro_rules! feed_shared {
    ($domains:literal, $hmacs:literal, $record:literal, $person:literal) => {
        concat!(
            $crate::store::blocking::feed_columns!(),
            "
             FROM pix.carried_identifier c
             JOIN pix.source_record r ON r.id = c.record_id AND r.head_version = c.version
             JOIN pix.record_block b ON b.record_id = r.id
             WHERE (c.domain_id, c.identifier_hmac) IN (SELECT * FROM unnest(",
            $domains,
            "::uuid[], ",
            $hmacs,
            "::bytea[]))
               AND c.record_id <> ",
            $record,
            " AND b.record_id <> ",
            $record,
            " AND b.person_id IS DISTINCT FROM ",
            $person,
            " AND b.person_id IS NOT NULL AND b.active AND NOT b.removed"
        )
    };
}

/// Every record that shares a blocking key with a version, other than
/// `$record`, in a person other than `$person`: the heads of the phonetic
/// block `$narrow` narrowed by the month `$month` or the initial
/// `$initial`, the heads of the whole phonetic block `$whole`, the heads
/// whose postal key is `$postal`, and the heads that carry one of the local
/// identifiers `($domains, $hmacs)`, each once.
macro_rules! feed_keyed {
    (
        $narrow:literal, $month:literal, $initial:literal, $whole:literal, $postal:literal,
        $domains:literal, $hmacs:literal, $record:literal, $person:literal
    ) => {
        concat!(
            $crate::store::blocking::feed_where!(
                $crate::store::blocking::narrow!($narrow, $month, $initial),
                $record,
                $person
            ),
            " UNION ",
            $crate::store::blocking::feed_heads!("block_phonetic", $whole, $record, $person),
            " UNION ",
            $crate::store::blocking::feed_heads!("block_postal", $postal, $record, $person),
            " UNION ",
            $crate::store::blocking::feed_shared!($domains, $hmacs, $record, $person)
        )
    };
}

/// The feed's read of the other records a version is weighed against, with
/// no order: tier `0` holds each current record in a person, other than
/// `$record`, whose head carries one of the authoritative identifiers
/// `($authoritative, $authoritative_hmacs)`, with its head version, and
/// tier `1` what [`feed_keyed`] reads, with the transaction that wrote the
/// block row version read.
macro_rules! feed_others {
    (
        $narrow:literal, $month:literal, $initial:literal, $whole:literal, $postal:literal,
        $domains:literal, $hmacs:literal, $record:literal, $person:literal,
        $authoritative:literal, $authoritative_hmacs:literal
    ) => {
        concat!(
            "SELECT 0 AS tier, d.* FROM (
                 SELECT DISTINCT ON (b.record_id) b.record_id AS id,
                        r.head_version::bigint AS head, b.person_id, b.features,
                        b.features_version, uuid_send(r.domain_id) || r.identifier_hmac
                            || coalesce(b.carried, ''::bytea) AS carried
                 FROM pix.carried_identifier c
                 JOIN pix.source_record r ON r.id = c.record_id AND r.head_version = c.version
                 JOIN pix.record_block b ON b.record_id = r.id
                 WHERE (c.domain_id, c.identifier_hmac) IN (SELECT * FROM unnest(",
            $authoritative,
            "::uuid[], ",
            $authoritative_hmacs,
            "::bytea[]))
                   AND b.record_id <> ",
            $record,
            " AND b.person_id IS NOT NULL AND b.active AND NOT b.removed
                 ORDER BY b.record_id
             ) d
             UNION ALL
             SELECT 1, k.* FROM (",
            $crate::store::blocking::feed_keyed!(
                $narrow, $month, $initial, $whole, $postal, $domains, $hmacs, $record, $person
            ),
            ") k"
        )
    };
}

pub(crate) use {
    feed_columns, feed_heads, feed_keyed, feed_others, feed_shared, feed_where, narrow,
};

/// ITI-119's read of the heads of unretired domains whose block row meets
/// `$condition`: id, person, scoring features and their version, and the
/// keys of every identifier the head carries, each record read from its
/// block row alone (#1017). It reads the unretired domains once, before the
/// rows (#1115).
macro_rules! match_read {
    ($condition:expr) => {
        concat!(
            "SELECT b.record_id AS id, b.person_id, b.features, b.features_version, b.carried
             FROM pix.record_block b
             WHERE ",
            $condition,
            " AND b.active AND NOT b.removed AND b.person_id IS NOT NULL
               AND b.domain_id = ANY(ARRAY(
                   SELECT d.id FROM pix.identifier_domain d WHERE d.retired_at IS NULL))"
        )
    };
}

/// The feed's read of the phonetic block `$1` narrowed by the month `$2`
/// or the initial `$3`, in another person than `$5` and other than `$4`,
/// which [`FEED_BY_KEYS`] reads as one of its parts.
#[cfg(test)]
const FEED_BY_PHONETIC: &str = feed_where!(narrow!("$1", "$2", "$3"), "$4", "$5");

/// The feed's read of the whole phonetic block `$1`, which [`FEED_BY_KEYS`]
/// reads as one of its parts for a key that lacks its month or initial.
#[cfg(test)]
const FEED_BY_BLOCK: &str = feed_heads!("block_phonetic", "$1", "$2", "$3");

/// The feed's read by the postal key, which [`FEED_BY_KEYS`] reads as one
/// of its parts.
#[cfg(test)]
const FEED_BY_POSTAL: &str = feed_heads!("block_postal", "$1", "$2", "$3");

/// ITI-119's read of the phonetic block `$1` narrowed by the month `$2` or
/// the initial `$3`.
pub const MATCH_BY_PHONETIC: &str = match_read!(narrow!("$1", "$2", "$3"));

/// ITI-119's read of the whole phonetic block `$1`, for an input whose key
/// lacks its month or initial.
pub const MATCH_BY_BLOCK: &str = match_read!("b.block_phonetic = $1");

/// ITI-119's read by the postal key.
pub const MATCH_BY_POSTAL: &str = match_read!("b.block_postal = $1");

/// The rows of tier `1` of [`FEED_OTHERS`], ordered by id.
#[cfg(test)]
pub const FEED_BY_KEYS: &str = concat!(
    feed_keyed!("$1", "$2", "$3", "$4", "$5", "$6", "$7", "$8", "$9"),
    " ORDER BY id"
);

/// The feed's one read of the other records a version is weighed against,
/// tier first and then id.
///
/// Tier `0` holds each current record in a person, other than the
/// version's record `$8`, whose head carries one of the authoritative
/// identifiers `($10, $11)`, with its head version, and the key of its own
/// identifier before those it carries. Tier `1` holds each
/// record that shares a blocking key with the version, in a person other
/// than `$9`, with the transaction that wrote the block row version read.
/// [`PhoneticBinds`] fills `$1` to `$4`, `$5` is the postal key and
/// `($6, $7)` the local identifiers. A null key, or no identifiers, reads
/// nothing by that key, so a revision spends one statement on both tiers
/// (#1078). Each record is read from its head's block row alone (#1021).
pub const FEED_OTHERS: &str = concat!(
    feed_others!(
        "$1", "$2", "$3", "$4", "$5", "$6", "$7", "$8", "$9", "$10", "$11"
    ),
    " ORDER BY tier, id"
);

/// The values a read binds for a phonetic key.
///
/// A narrow key binds its block, month and initial to the narrowed read and
/// nothing to the whole block; a key that lacks its month or initial binds
/// its block to the whole block's read alone (`docs/architecture.md` §5.2).
#[derive(Debug, Default, PartialEq, Eq)]
pub struct PhoneticBinds<'k> {
    /// The narrowed read's block.
    pub narrow: Option<&'k str>,
    /// The narrowed read's month.
    pub month: Option<i16>,
    /// The narrowed read's initial.
    pub initial: Option<String>,
    /// The whole block's read.
    pub whole: Option<&'k str>,
}

impl<'k> PhoneticBinds<'k> {
    /// Returns the values `key` binds.
    #[must_use]
    pub fn of(key: Option<&'k Phonetic>) -> Self {
        match key {
            Some(key) if key.is_narrow() => Self {
                narrow: Some(key.block()),
                month: key.month(),
                initial: key.initial(),
                whole: None,
            },
            Some(key) => Self {
                whole: Some(key.block()),
                ..Self::default()
            },
            None => Self::default(),
        }
    }
}

/// ITI-119's read of the records of unretired domains whose head carries one
/// of the local identifiers `($1, $2)`, each read from its block row as
/// [`MATCH_BY_PHONETIC`] reads it.
pub const MATCH_BY_SHARED: &str =
    "SELECT DISTINCT ON (b.record_id) b.record_id AS id, b.person_id, b.features,
            b.features_version, b.carried
     FROM pix.carried_identifier c
     JOIN pix.source_record r ON r.id = c.record_id AND c.version = r.head_version
     JOIN pix.record_block b ON b.record_id = r.id
     JOIN pix.identifier_domain d ON d.id = b.domain_id
     WHERE (c.domain_id, c.identifier_hmac) IN (SELECT * FROM unnest($1::uuid[], $2::bytea[]))
       AND b.active AND NOT b.removed AND b.person_id IS NOT NULL AND d.retired_at IS NULL
     ORDER BY b.record_id";

/// The records whose head's block row disagrees with what it copies (#1021).
///
/// That is a record with no row, or whose row holds another domain, active
/// flag, removal, open link's person or set of the head's identifiers than
/// the record, its link and its head give, ordered by id. Every writer
/// keeps the row in step, so the read finds none.
pub const STALE_BLOCKS: &str = "SELECT r.id
     FROM pix.source_record r
     LEFT JOIN pix.record_block b ON b.record_id = r.id
     WHERE b.record_id IS NULL
        OR b.domain_id <> r.domain_id
        OR b.active <> r.active
        OR b.removed <> (r.removed_at IS NOT NULL)
        OR b.person_id IS DISTINCT FROM (
               SELECT l.person_id FROM pix.link l
               WHERE l.record_id = r.id AND upper_inf(l.valid))
        OR b.carried IS DISTINCT FROM (
               SELECT string_agg(uuid_send(c.domain_id) || c.identifier_hmac, ''::bytea
                                 ORDER BY c.domain_id, c.identifier_hmac)
               FROM pix.carried_identifier c
               WHERE c.record_id = r.id AND c.version = r.head_version)
     ORDER BY r.id";

/// The bytes a head's block row keeps for the identifiers `keys` its head
/// carries, given ordered by domain and HMAC.
///
/// Each key's domain and HMAC, 48 bytes, follow in turn, or `None` stands
/// for a head that carries none, which [`carried_keys`] reads back.
#[must_use]
pub fn packed_keys<'k>(keys: impl IntoIterator<Item = (Uuid, &'k [u8; 32])>) -> Option<Vec<u8>> {
    let mut packed = Vec::new();
    for (domain, hmac) in keys {
        packed.extend_from_slice(domain.as_bytes());
        packed.extend_from_slice(hmac);
    }
    (!packed.is_empty()).then_some(packed)
}

/// Returns the identifier keys of the 48-byte keys `packed`, null for a record
/// with none, and an error after the last when the bytes are not whole keys.
pub fn unpacked_keys(
    packed: Option<&[u8]>,
) -> impl Iterator<Item = Result<IdentifierKey, SealError>> {
    // A record that carries no identifier has no bytes.
    let (whole, rest) = packed
        .unwrap_or_default()
        .as_chunks::<{ IdentifierKey::PACKED }>();
    whole
        .iter()
        .map(|key| {
            let (domain, hmac) = key.split_first_chunk::<16>().ok_or(SealError::Malformed)?;
            let hmac = hmac.try_into().map_err(|_short| SealError::Malformed)?;
            Ok(IdentifierKey::new(Uuid::from_bytes(*domain), hmac))
        })
        .chain((!rest.is_empty()).then_some(Err(SealError::Malformed)))
}

/// Reads the identifier keys of one row of a read in the `domains` a
/// comparison reads, from its `bytea` of 48-byte keys, null for a record
/// with none, into `carried`, which keeps nothing else.
///
/// A key of another domain is passed over as it is read, so a blocked
/// record's set holds only what the scorer compares (#1078).
///
/// # Errors
///
/// Returns [`SealError::Malformed`] when the bytes are not whole keys.
pub fn carried_keys(
    keys: Option<&[u8]>,
    domains: &BTreeSet<Uuid>,
    carried: &mut BTreeSet<IdentifierKey>,
) -> Result<(), SealError> {
    carried.clear();
    for key in unpacked_keys(keys) {
        let key = key?;
        if domains.contains(&key.domain()) {
            carried.insert(key);
        }
    }
    Ok(())
}

#[cfg(test)]
mod e2e;
#[cfg(test)]
mod oracle;
#[cfg(test)]
mod scattered;

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;

    use super::{carried_keys, packed_keys};
    use crate::matching::subject::IdentifierKey;
    use crate::store::seal::SealError;
    use uuid::Uuid;

    /// The keys `keys` hold in `domains`, read into a set that held a key of
    /// its own before.
    fn read(
        keys: Option<&[u8]>,
        domains: &BTreeSet<Uuid>,
    ) -> Result<BTreeSet<IdentifierKey>, SealError> {
        let mut carried: BTreeSet<IdentifierKey> =
            [IdentifierKey::new(Uuid::from_u128(7), [1_u8; 32])].into();
        carried_keys(keys, domains, &mut carried).map(|()| carried)
    }

    /// The two domains the tests' keys are in.
    fn both() -> BTreeSet<Uuid> {
        [Uuid::from_u128(7), Uuid::from_u128(9)].into()
    }

    #[test]
    fn packed_keys_read_back_and_a_head_with_none_packs_to_nothing() {
        let first = (Uuid::from_u128(7), [3_u8; 32]);
        let second = (Uuid::from_u128(9), [5_u8; 32]);
        let packed =
            packed_keys([(first.0, &first.1), (second.0, &second.1)]).expect("two keys pack");
        assert_eq!(96, packed.len());
        assert_eq!(
            vec![
                IdentifierKey::new(first.0, first.1),
                IdentifierKey::new(second.0, second.1)
            ],
            read(Some(&packed), &both())
                .expect("whole keys")
                .into_iter()
                .collect::<Vec<_>>()
        );
        assert_eq!(None, packed_keys([]));
    }

    #[test]
    fn the_keys_read_back_from_their_bytes() {
        let first = (Uuid::from_u128(7), [3_u8; 32]);
        let second = (Uuid::from_u128(9), [5_u8; 32]);
        let mut bytes = Vec::new();
        for (domain, hmac) in [first, second] {
            bytes.extend_from_slice(domain.as_bytes());
            bytes.extend_from_slice(&hmac);
        }
        let keys = read(Some(&bytes), &both()).expect("whole keys");
        assert_eq!(
            vec![
                IdentifierKey::new(first.0, first.1),
                IdentifierKey::new(second.0, second.1)
            ],
            keys.into_iter().collect::<Vec<_>>()
        );
        assert!(read(None, &both()).expect("none").is_empty());
        assert_eq!(
            vec![IdentifierKey::new(second.0, second.1)],
            read(Some(&bytes), &[second.0].into())
                .expect("whole keys")
                .into_iter()
                .collect::<Vec<_>>(),
            "a key of a domain the comparison does not read is passed over"
        );
    }

    #[test]
    fn bytes_that_are_not_whole_keys_are_refused() {
        assert!(matches!(
            read(Some(&[0_u8; 47]), &both()),
            Err(SealError::Malformed)
        ));
    }
}
