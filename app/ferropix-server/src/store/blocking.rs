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
//! domains. The feed reads them, the person and the record's flags from the
//! block row alone, with no read of the record (#1021); ITI-119 reads the
//! record, its link and its identifiers beside it, by one probe over all
//! of them. No specification governs the blocking: our own design.

use std::collections::BTreeSet;

use uuid::Uuid;

use crate::matching::subject::IdentifierKey;
use crate::store::seal::SealError;

/// The read `$inner` of records (with `id` and `head_version` among its
/// columns) answered as `$columns` of each record beside the identifiers
/// its head carries in `local` domains, each as its domain's 16 bytes and
/// its 32-byte HMAC in one `bytea` (null for a record with none), then
/// `$tail`. The identifiers are read by one index scan
/// over every record found, as `= ANY` of an array.
macro_rules! with_local_keys {
    ($inner:expr, $columns:literal, $tail:literal) => {
        concat!(
            "WITH f AS MATERIALIZED (",
            $inner,
            "), k AS (
                 SELECT i.record_id,
                        string_agg(uuid_send(i.domain_id) || i.identifier_hmac, ''::bytea) AS keys
                 FROM pix.carried_identifier i
                 JOIN f ON f.id = i.record_id AND f.head_version = i.version
                 JOIN pix.identifier_domain d ON d.id = i.domain_id AND d.kind = 'local'
                 WHERE i.record_id = ANY (ARRAY(SELECT f.id FROM f))
                 GROUP BY i.record_id
             )
             SELECT ",
            $columns,
            ", k.keys
             FROM f LEFT JOIN k ON k.record_id = f.id ",
            $tail
        )
    };
}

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

/// The heads whose key `$column` is `$value`, in another person than
/// `$survivor` and other than `$record`, active, not removed and in a
/// person: one index probe of the key and one block row a record (#1021).
/// The head version stays on the record, which every revision writes anyway,
/// so a revision that changes nothing the block row holds leaves the row
/// unwritten; the candidates statement reads it for the pairs it writes.
macro_rules! feed_heads {
    ($column:literal, $value:literal, $record:literal, $survivor:literal) => {
        concat!(
            feed_columns!(),
            "
             FROM pix.record_block b
             WHERE b.",
            $column,
            " = ",
            $value,
            " AND b.record_id <> ",
            $record,
            " AND b.person_id <> ",
            $survivor,
            " AND b.active AND NOT b.removed"
        )
    };
}

/// The current records in another person than `$survivor`, other than
/// `$record`, whose head carries one of the local identifiers `($domains,
/// $hmacs)`, read as [`feed_heads`] reads them.
macro_rules! feed_shared {
    ($domains:literal, $hmacs:literal, $record:literal, $survivor:literal) => {
        concat!(
            feed_columns!(),
            "
             FROM pix.carried_identifier c
             JOIN pix.source_record r ON r.id = c.record_id AND r.head_version = c.version
             JOIN pix.record_block b ON b.record_id = r.id
             WHERE (c.domain_id, c.identifier_hmac) IN (SELECT * FROM unnest(",
            $domains,
            "::uuid[], ",
            $hmacs,
            "::bytea[]))
               AND b.record_id <> ",
            $record,
            " AND b.person_id <> ",
            $survivor,
            " AND b.active AND NOT b.removed"
        )
    };
}

/// ITI-119's read of the heads of unretired domains whose key `$column` is
/// `$1`: id, person, scoring features and their version, each record read as
/// the feed's read reads it.
macro_rules! match_read {
    ($column:literal) => {
        with_local_keys!(
            concat!(
                "SELECT f.id, f.head_version, f.person_id, b.features, b.features_version
             FROM pix.record_block b
             CROSS JOIN LATERAL (
                 SELECT r.id, r.head_version, l.person_id
                 FROM pix.source_record r
                 JOIN pix.link l ON l.record_id = r.id AND upper_inf(l.valid)
                 JOIN pix.identifier_domain d ON d.id = r.domain_id
                 WHERE r.id = b.record_id
                   AND r.active AND r.removed_at IS NULL AND d.retired_at IS NULL
                 LIMIT 1
             ) AS f
             WHERE b.",
                $column,
                " = $1"
            ),
            "f.id, f.person_id, f.features, f.features_version",
            ""
        )
    };
}

/// The feed's read by the phonetic key, `$1`, in another person than `$3`
/// and other than `$2`, which [`FEED_BY_KEYS`] reads as one of its parts.
#[cfg(test)]
const FEED_BY_PHONETIC: &str = feed_heads!("block_phonetic", "$1", "$2", "$3");

/// The feed's read by the postal key, which [`FEED_BY_KEYS`] reads as one
/// of its parts.
#[cfg(test)]
const FEED_BY_POSTAL: &str = feed_heads!("block_postal", "$1", "$2", "$3");

/// ITI-119's read by the phonetic key.
pub const MATCH_BY_PHONETIC: &str = match_read!("block_phonetic");

/// ITI-119's read by the postal key.
pub const MATCH_BY_POSTAL: &str = match_read!("block_postal");

/// The feed's read of the current records in a person, other than `$3`,
/// whose head carries one of the identifiers `($1, $2)`, as [`FEED_BY_KEYS`]
/// reads them, each once and ordered by id.
pub const FEED_BY_IDENTIFIER: &str =
    "SELECT DISTINCT ON (b.record_id) b.record_id AS id, r.head_version, b.person_id,
            b.features, b.features_version, b.carried
     FROM pix.carried_identifier c
     JOIN pix.source_record r ON r.id = c.record_id AND r.head_version = c.version
     JOIN pix.record_block b ON b.record_id = r.id
     WHERE (c.domain_id, c.identifier_hmac) IN (SELECT * FROM unnest($1::uuid[], $2::bytea[]))
       AND b.record_id <> $3 AND b.person_id IS NOT NULL AND b.active AND NOT b.removed
     ORDER BY b.record_id";

/// The feed's one read of every record that shares a blocking key with a
/// version, in another person than `$6` and other than `$5`.
///
/// It reads each record once, ordered by id: the heads whose phonetic key
/// is `$1`, whose postal key is `$2`, and whose head carries one of the
/// local identifiers `($3, $4)`. A null key, or no identifiers, reads
/// nothing by that key, so a revision spends one statement on its blocks
/// and not one a key (#1016). Each record is read from its head's block row
/// alone (#1021).
pub const FEED_BY_KEYS: &str = concat!(
    feed_heads!("block_phonetic", "$1", "$5", "$6"),
    " UNION ",
    feed_heads!("block_postal", "$2", "$5", "$6"),
    " UNION ",
    feed_shared!("$3", "$4", "$5", "$6"),
    " ORDER BY id"
);

/// ITI-119's read of the records of unretired domains whose head carries one
/// of the local identifiers `($1, $2)`.
pub const MATCH_BY_SHARED: &str = with_local_keys!(
    "SELECT DISTINCT r.id, r.head_version, l.person_id, b.features, b.features_version
     FROM pix.carried_identifier c
     JOIN pix.source_record r ON r.id = c.record_id AND c.version = r.head_version
     JOIN pix.record_block b ON b.record_id = r.id
     JOIN pix.link l ON l.record_id = r.id AND upper_inf(l.valid)
     JOIN pix.identifier_domain rd ON rd.id = r.domain_id
     WHERE (c.domain_id, c.identifier_hmac) IN (SELECT * FROM unnest($1::uuid[], $2::bytea[]))
       AND r.active AND r.removed_at IS NULL AND rd.retired_at IS NULL",
    "f.id, f.person_id, f.features, f.features_version",
    ""
);

/// The records whose head's block row disagrees with what it copies (#1021).
///
/// That is a record with no row, or whose row holds another active flag,
/// removal, open link's person or set of the head's identifiers than the
/// record, its link and its head give, ordered by id. Every writer
/// keeps the row in step, so the read finds none.
pub const STALE_BLOCKS: &str = "SELECT r.id
     FROM pix.source_record r
     LEFT JOIN pix.record_block b ON b.record_id = r.id
     WHERE b.record_id IS NULL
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

/// The local identifier keys of one row of a read, from its `bytea` of
/// 48-byte keys, null for a record with none.
///
/// # Errors
///
/// Returns [`SealError::Malformed`] when the bytes are not whole keys.
pub fn carried_keys(keys: Option<&[u8]>) -> Result<BTreeSet<IdentifierKey>, SealError> {
    // A record with no local identifiers has no bytes.
    let keys = keys.unwrap_or_default();
    let (whole, rest) = keys.as_chunks::<48>();
    if !rest.is_empty() {
        return Err(SealError::Malformed);
    }
    whole
        .iter()
        .map(|key| {
            let (domain, hmac) = key.split_first_chunk::<16>().ok_or(SealError::Malformed)?;
            let hmac: [u8; 32] = (*hmac).try_into().map_err(|_short| SealError::Malformed)?;
            Ok(IdentifierKey::new(Uuid::from_bytes(*domain), hmac))
        })
        .collect()
}

#[cfg(test)]
mod e2e;
#[cfg(test)]
mod oracle;

#[cfg(test)]
mod tests {
    use super::{carried_keys, packed_keys};
    use crate::matching::subject::IdentifierKey;
    use crate::store::seal::SealError;
    use uuid::Uuid;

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
            carried_keys(Some(&packed))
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
        let keys = carried_keys(Some(&bytes)).expect("whole keys");
        assert_eq!(
            vec![
                IdentifierKey::new(first.0, first.1),
                IdentifierKey::new(second.0, second.1)
            ],
            keys.into_iter().collect::<Vec<_>>()
        );
        assert!(carried_keys(None).expect("none").is_empty());
    }

    #[test]
    fn bytes_that_are_not_whole_keys_are_refused() {
        assert!(matches!(
            carried_keys(Some(&[0_u8; 47])),
            Err(SealError::Malformed)
        ));
    }
}
