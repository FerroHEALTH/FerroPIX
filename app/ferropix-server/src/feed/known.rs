// SPDX-FileCopyrightText: Cadasto B.V.
// SPDX-License-Identifier: BUSL-1.1

//! A message taken as known: it repeats a patient of whom no given name or no full birth date is
//! known, under a number that had another holder or was removed once (#1417, #1433).
//!
//! Nothing says that it is about that patient, so nothing of it is stored: no day of the number,
//! no other number, no death and no confidentiality. What it states of these and is not held is
//! told to its Source. A record that was removed comes back by a message that
//! states nothing beside what is held. No specification governs this: our own design.

use std::sync::Arc;

use fhir_types::r4::patient::Patient;
use sqlx::PgConnection;
use uuid::Uuid;

use crate::feed::attempt::{Identity, current};
use crate::feed::gained::Declined;
use crate::feed::untaken::Why;
use crate::feed::whose::little::Death;
use crate::feed::whose::periods::Periods;
use crate::feed::write::{self, Carried, Locked, Valid};
use crate::feed::{Action, Applied, Context, FeedError, Feeder, ended};
use crate::store::StoreError;
use crate::store::label;
use crate::store::record::{Domains, RecordId};

/// What a message that was taken as known states beside the identifiers and is not held.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Known {
    /// Whether it states a death, or that there is none, that is not held.
    pub death: bool,
    /// Whether it states another confidentiality than the one held.
    pub confidentiality: bool,
}

impl Applied {
    /// Whether the message, which was taken as known, states something that is not held.
    pub(super) fn says_more(&self) -> bool {
        let known = self
            .known
            .is_some_and(|all| all.death || all.confidentiality);
        known || self.period.is_some() || !self.declined.is_empty()
    }
}

impl Feeder {
    /// Returns the answer to the message `patient` under `identity`, which states `periods` of the
    /// number and `death`, and is taken as known of `record`. It writes nothing.
    pub(super) async fn known(
        &self,
        connection: &mut PgConnection,
        (record, death): (&Locked, Death),
        (patient, periods): (&Patient, Option<&Periods>),
        (domains, identity): (&Arc<Domains>, &Identity),
        context: &Context,
    ) -> Result<Applied, FeedError> {
        let keys = self.store.sealer();
        let (_, held, _) = current(&mut *connection, keys, record.id, &domains.list).await?;
        let waiting = waiting(&mut *connection, record).await?;
        let later = (Valid::Later, context.zone);
        let later = write::carried(patient, &domains.list, keys, later)?;
        let own = (identity.domain.id, identity.own);
        let period = |one: &Carried| one.validity.as_ref().map(|all| all.period.clone());
        let is_held = |one: &&Carried| {
            let stated = period(one);
            held.iter().any(|other| {
                (other.domain, other.hmac) == (one.domain, one.hmac)
                    && (stated.is_none() || stated == period(other))
            })
        };
        let waits = |one: &&Carried| {
            let stated = (one.domain.uuid(), one.hmac.to_vec(), period(one));
            waiting.contains(&stated)
        };
        let now = identity.carried.iter().filter(|one| !is_held(one));
        let declined: Vec<Declined> = now
            .chain(later.iter().filter(|one| !waits(one)))
            .map(|one| (one.domain, one.hmac))
            .filter(|one| *one != own)
            .collect();
        let on_file = ended::own_period(&mut *connection, record.id).await?;
        let other = periods.is_some_and(|all| all.other(on_file.as_deref()));
        let confidentiality = confidential(&mut *connection, record.id, patient).await?;
        Ok(Applied {
            domains: Some(Arc::clone(domains)),
            declined,
            period: other.then_some(Why::KnownDays),
            known: Some(Known {
                death: death == Death::Other,
                confidentiality,
            }),
            ..Applied::of(Action::Update, record.id, record.person)
        })
    }
}

/// Returns the identifiers that wait beside `record`, each with its period.
async fn waiting(
    connection: &mut PgConnection,
    record: &Locked,
) -> Result<Vec<(Uuid, Vec<u8>, Option<String>)>, StoreError> {
    let waiting = sqlx::query_as(
        "SELECT a.domain_id, a.identifier_hmac, a.period FROM pix.identifier_ahead a
         WHERE a.record_id = $1 AND a.due_at IS NOT NULL
           AND pix.still_ahead(a.record_id, a.version, $2)",
    )
    .bind(record.id.uuid())
    .bind(record.head)
    .fetch_all(connection)
    .await?;
    Ok(waiting)
}

/// Whether `patient` states another confidentiality than the one held of `record`.
async fn confidential(
    connection: &mut PgConnection,
    record: RecordId,
    patient: &Patient,
) -> Result<bool, StoreError> {
    let Some(stated) = label::stated(patient) else {
        return Ok(false);
    };
    let held: Option<i16> =
        sqlx::query_scalar("SELECT confidentiality FROM pix.source_record WHERE id = $1")
            .bind(record.uuid())
            .fetch_one(connection)
            .await?;
    Ok(held != Some(stated.place()))
}
