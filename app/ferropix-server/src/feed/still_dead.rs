// SPDX-FileCopyrightText: Cadasto B.V.
// SPDX-License-Identifier: BUSL-1.1

//! The death of a patient whose number was removed and is sent again (#1518).
//!
//! A removal says nothing of whether the patient lives. So a message about the same patient that
//! says nothing of the death either does not take it away, and its Source is told. An ITI-104
//! request states the whole patient, so each later one without a word on the death keeps it too,
//! until one says that the patient died or lives. No specification governs this: our own design.

use std::collections::BTreeSet;

use fhir_types::r4::patient::Patient;
use sqlx::PgConnection;

use crate::feed::attempt::Revising;
use crate::feed::waiting::answer;
use crate::feed::waiting::death::lives;
use crate::feed::waiting::reports::reported;
use crate::feed::write::Locked;
use crate::feed::{FeedError, Feeder, store};
use crate::matching::conflict;
use crate::matching::subject::Subject;
use crate::store::record::RecordId;

impl Feeder {
    /// Returns the patient `message` of `revising` with the death `locked` held before it was
    /// removed, `None` when the message is applied as it is: it says whether they died, they did
    /// not, or it is about somebody else.
    pub(super) async fn still_dead(
        &self,
        connection: &mut PgConnection,
        locked: Option<Locked>,
        (revising, message): (&Revising<'_>, &Patient),
    ) -> Result<Option<Box<Patient>>, FeedError> {
        let Some(locked) = locked.filter(|one| one.removed || one.question.returned()) else {
            return Ok(None);
        };
        let says = reported(message).is_some() || lives(message, revising.stated);
        if !says && !locked.removed && revising.stated.is_some() {
            // What an ITI-8 message leaves out stays as it is.
            return Ok(None);
        }
        let mut dead = None;
        if !says {
            let held = answer::whole(&mut *connection, self.store.sealer(), locked.id).await?;
            let of = |patient| Subject::from_patient(patient, BTreeSet::new());
            let theirs = !locked.removed || conflict::may_be_one(&of(&held), &of(message));
            if theirs && reported(&held).is_some() {
                let mut patient = Box::new(message.clone());
                patient.deceased = held.deceased;
                dead = Some(patient);
            }
        }
        if dead.is_some() != locked.question.returned() {
            returned(connection, locked.id, dead.is_some()).await?;
        }
        Ok(dead)
    }
}

/// Writes whether the death of `record` is from before a removal.
async fn returned(
    connection: &mut PgConnection,
    record: RecordId,
    death: bool,
) -> Result<(), FeedError> {
    sqlx::query("UPDATE pix.source_record SET death_returned = $2 WHERE id = $1")
        .bind(record.uuid())
        .bind(death)
        .execute(connection)
        .await
        .map_err(store)?;
    Ok(())
}
