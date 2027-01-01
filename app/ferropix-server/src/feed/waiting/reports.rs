// SPDX-FileCopyrightText: Cadasto B.V.
// SPDX-License-Identifier: BUSL-1.1

//! What the messages that wait report, beside who they are about: a death, which cannot wait
//! for its turn, the national numbers, and which kinds of change ([`crate::feed::waiting`], #1428).
//!
//! No specification governs this: our own design.

use std::collections::BTreeMap;

use ferropix_operator_api::patient::Masked;
use ferropix_operator_api::question::{Death, Kind};
use fhir_types::r4::patient::{Patient, PatientDeceased};
use sqlx::PgConnection;
use uuid::Uuid;

use crate::config::section::domain::DomainKind;
use crate::feed::FeedError;
use crate::feed::attempt::{condition, current};
use crate::feed::change::{Part, Stated, complete};
use crate::feed::waiting::death::{hold, lives};
use crate::feed::waiting::{Waiting, malformed};
use crate::store::StoreError;
use crate::store::record::{Domain, RecordId};
use crate::store::seal::Sealer;

/// Returns the death `patient` reports, with the day it states and never the hour.
#[must_use]
pub fn reported(patient: &Patient) -> Option<Death> {
    match &patient.deceased {
        Some(PatientDeceased::DateTime(time)) => {
            let day = time.value.as_deref()?.split('T').next()?;
            Some(Death {
                date: Some(day.to_owned()),
            })
        }
        Some(PatientDeceased::Boolean(flag)) => {
            (flag.value == Some(true)).then_some(Death { date: None })
        }
        None => None,
    }
}

/// Returns the death the messages `waiting` report together, as applying them in their order
/// would write it: a later message can take a day or the death itself away.
#[must_use]
pub fn death(waiting: &[Waiting]) -> Option<Death> {
    let mut patient = Patient::default();
    let mut applied: Vec<Stated> = Vec::new();
    for message in waiting {
        if let Some(stated) = message.stated {
            let stated = stated.take(&applied);
            let next = complete(patient, applied.last(), &message.patient, stated);
            patient = *next.patient;
            applied.push(next.stated);
        } else {
            patient.deceased.clone_from(&message.patient.deceased);
            applied.clear();
        }
    }
    reported(&patient)
}

/// Keeps the death `held` reports, when what waits does not end in one: the answer that both
/// are one patient says nothing of a death, and a message that leaves it out or denies it can be
/// older than the one that brought it. Returns whether it kept one.
pub(super) fn keep_death(waiting: &mut [Waiting], held: &Patient) -> bool {
    if reported(held).is_none() || death(waiting).is_some() {
        return false;
    }
    for message in waiting {
        hold(&mut message.patient, &mut message.stated, held);
    }
    true
}

/// The numbers of each `authoritative` domain, by their keyed digests, masked.
pub type Numbers = BTreeMap<Uuid, BTreeMap<[u8; 32], Masked>>;

/// Returns the numbers the head of `record` carries.
///
/// # Errors
/// Returns [`StoreError`] when a statement fails or a number does not open.
pub async fn carried(
    connection: &mut PgConnection,
    keys: &Sealer,
    record: RecordId,
    domains: &[Domain],
) -> Result<Numbers, StoreError> {
    let (_, carried, _) = current(connection, keys, record, domains)
        .await
        .map_err(|error| match error {
            FeedError::Store(error) => error,
            _ => malformed(),
        })?;
    let mut numbers = Numbers::new();
    for one in carried {
        if one.kind == DomainKind::Authoritative {
            let masked = Masked::of(one.value.expose());
            let domain = numbers.entry(one.domain.uuid()).or_default();
            domain.insert(one.hmac, masked);
        }
    }
    Ok(numbers)
}

/// Returns the numbers `patients` state, of each domain those of the last one that states any.
#[must_use]
pub fn stated<'p>(
    keys: &Sealer,
    domains: &[Domain],
    patients: impl IntoIterator<Item = &'p Patient>,
) -> Numbers {
    let mut numbers = Numbers::new();
    for patient in patients {
        let mut own = Numbers::new();
        for identifier in &patient.identifier {
            let text = |value: Option<&'p str>| value.unwrap_or_default();
            let system = identifier.system.as_ref();
            let system = text(system.and_then(|system| system.value.as_deref()));
            let value = identifier.value.as_ref();
            let value = text(value.and_then(|value| value.value.as_deref()));
            // NOTE: a number of a domain FerroPIX does not keep is none to compare; our own design.
            let Ok((domain, value)) = condition(domains, system, value) else {
                continue;
            };
            if domain.kind == DomainKind::Authoritative {
                let id = domain.id.uuid();
                let masked = Masked::of(value.expose());
                own.entry(id)
                    .or_default()
                    .insert(keys.hmac(id, &value), masked);
            }
        }
        numbers.extend(own);
    }
    numbers
}

impl Waiting {
    /// Returns the kinds of change the message states, a death first or that the patient
    /// `held` as dead lives, and [`Kind::Other`] alone when it is none of them.
    #[must_use]
    pub fn kinds(&self, held: &Patient) -> Vec<Kind> {
        let patient = &self.patient;
        let whole = |part| match part {
            Part::Names => !patient.name.is_empty(),
            Part::BirthDate => patient.birth_date.is_some(),
            Part::Gender => patient.gender.is_some(),
            Part::Addresses => !patient.address.is_empty(),
            Part::OtherNumbers => !patient.telecom.is_empty(),
            _ => false,
        };
        let states = |parts: &[Part]| {
            parts.iter().any(|part| {
                self.stated
                    .map_or_else(|| whole(*part), |stated| stated.parts.has(*part))
            })
        };
        let person = [
            Part::Names,
            Part::Aliases,
            Part::BirthDate,
            Part::Gender,
            Part::UnreadGender,
        ];
        let address = [Part::Addresses, Part::HomeNumbers, Part::OtherNumbers];
        let mut kinds = Vec::new();
        if reported(patient).is_some() {
            kinds.push(Kind::Death);
        }
        if reported(held).is_some() && lives(patient, self.stated) {
            kinds.push(Kind::Lives);
        }
        if states(&person) {
            kinds.push(Kind::Correction);
        }
        if states(&address) {
            kinds.push(Kind::Address);
        }
        if kinds.is_empty() {
            kinds.push(Kind::Other);
        }
        kinds
    }
}
