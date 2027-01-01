// SPDX-FileCopyrightText: Cadasto B.V.
// SPDX-License-Identifier: BUSL-1.1

//! A Source that says that its record is of another patient than before (#1384, #1489).
//!
//! The own number of another record says whose a record is, so a laboratory that first sent
//! the hospital's number of one child and now sends that of its twin takes its first word
//! back. So does a hospital that rewrote its record to the patient whose number it carries now.
//! The record leaves the first patient and is matched as one that is new. Everything else
//! stays where it is. No specification governs this: our own design.

use sqlx::PgConnection;
use uuid::Uuid;

use crate::feed::apart::within;
use crate::feed::belonging::{self, Held, Minted, Sides};
use crate::feed::returned::RETURN;
use crate::feed::write::{self, Subjects};
use crate::feed::{Context, FeedError};
use crate::matching::conflict;
use crate::store::record::{PersonId, RecordId};

use super::candidates::Read;
use super::merge::close_candidates;
use super::{LinkKind, Linked, Me, Own, close_link, lock_ranked, open_link, store, young};

/// The kind of the system action that takes a record out of a person by its Source's word.
const CORRECTED: &str = "correct-number";

/// The common table `sided (merge, record, moved)` of a `WITH RECURSIVE` that has `within` and
/// `present (id)`: on which side of each merge a steward or a Source made into the person each
/// of the records `present` was. `$kind` binds the action of a pseudonym given back.
macro_rules! sided {
    ($kind:literal) => {
        concat!(
            "sided (merge, record, moved) AS (
             SELECT m.id, p.id, e.moved
             FROM pix.merge m JOIN within w ON w.id = m.survivor_id CROSS JOIN present p
             CROSS JOIN LATERAL (
                 SELECT EXISTS (SELECT 1 FROM pix.merge_effect e
                                WHERE e.merge_id = m.id AND e.record_id = p.id)
             ) AS e (moved)
             WHERE m.kind IN ('steward', 'source') AND m.reverted_at IS NULL
               AND NOT EXISTS (SELECT 1 FROM pix.steward_action a
                               WHERE a.merge_id = m.id AND a.kind = ",
            $kind,
            ")
               AND (e.moved OR EXISTS (
                   SELECT 1 FROM pix.link l
                   WHERE l.record_id = p.id AND l.person_id = m.survivor_id
                     AND lower(l.valid) <= m.made_at
                     AND (upper_inf(l.valid) OR upper(l.valid) > m.made_at)))
         )"
        )
    };
}

/// What left a person by the word of a Source.
#[derive(Debug)]
pub(super) struct Left {
    /// Whose the pseudonyms of the person are then.
    held: Vec<Held>,
    /// The records that left it, that of the message first.
    records: Vec<RecordId>,
}

/// Takes the record of `me` out of `person` when its Source says that it is of somebody
/// else, and returns what left with it, `None` when it stays.
///
/// It [corrected](corrects) the number that put the record there, or it
/// [rewrote](rewritten) the record to the patient whose number it carries now.
pub(super) async fn left(
    connection: &mut PgConnection,
    me: &Me<'_>,
    (person, read): (PersonId, &Read),
    context: &Context,
) -> Result<Option<Left>, FeedError> {
    let beside = if corrects(connection, me, (person, read)).await? {
        Vec::new()
    } else if let Some(beside) = rewritten(connection, me, (person, read)).await? {
        beside
    } else {
        return Ok(None);
    };
    let mut records = vec![me.record];
    records.extend(beside);
    let held = belonging::read(connection, person, &records, None).await?;
    for record in &records {
        let subjects = Subjects {
            person: Some(person),
            record: Some(*record),
            ..Subjects::default()
        };
        let action = write::recorded(connection, CORRECTED, context, subjects, None).await?;
        close_link(connection, *record, action).await?;
    }
    Ok(Some(Left { held, records }))
}

/// Returns whether the Source of `me` corrected the number that put its record into `person`.
///
/// The version before carried the own number of a record of the person. This one carries none
/// of them, and in its place another number of that domain or the own number of a record of
/// somebody else. The records `read` and whether the version changed its numbers say whether
/// that can be, so any other feed pays no statement. The record stays where a steward or a Source
/// merged it with one that is there still, since a person decided that, unless the record whose
/// number it carried was beside it then: that merge says nothing of the two (#1478). So it does
/// in a person whose name an older patient still bears, and while another record there carries
/// its own number, whose Source says that the two are of one (#1488).
/// A pseudonym given back or placed is a merge too, of a person without a record, and says
/// nothing of who belongs together.
async fn corrects(
    connection: &mut PgConnection,
    me: &Me<'_>,
    (person, read): (PersonId, &Read),
) -> Result<bool, FeedError> {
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
        return Ok(false);
    }
    write::advisory(connection, vec![write::person_key(person)]).await?;
    sqlx::query_scalar(concat!(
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
         ), present (id) AS (SELECT $2 UNION ALL SELECT id FROM held), ",
        sided!("$5"),
        " SELECT EXISTS (
             SELECT 1 FROM named b
             WHERE $4 OR EXISTS (SELECT 1 FROM carries n WHERE n.domain_id = b.domain_id)
         ) AND NOT EXISTS (
             SELECT 1 FROM carries n
             JOIN held h ON h.domain_id = n.domain_id AND h.hmac = n.hmac
         ) AND NOT EXISTS (
             SELECT 1 FROM sided mine
             JOIN sided theirs ON theirs.merge = mine.merge AND theirs.moved <> mine.moved
             CROSS JOIN named b
             WHERE mine.record = $2 AND NOT EXISTS (
                 SELECT 1 FROM sided beside
                 WHERE beside.merge = mine.merge AND beside.moved = mine.moved
                   AND beside.record = b.id)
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
    .map_err(store)
}

/// Returns the records that name that of `me` by its own number when the Source rewrote it to
/// somebody else than `person`, `None` when it stays there.
///
/// Whom the record states now decides, whatever the versions before it said, so the changes
/// may come one by one (#1489). It carries the own number of a record of somebody else and
/// agrees with that record ([`conflict::may_link_alone`]), and agrees with no record of
/// `person`. The records that name it are its Sources' word and go along with it. Nobody
/// moves while one of those that go shares a number with one that stays, a steward linked it,
/// or a steward or a Source merged those that go with those that stay.
///
/// Those that go are locked before the person is, as a steward does, and read again then.
async fn rewritten(
    connection: &mut PgConnection,
    me: &Me<'_>,
    (person, read): (PersonId, &Read),
) -> Result<Option<Vec<RecordId>>, FeedError> {
    let another = read.deterministic.iter().any(|other| {
        other.person != person
            && other.own == Own::Theirs
            && conflict::may_link_alone(me.subject, &other.subject)
    });
    if me.master || !another {
        return Ok(None);
    }
    let Some(naming) = separable(connection, me.record, person).await? else {
        return Ok(None);
    };
    write::hold_records(connection, &naming).await?;
    let stays = |record: RecordId| record != me.record && !naming.contains(&record.uuid());
    let agrees = lock_ranked(connection, &[person], Some(me.numbers))
        .await?
        .iter()
        .flat_map(|ranked| &ranked.records)
        .any(|(record, theirs)| stays(*record) && conflict::may_link_alone(me.subject, theirs));
    if agrees {
        return Ok(None);
    }
    if separable(connection, me.record, person).await?.as_ref() != Some(&naming) {
        return Err(FeedError::Contention);
    }
    Ok(Some(naming.into_iter().map(RecordId::from_uuid).collect()))
}

/// Returns the records of `person` that carry the own number of `record`, in id order, when
/// nothing but the person ties them and it to the records that stay: no number, no link or
/// merge of a steward and no merge of a Source. `None` also when none would stay.
async fn separable(
    connection: &mut PgConnection,
    record: RecordId,
    person: PersonId,
) -> Result<Option<Vec<Uuid>>, FeedError> {
    sqlx::query_scalar(concat!(
        within!(),
        ", present (id, kind, domain_id, hmac, version) AS (
             SELECT r.id, l.kind, r.domain_id, r.identifier_hmac, r.head_version
             FROM pix.link l JOIN pix.source_record r ON r.id = l.record_id
             WHERE l.person_id = ANY($1) AND upper_inf(l.valid)
         ), numbers (id, domain_id, hmac) AS (
             SELECT p.id, p.domain_id, p.hmac FROM present p
             UNION
             SELECT p.id, c.domain_id, c.identifier_hmac FROM present p
             JOIN pix.carried_identifier c ON c.record_id = p.id AND c.version = p.version
         ), going (id) AS (
             SELECT n.id FROM numbers n
             JOIN present me ON me.domain_id = n.domain_id AND me.hmac = n.hmac
             WHERE me.id = $2
         ), staying (id) AS (
             SELECT id FROM present EXCEPT SELECT id FROM going
         ), ",
        sided!("$3"),
        " SELECT ARRAY(SELECT id FROM going WHERE id <> $2 ORDER BY id)
         WHERE EXISTS (SELECT 1 FROM staying)
           AND NOT EXISTS (
             SELECT 1 FROM numbers a JOIN going g ON g.id = a.id
             JOIN numbers b ON b.domain_id = a.domain_id AND b.hmac = a.hmac
             JOIN staying s ON s.id = b.id
         ) AND NOT EXISTS (
             SELECT 1 FROM present p JOIN going g ON g.id = p.id WHERE p.kind = 'steward'
         ) AND NOT EXISTS (
             SELECT 1 FROM sided mine JOIN going g ON g.id = mine.record
             JOIN sided theirs ON theirs.merge = mine.merge AND theirs.moved <> mine.moved
             JOIN staying s ON s.id = theirs.record
             WHERE NOT EXISTS (
                 SELECT 1 FROM sided beside JOIN staying t ON t.id = beside.record
                 WHERE beside.merge = mine.merge AND beside.moved = mine.moved)
         )"
    ))
    .bind([person.uuid()])
    .bind(record.uuid())
    .bind(RETURN)
    .fetch_optional(&mut *connection)
    .await
    .map_err(store)
}

/// Puts the records that name the one that `left` the person `from` beside it, in the person
/// `linked` names, and each pseudonym of `from` on its patient. Returns what was made for one
/// who had none left (#1470).
///
/// A record that is back in the person it left, or in the one that took its place, changed
/// nothing of whose they are.
pub(super) async fn settled(
    connection: &mut PgConnection,
    (from, left): (PersonId, &Left),
    linked: &Linked,
    context: &Context,
) -> Result<Vec<Minted>, FeedError> {
    let now = linked.person.ok_or(FeedError::Contention)?;
    for record in left.records.iter().skip(1) {
        let kind = LinkKind::Deterministic;
        open_link(connection, *record, now, kind, None, context).await?;
    }
    // A pair of two who are in one person now asks nothing more.
    close_candidates(connection, now, &context.actor).await?;
    if now == from || linked.merged.contains(&from) {
        return Ok(Vec::new());
    }
    let sides = Sides {
        staying: from,
        leaving: now,
    };
    Ok(belonging::settle(connection, &left.held, sides, &left.records).await?)
}
