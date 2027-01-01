// SPDX-FileCopyrightText: Cadasto B.V.
// SPDX-License-Identifier: BUSL-1.1

//! The death of a patient of which a later message says nothing (#1518).
//!
//! An ITI-104 request states the whole patient, and what it leaves out goes. A death stays, also
//! after the number was removed, and its Source is told, until a message says that they live. What
//! an ITI-8 message leaves out stays as it is, so there only a removal is looked at.

use std::collections::BTreeSet;

use fhir_types::r4::patient::Patient;
use sqlx::PgConnection;

use crate::feed::attempt::Revising;
use crate::feed::waiting::answer;
use crate::feed::waiting::death::lives;
use crate::feed::waiting::reports::reported;
use crate::feed::write::Locked;
use crate::feed::{FeedError, Feeder};
use crate::matching::conflict;
use crate::matching::subject::Subject;

impl Feeder {
    /// Returns the patient `message` of `revising` with the death `locked` holds, `None` when the
    /// message is applied as it is: it says whether they died, they did not, a steward's answer
    /// says what becomes of it, or it is about somebody else.
    pub(super) async fn still_dead(
        &self,
        connection: &mut PgConnection,
        locked: Option<Locked>,
        (revising, message): (&Revising<'_>, &Patient),
    ) -> Result<Option<Box<Patient>>, FeedError> {
        let leaves_out = revising.stated.is_none() && !revising.said;
        let held = locked.filter(|one| one.question.dead() && (one.removed || leaves_out));
        // NOTE: FHIR R4 Patient.deceased[x]: no value is "no statement" on the death, so it is kept;
        // R4 http.html §3.1.0.13 permits that against the SHOULD of §3.1.0.4 to accept an update as
        // submitted, and PIXm 3.1.0 §2:3.104.4.1.3 does not require a Patient to be maintained at all.
        let says = || reported(message).is_some() || lives(message, revising.stated);
        let Some(locked) = held.filter(|_| !says()) else {
            return Ok(None);
        };
        let held = answer::whole(connection, self.store.sealer(), locked.id).await?;
        let of = |patient| Subject::from_patient(patient, BTreeSet::new());
        let theirs = !locked.removed || conflict::may_be_one(&of(&held), &of(message));
        if !theirs || reported(&held).is_none() {
            return Ok(None);
        }
        let mut patient = Box::new(message.clone());
        patient.deceased = held.deceased;
        Ok(Some(patient))
    }
}
