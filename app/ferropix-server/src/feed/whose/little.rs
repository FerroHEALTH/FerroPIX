// SPDX-FileCopyrightText: Cadasto B.V.
// SPDX-License-Identifier: BUSL-1.1

//! Whether a message that says too little to agree with anybody is of the present holder of its
//! identifier: a patient of whom no given name or no full birth date is known (#1417, #1433).
//!
//! It is theirs when all it says is what is held of them, so it writes nothing over, and nothing
//! it says keeps it from being of another holder. Two children of one birth who have no name
//! yet say the same. No specification governs this: our own design.

use fhir_types::r4::patient::Patient;
use jiff::Timestamp;
use sqlx::PgConnection;

use super::former::{Former, undated, versions};
use crate::feed::change::{self, Stated};
use crate::feed::write::{Head, Locked};
use crate::feed::{FeedError, Feeder};
use crate::matching::conflict;
use crate::matching::subject::Subject;
use crate::store::demographics;

/// The present holder of an identifier.
pub(super) struct Present<'a> {
    /// The record.
    pub record: &'a Locked,
    /// Its demographics.
    pub demographics: &'a str,
    /// Its head, when the message states only what changed.
    pub head: Option<&'a Head>,
    /// Whether another patient can have the identifier by now.
    pub over: bool,
}

impl Feeder {
    /// Whether the message `patient`, read as `fed`, which states the parts `stated` or the whole
    /// record, says too little to agree with anybody and only what is held of `present`, and is
    /// of none of the `former` holders by what was ever stored of them.
    pub(super) async fn repeats(
        &self,
        connection: &mut PgConnection,
        present: &Present<'_>,
        (patient, fed, stated): (&Patient, &Subject, Option<Stated>),
        former: &[Former],
    ) -> Result<bool, FeedError> {
        let named = fed.names.iter().any(|name| !name.given.is_empty());
        let family = fed.names.iter().any(|name| name.family.is_some());
        // Without a family name, or with that alone, it says nothing of who it is about.
        let little = family && (named || fed.birth.is_some()) && (undated(fed) || !named);
        let born = |at| fed.birth.is_none_or(|birth| birth.young_at(at));
        let child = present.over && born(Timestamp::now());
        if !little || child || present.record.question.stands() {
            return Ok(false);
        }
        let held = demographics::patient(present.demographics)?;
        let same = if let Some(stated) = stated {
            let before = present.head.and_then(|head| head.stated.as_ref());
            change::complete(held, before, patient, stated).unchanged
        } else {
            let whole = demographics::stored(patient, self.own.as_ref())?;
            demographics::patient(whole.expose())? == held
        };
        if !same || former.is_empty() {
            return Ok(same);
        }
        let records = former.iter().map(|one| one.id).collect();
        let held = versions(connection, records).await?;
        Ok(!held.iter().any(|theirs| conflict::may_be_one(theirs, fed)))
    }
}
