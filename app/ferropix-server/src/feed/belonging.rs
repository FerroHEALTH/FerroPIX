// SPDX-FileCopyrightText: Cadasto B.V.
// SPDX-License-Identifier: BUSL-1.1

//! Whose a pseudonym is once two persons are taken apart (#1466, #1470).
//!
//! While the records of both were one patient, results of both can be filed under each
//! pseudonym. So the current one stays with the patient whose record is read by it, whoever it
//! was made for, the undo of a merge gives the patient who comes back what they had, and a
//! steward is asked whose the results are. A former one goes by every record that was in its
//! person since it was made: to the patient who has them all. When each has one, it stays too
//! and is asked about, and is named at nobody until the answer only when a record of each was
//! there as it was made. It is the same whether a steward or a Source takes them apart
//! (#1472). Each of the two has a current one of their own afterwards, so that what comes
//! next has a place that is theirs. PIXm 3.1.0 §2:3.83.4.2.2.1 asks for the identifiers "for the patient" and PMIR
//! 1.6.0 §2:3.93.4.1.3 leaves an unmerge to local policy: the rules are our own design.

use sqlx::PgConnection;
use uuid::Uuid;

use crate::feed::apart::within;
use crate::feed::doubt;
use crate::feed::returned::RETURN;
use crate::store::StoreError;
use crate::store::pseudonym;
use crate::store::record::{PersonId, RecordId};

/// Whose a former pseudonym is by the records its person held since it was made.
#[derive(Debug, Clone, Copy, PartialEq, Eq, sqlx::Type)]
#[sqlx(type_name = "text", rename_all = "lowercase")]
enum Whose {
    /// The patient whose records stay.
    Staying,
    /// The patient whose records stay meanwhile: it can be of either, so a steward is asked.
    Doubted,
    /// The patient whose records leave.
    Leaving,
    /// Either's, since a record of each was there as it was made.
    Either,
}

/// The two persons after they were taken apart.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Sides {
    /// The person of the records that stay.
    pub(super) staying: PersonId,
    /// The person of the records that leave.
    pub(super) leaving: PersonId,
}

impl Sides {
    /// The two exchanged.
    const fn turned(self) -> Self {
        Self {
            staying: self.leaving,
            leaving: self.staying,
        }
    }
}

/// A pseudonym made for a person who had none left.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Minted {
    /// The person.
    pub person: PersonId,
    /// The namespace of its domain.
    pub namespace: String,
}

/// One pseudonym of a person about to be taken apart.
#[derive(Clone, sqlx::FromRow)]
pub(super) struct Held {
    /// The pseudonym.
    value: Uuid,
    /// The pseudonymisation domain.
    domain: Uuid,
    /// Whether a steward gave it back.
    returned: bool,
    /// The one the record of the patient is read by in that domain: their own one, or the last
    /// one given back while they have none.
    current: Option<Uuid>,
    /// Whose it is when it is a former one.
    whose: Whose,
}

impl std::fmt::Debug for Held {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Held")
            .field("domain", &self.domain)
            .field("whose", &self.whose)
            .finish_non_exhaustive()
    }
}

/// Reads whose the pseudonyms of the active `person` are, when the records `leaving` leave
/// it, the one made last first. `back` is the person an undo brings back, who has what stands on
/// them.
///
/// Every record counts that was in the person of the pseudonym since it was made, and for one
/// that a steward gave to a patient, every record of that patient since. The record it was given
/// by says whose it is before the others do. It can be of either when a record of each side is
/// among them: it stays, and only one that a record of each was there for as it was made is
/// named at nobody.
///
/// A record its Source replaced counts as the one that replaced it, but for one that leaves:
/// the undo of that merge gives it back.
pub(super) async fn read(
    connection: &mut PgConnection,
    person: PersonId,
    leaving: &[RecordId],
    back: Option<PersonId>,
) -> Result<Vec<Held>, StoreError> {
    let leaving: Vec<Uuid> = leaving.iter().map(|record| record.uuid()).collect();
    Ok(sqlx::query_as(concat!(
        "WITH RECURSIVE tree (id, back) AS (
             SELECT $1::uuid, false
             UNION
             SELECT p.id, t.back OR p.id IS NOT DISTINCT FROM $4
             FROM pix.person p JOIN tree t ON p.merged_into = t.id
         ), made (value, record, named, making) AS (
             SELECT s.value, l.record_id, false,
                    l.valid @> s.minted_at AND l.person_id = coalesce(s.minted_for, s.person_id)
             FROM tree t JOIN pix.pseudonym s ON s.person_id = t.id AND NOT s.returned
             JOIN pix.link l ON l.person_id IN (s.minted_for, s.person_id)
                            AND (upper_inf(l.valid) OR upper(l.valid) > s.minted_at)
             UNION
             SELECT s.value, l.record_id, false, false
             FROM tree t JOIN pix.pseudonym s ON s.person_id = t.id
             JOIN pix.person h ON h.id = s.person_id
              AND NOT EXISTS (SELECT 1 FROM pix.link o WHERE o.person_id = h.id)
             JOIN pix.link l ON l.person_id = h.merged_into
                            AND (upper_inf(l.valid) OR upper(l.valid) > h.created_at)
             UNION
             SELECT s.value, a.record_id, true, false
             FROM tree t JOIN pix.pseudonym s ON s.person_id = t.id AND s.returned
             JOIN pix.merge m ON m.merged_id = s.person_id AND m.reverted_at IS NULL
             JOIN pix.steward_action a ON a.merge_id = m.id AND a.kind = $3
                                      AND a.record_id IS NOT NULL
         ), now (value, record, named, making) AS (
             SELECT value, record, named, making FROM made
             UNION
             SELECT n.value, r.replaced_by, n.named, n.making
             FROM now n JOIN pix.source_record r ON r.id = n.record
             WHERE r.replaced_by IS NOT NULL AND n.record <> ALL($2)
         ), there (value, leaves, stays, named_leaves, named_stays, making) AS (
             SELECT n.value, bool_or(n.record = ANY($2)), bool_or(l.id IS NOT NULL),
                    bool_or(n.named AND n.record = ANY($2)),
                    bool_or(n.named AND l.id IS NOT NULL),
                    bool_or(n.making AND n.record = ANY($2))
                        AND bool_or(n.making AND l.id IS NOT NULL)
             FROM now n
             LEFT JOIN pix.link l ON l.record_id = n.record AND l.person_id = $1
                                 AND upper_inf(l.valid) AND n.record <> ALL($2)
             GROUP BY n.value
         )
         SELECT s.value, s.domain_id AS domain, s.returned,
                coalesce(
                    (SELECT o.value FROM pix.pseudonym o
                     WHERE o.person_id = $1 AND o.domain_id = s.domain_id), ",
        pseudonym::returned!("$1", "s.domain_id"),
        ") AS current,
                CASE WHEN t.back OR (e.named_leaves AND NOT e.named_stays) THEN 'leaving'
                     WHEN e.making THEN 'either'
                     WHEN e.leaves AND NOT e.stays THEN 'leaving'
                     WHEN e.stays AND NOT e.leaves THEN 'staying'
                     ELSE 'doubted' END AS whose
         FROM tree t JOIN pix.pseudonym s ON s.person_id = t.id
         LEFT JOIN there e ON e.value = s.value
         ORDER BY s.minted_at DESC, s.value",
    ))
    .bind(person.uuid())
    .bind(&leaving)
    .bind(RETURN)
    .bind(back.map(PersonId::uuid))
    .fetch_all(&mut *connection)
    .await?)
}

/// Puts each of `held` on its patient of `sides` after the records `moved` left the one for the
/// other, asks a steward about each that results of both can be filed under, and returns what
/// was made for a person who had none left (#1470, #1472).
///
/// The caller holds both persons, changed their records, and announces them afterwards.
pub(super) async fn settle(
    connection: &mut PgConnection,
    held: &[Held],
    sides: Sides,
    moved: &[RecordId],
) -> Result<Vec<Minted>, StoreError> {
    for (value, person) in doubt::follow(connection, moved, sides).await? {
        give(connection, (value, false), person).await?;
    }
    for one in held {
        if one.current == Some(one.value) {
            // It can stand on the person an undo takes apart again.
            give(connection, (one.value, false), sides.staying).await?;
            doubt::ask(connection, one.value, sides, false).await?;
        } else {
            place(connection, one, sides).await?;
        }
    }
    owned(connection, held, sides).await
}

/// Returns the open questions about one of `held`, and those asked in this transaction.
pub(super) async fn asked(
    connection: &mut PgConnection,
    held: &[Held],
) -> Result<Vec<Uuid>, StoreError> {
    let values: Vec<Uuid> = held.iter().map(|one| one.value).collect();
    Ok(sqlx::query_scalar(
        "SELECT id FROM pix.pseudonym_question
         WHERE state = 'open' AND (value = ANY($1) OR stated_in = pg_current_xact_id())
         ORDER BY aside, id",
    )
    .bind(values)
    .fetch_all(&mut *connection)
    .await?)
}

/// Puts `one`, a former pseudonym, on its patient of `sides`, and asks about each but one that
/// only the patient who stays had.
async fn place(connection: &mut PgConnection, one: &Held, sides: Sides) -> Result<(), StoreError> {
    let given = (one.value, one.returned);
    match one.whose {
        Whose::Staying => give(connection, given, sides.staying).await,
        Whose::Doubted => {
            give(connection, given, sides.staying).await?;
            doubt::ask(connection, one.value, sides, false).await
        }
        Whose::Leaving => {
            give(connection, given, sides.leaving).await?;
            doubt::ask(connection, one.value, sides.turned(), false).await
        }
        Whose::Either => {
            withdraw(connection, one.value).await?;
            doubt::ask(connection, one.value, sides, true).await
        }
    }
}

/// Sees to it that each of `sides` has a current pseudonym in the domains of `held`, and
/// returns what was made.
async fn owned(
    connection: &mut PgConnection,
    held: &[Held],
    sides: Sides,
) -> Result<Vec<Minted>, StoreError> {
    let mut domains: Vec<Uuid> = held.iter().map(|one| one.domain).collect();
    domains.sort_unstable();
    domains.dedup();
    let mut minted = Vec::new();
    for person in [sides.staying, sides.leaving] {
        for domain in &domains {
            minted.extend(own(connection, person, *domain).await?);
        }
    }
    Ok(minted)
}

/// Gives the pseudonym `value` to `person`, unless it leads there already, and an open question
/// about it with it; `returned` when a steward gave it back before.
async fn give(
    connection: &mut PgConnection,
    (value, returned): (Uuid, bool),
    person: PersonId,
) -> Result<(), StoreError> {
    let (there, has): (bool, bool) = sqlx::query_as(concat!(
        within!(),
        " SELECT EXISTS (SELECT 1 FROM pix.pseudonym s JOIN within w ON w.id = s.person_id
                         WHERE s.value = $2),
                 EXISTS (SELECT 1 FROM pix.pseudonym
                         WHERE person_id = ANY($1) AND domain_id = (
                             SELECT domain_id FROM pix.pseudonym WHERE value = $2))",
    ))
    .bind([person.uuid()])
    .bind(value)
    .fetch_one(&mut *connection)
    .await?;
    if !there {
        let receiver = if has {
            empty(connection, Some(person)).await?
        } else {
            person.uuid()
        };
        hand_over(connection, value, receiver, has && returned).await?;
    }
    doubt::passed(connection, value, person).await
}

/// Takes the pseudonym `value` from its patient: it is named at nobody, on the person without
/// a record this returns.
pub(super) async fn withdraw(
    connection: &mut PgConnection,
    value: Uuid,
) -> Result<PersonId, StoreError> {
    let nobody = empty(connection, None).await?;
    hand_over(connection, value, nobody, true).await?;
    Ok(PersonId::from_uuid(nobody))
}

/// Sees to it that `person` has a current pseudonym in `domain`: the last one a steward
/// or an act before gave it, or a new one, which it returns.
///
/// One that stands on a person who had records stays there: the undo of their merge gives it back.
pub(super) async fn own(
    connection: &mut PgConnection,
    person: PersonId,
    domain: Uuid,
) -> Result<Option<Minted>, StoreError> {
    let namespace: Option<String> = sqlx::query_scalar(
        "SELECT namespace FROM pix.pseudonym_domain WHERE id = $1 AND retired_at IS NULL",
    )
    .bind(domain)
    .fetch_optional(&mut *connection)
    .await?;
    let Some(namespace) = namespace else {
        return Ok(None);
    };
    if pseudonym::resolve(connection, person, domain, false)
        .await?
        .is_some()
    {
        return Ok(None);
    }
    let given: Option<Uuid> = sqlx::query_scalar(concat!(
        within!(),
        " SELECT s.value FROM pix.pseudonym s JOIN within w ON w.id = s.person_id
         WHERE s.domain_id = $2
           AND NOT EXISTS (SELECT 1 FROM pix.link l WHERE l.person_id = s.person_id)
         ORDER BY s.minted_at DESC, s.value DESC LIMIT 1",
    ))
    .bind([person.uuid()])
    .bind(domain)
    .fetch_optional(&mut *connection)
    .await?;
    if let Some(given) = given {
        hand_over(connection, given, person.uuid(), false).await?;
        return Ok(None);
    }
    let made = pseudonym::resolve(connection, person, domain, true).await?;
    Ok(made
        .filter(|made| made.minted)
        .map(|_| Minted { person, namespace }))
}

/// Makes a person without a record, merged into `survivor` when one is given.
async fn empty(
    connection: &mut PgConnection,
    survivor: Option<PersonId>,
) -> Result<Uuid, StoreError> {
    Ok(sqlx::query_scalar(
        "INSERT INTO pix.person (status, merged_into)
         VALUES (CASE WHEN $1::uuid IS NULL THEN 'active' ELSE 'merged' END, $1) RETURNING id",
    )
    .bind(survivor.map(PersonId::uuid))
    .fetch_one(&mut *connection)
    .await?)
}

/// Moves the row of the pseudonym `value` to `receiver`, `returned` or not.
async fn hand_over(
    connection: &mut PgConnection,
    value: Uuid,
    receiver: Uuid,
    returned: bool,
) -> Result<(), StoreError> {
    sqlx::query("SELECT pix.hand_over($1, $2, $3)")
        .bind(value)
        .bind(receiver)
        .bind(returned)
        .execute(&mut *connection)
        .await?;
    Ok(())
}
