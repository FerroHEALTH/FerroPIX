// SPDX-FileCopyrightText: Cadasto B.V.
// SPDX-License-Identifier: BUSL-1.1

//! The identifiers an ADT^A40 states of the patient who survives, and how an
//! undo of the merge takes them back (`docs/architecture.md` §4.3).
//!
//! ITI TF-2 §3.8.4.2.2.4: "The PID and PV1 segments contain the dominant
//! patient information, including patient identifier". So a number of PID-3
//! the surviving record does not hold becomes one of its numbers, in a version
//! of its own with the demographics it had. The list is added to and never
//! replaced, since an A40 changes no other information (§3.8.4.2.2). A number
//! that would give the patient a second one where a person has one is declined,
//! and so is every number when a newer message stated the list. How the
//! numbers are added, declined and taken back is our own design.

use fhir_types::r4::patient::Patient;
use sqlx::PgConnection;
use uuid::Uuid;

use crate::feed::attempt::{current, local_keys};
use crate::feed::change::{Part, Stated, complete};
use crate::feed::write::{self, Carried, Locked, Version};
use crate::feed::{Context, FeedError};
use crate::matching::subject::Subject;
use crate::store::record::{Blocks, Domain, DomainId, RecordId};
use crate::store::seal::Sealer;
use crate::store::{Store, StoreError, demographics};

/// What the message of a merge states of the patient who survives.
#[derive(Debug, Clone)]
pub struct Survivor {
    /// The identifiers beside the one of the merge, on a `Patient` that holds
    /// nothing else.
    pub identifiers: Patient,
    /// When the event was.
    pub at: Option<jiff::Timestamp>,
}

/// An identifier the surviving record did not take: its domain, and the HMAC
/// of the domain and the value.
pub type Declined = (DomainId, [u8; 32]);

/// Gives the locked record `kept` those of `stated`, the identifiers a message
/// of an event at `at` states of it, that it does not hold, and returns the
/// ones it declines.
pub(super) async fn give(
    connection: &mut PgConnection,
    keys: &Sealer,
    kept: &Locked,
    (stated, at): (&[Carried], Option<jiff::Timestamp>),
    domains: &[Domain],
    context: &Context,
) -> Result<Vec<Declined>, FeedError> {
    let (_, mut numbers, _) = current(&mut *connection, keys, kept.id, domains).await?;
    let same = |a: &Carried, b: &Carried| a.domain == b.domain && a.hmac == b.hmac;
    let missing: Vec<&Carried> = stated
        .iter()
        .filter(|number| !numbers.iter().any(|has| same(has, number)))
        .collect();
    if missing.is_empty() {
        return Ok(Vec::new());
    }
    let head = write::head(&mut *connection, kept)
        .await?
        .ok_or(FeedError::Contention)?;
    let claim = Stated {
        parts: [Part::Identifiers].into_iter().collect(),
        at,
        late: false,
        names: None,
        home_numbers: None,
        dead: false,
        multiple: false,
    };
    let applied = match &head.stated {
        Some(before) if claim.needs_history(before) => {
            write::history(&mut *connection, kept.id).await?
        }
        before => before.iter().copied().collect(),
    };
    let claim = claim.take(&applied);
    let newest = claim.parts.has(Part::Identifiers);
    let single = |domain: DomainId| domains.iter().any(|d| d.id == domain && d.single);
    let mut declined = Vec::new();
    let before = numbers.len();
    for number in missing {
        let second =
            single(number.domain) && numbers.iter().any(|other| other.domain == number.domain);
        if newest && !second {
            numbers.push(number.clone());
        } else {
            declined.push((number.domain, number.hmac));
        }
    }
    if numbers.len() == before {
        return Ok(declined);
    }
    numbers.sort_by_key(|number| (number.domain, number.hmac));
    let patient = demographics::patient(&head.demographics)?;
    let next = complete(patient, head.stated.as_ref(), &Patient::default(), claim);
    let version = (next.patient.as_ref(), Some(next.stated));
    relist(connection, keys, kept, version, &numbers, context).await?;
    Ok(declined)
}

/// Writes the next version of `kept` with the demographics it has, `patient`,
/// and the identifiers `carried`.
async fn relist(
    connection: &mut PgConnection,
    keys: &Sealer,
    kept: &Locked,
    (patient, stated): (&Patient, Option<Stated>),
    carried: &[Carried],
    context: &Context,
) -> Result<(), FeedError> {
    let subject = Subject::from_patient(patient, local_keys(carried));
    let version = Version {
        record: kept,
        demographics: &demographics::stored(patient)?,
        blocks: &Blocks::of(&subject)?,
        carried,
        action: None,
        stated,
        unchanged: Some(true),
    };
    write::add_version(connection, keys, version, context, None).await?;
    Ok(())
}

/// The version a merge message wrote of the record that survived it, with that
/// record's head, `$1` naming the merge.
///
/// The merge and the version are of one transaction, and so of one time. An
/// ITI-93 message can revise and merge in one transaction, which an ADT^A40
/// cannot, so the version is one of the v2 channel that states a part.
const GIVEN: &str = "SELECT DISTINCT r.id, v.version, r.head_version
     FROM pix.merge m
     JOIN pix.merge_effect e ON e.merge_id = m.id AND e.replaced_by IS NOT NULL
     JOIN pix.source_record r ON r.id = e.replaced_by AND r.active AND r.removed_at IS NULL
     JOIN pix.source_record_version v ON v.record_id = r.id AND v.received_at = m.made_at
     WHERE m.id = $1 AND v.version > 1 AND v.channel = 'v2' AND v.stated IS NOT NULL";

/// What each version of the record `$1` after `$2` keeps of its message,
/// leaving out the versions a merge of the record or its undo wrote.
const SINCE: &str = "SELECT v.stated FROM pix.source_record_version v
     WHERE v.record_id = $1 AND v.version > $2
       AND NOT EXISTS (
           SELECT 1 FROM pix.merge_effect e JOIN pix.merge m ON m.id = e.merge_id
           WHERE e.record_id = v.record_id AND v.received_at IN (m.made_at, m.reverted_at))";

/// Takes back from the record that survived `merge` the identifiers the message
/// of the merge gave it, unless its Source has stated its list since.
///
/// The caller holds the record.
pub(super) async fn take_back(
    connection: &mut PgConnection,
    store: &Store,
    merge: Uuid,
    context: &Context,
) -> Result<(), FeedError> {
    let given: Option<(Uuid, i32, i32)> = sqlx::query_as(GIVEN)
        .bind(merge)
        .fetch_optional(&mut *connection)
        .await
        .map_err(StoreError::from)?;
    let Some((record, version, head)) = given else {
        return Ok(());
    };
    let since: Vec<Option<Vec<u8>>> = sqlx::query_scalar(SINCE)
        .bind(record)
        .bind(version)
        .fetch_all(&mut *connection)
        .await
        .map_err(StoreError::from)?;
    let listed = |stated: &Option<Vec<u8>>| {
        stated
            .as_deref()
            .and_then(Stated::unpack)
            .is_none_or(|stated| stated.parts.has(Part::Identifiers))
    };
    if since.iter().any(listed) {
        return Ok(());
    }
    let added: Vec<(Uuid, Vec<u8>)> = sqlx::query_as(
        "SELECT domain_id, identifier_hmac FROM pix.carried_identifier
         WHERE record_id = $1 AND version = $2
         EXCEPT
         SELECT domain_id, identifier_hmac FROM pix.carried_identifier
         WHERE record_id = $1 AND version = $2 - 1",
    )
    .bind(record)
    .bind(version)
    .fetch_all(&mut *connection)
    .await
    .map_err(StoreError::from)?;
    let kept = Locked {
        id: RecordId::from_uuid(record),
        created: false,
        head,
        active: true,
        removed: false,
        person: None,
    };
    let keys = store.sealer();
    let domains = crate::store::record::domains(&mut *connection).await?;
    let (_, mut numbers, _) = current(&mut *connection, keys, kept.id, &domains).await?;
    numbers.retain(|number| {
        !added
            .iter()
            .any(|(domain, hmac)| *domain == number.domain.uuid() && *hmac == number.hmac)
    });
    let latest = write::head(&mut *connection, &kept)
        .await?
        .ok_or(FeedError::Contention)?;
    let patient = demographics::patient(&latest.demographics)?;
    let version = (&patient, latest.stated);
    relist(connection, keys, &kept, version, &numbers, context).await
}
