// SPDX-FileCopyrightText: Cadasto B.V.
// SPDX-License-Identifier: BUSL-1.1

//! A Source that corrects the number of another Source it sent for its patient (#1384).
//!
//! The own number of another record says whose a record is, so a laboratory that first sent
//! the hospital's number of one child and now sends that of its twin takes its first word
//! back. Its record leaves the first patient and is matched as one that is new. Everything
//! else stays where it is. No specification governs this: our own design.

use sqlx::PgConnection;

use crate::feed::apart::within;
use crate::feed::belonging::{self, Held, Minted, Sides};
use crate::feed::returned::RETURN;
use crate::feed::write::{self, Subjects};
use crate::feed::{Context, FeedError};
use crate::matching::conflict;
use crate::store::record::{PersonId, RecordId};

use super::candidates::Read;
use super::{Linked, Me, Own, close_link, store, young};

/// The kind of the system action that takes a record out of a person by its Source's word.
const CORRECTED: &str = "correct-number";

/// Takes the record of `me` out of `person` when its Source corrected the number that put it
/// there, and returns whose the pseudonyms of the person are then, `None` when it did not.
///
/// The version before carried the own number of a record of the person. This one carries none
/// of them, and in its place another number of that domain or the own number of a record of
/// somebody else. The records `read` and whether the version changed its numbers say whether
/// that can be, so any other feed pays no statement. The record stays where a steward or a Source
/// merged it with the one whose number it carried, since a person decided that; a merge of others
/// says nothing of it (#1478). So it does in a person whose name an older patient still bears, and
/// while another record there carries its own number, whose Source says that the two are of one,
/// also when its new number is somebody else's: a steward is asked then (#1488, #1489).
/// A pseudonym given back or placed is a merge too, of a person without a record, and says
/// nothing of who belongs together.
pub(super) async fn left(
    connection: &mut PgConnection,
    me: &Me<'_>,
    (person, read): (PersonId, &Read),
    context: &Context,
) -> Result<Option<Vec<Held>>, FeedError> {
    let others = || read.deterministic.iter();
    let named = others().any(|other| other.person == person && other.names_own());
    let elsewhere = others().any(|other| other.person != person && other.names_own());
    let another = others().any(|other| other.person == person && other.own == Own::Another);
    let same = others().any(|other| {
        other.person == person && conflict::may_link_alone(me.subject, &other.subject)
    });
    // The read finds the records that share a number with the version, so none of the person's
    // among them says that the new numbers join it to nobody there (#1485).
    let unshared = me.renumbered && !others().any(|other| other.person == person);
    if me.master || named || !(elsewhere || another || unshared) || (same && !young(me.subject)) {
        return Ok(None);
    }
    write::advisory(connection, vec![write::person_key(person)]).await?;
    let corrected: bool = sqlx::query_scalar(concat!(
        within!(),
        ", held (id, domain_id, hmac) AS (
             SELECT r.id, r.domain_id, r.identifier_hmac
             FROM pix.link l JOIN pix.source_record r ON r.id = l.record_id
             WHERE l.person_id = ANY($1) AND upper_inf(l.valid) AND r.id <> $2
         ), carries (domain_id, hmac) AS (
             SELECT c.domain_id, c.identifier_hmac FROM pix.carried_identifier c
             WHERE c.record_id = $2 AND c.version = $3
         ), named (id, domain_id) AS (
             SELECT h.id, h.domain_id FROM pix.carried_identifier c
             JOIN held h ON h.domain_id = c.domain_id AND h.hmac = c.identifier_hmac
             WHERE c.record_id = $2 AND c.version = $3 - 1
         )
         SELECT EXISTS (
             SELECT 1 FROM named b
             WHERE $4 OR EXISTS (SELECT 1 FROM carries n WHERE n.domain_id = b.domain_id)
         ) AND NOT EXISTS (
             SELECT 1 FROM carries n
             JOIN held h ON h.domain_id = n.domain_id AND h.hmac = n.hmac
         ) AND NOT EXISTS (
             SELECT 1 FROM pix.merge m JOIN within w ON w.id = m.survivor_id CROSS JOIN named b
             WHERE m.kind IN ('steward', 'source') AND m.reverted_at IS NULL
               AND NOT EXISTS (SELECT 1 FROM pix.steward_action a
                               WHERE a.merge_id = m.id AND a.kind = $5)
               AND EXISTS (SELECT 1 FROM pix.merge_effect e
                           WHERE e.merge_id = m.id AND e.record_id = $2)
                <> EXISTS (SELECT 1 FROM pix.merge_effect e
                           WHERE e.merge_id = m.id AND e.record_id = b.id)
               AND EXISTS (SELECT 1 FROM pix.link l
                           WHERE l.record_id IN ($2, b.id) AND l.person_id = m.survivor_id
                             AND lower(l.valid) <= m.made_at
                             AND (upper_inf(l.valid) OR upper(l.valid) > m.made_at))
         ) AND NOT EXISTS (
             SELECT 1 FROM pix.link l
             WHERE l.record_id = $2 AND upper_inf(l.valid) AND l.kind = 'steward'
         ) AND NOT EXISTS (
             SELECT 1 FROM pix.source_record me
             JOIN pix.carried_identifier c
               ON c.domain_id = me.domain_id AND c.identifier_hmac = me.identifier_hmac
             JOIN pix.source_record r ON r.id = c.record_id AND r.head_version = c.version
             JOIN pix.link l ON l.record_id = r.id AND upper_inf(l.valid)
             WHERE me.id = $2 AND r.id <> $2 AND l.person_id = ANY($1)
         )"
    ))
    .bind([person.uuid()])
    .bind(me.record.uuid())
    .bind(me.version)
    .bind(elsewhere)
    .bind(RETURN)
    .fetch_one(&mut *connection)
    .await
    .map_err(store)?;
    if !corrected {
        return Ok(None);
    }
    let subjects = Subjects {
        person: Some(person),
        record: Some(me.record),
        ..Subjects::default()
    };
    let held = belonging::read(connection, person, &[me.record], None).await?;
    let action = write::recorded(connection, CORRECTED, context, subjects, None).await?;
    close_link(connection, me.record, action).await?;
    Ok(Some(held))
}

/// Puts the pseudonyms `held` of the person `left` on their patients once its record `moved`
/// is in the person `linked` names, and returns what was made for one who had none left (#1470).
///
/// A record that is back in the person it left, or in the one that took its place, changed
/// nothing of whose they are.
pub(super) async fn settled(
    connection: &mut PgConnection,
    moved: RecordId,
    (held, left): (&[Held], PersonId),
    linked: &Linked,
) -> Result<Vec<Minted>, FeedError> {
    let Some(leaving) = linked
        .person
        .filter(|now| *now != left && !linked.merged.contains(&left))
    else {
        return Ok(Vec::new());
    };
    let sides = Sides {
        staying: left,
        leaving,
    };
    Ok(belonging::settle(connection, held, sides, &[moved]).await?)
}
