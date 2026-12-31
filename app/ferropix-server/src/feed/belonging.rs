// SPDX-FileCopyrightText: Cadasto B.V.
// SPDX-License-Identifier: BUSL-1.1

//! Whose a pseudonym is once a steward takes two persons apart (#1466).
//!
//! A pseudonym belongs to the records its person held when it was made. So it is read
//! whose each one is before the persons change, and each then stands on its patient. One
//! made while the records of both were one can be of either: the steward says whose, or
//! that nobody knows. Then it is named at nobody and a question stays open. Each of the two
//! has a current one of their own afterwards, so that what comes next has a place that is
//! theirs. PIXm 3.1.0 §2:3.83.4.2.2.1 asks for the identifiers "for the patient" and PMIR
//! 1.6.0 §2:3.93.4.1.3 leaves an unmerge to local policy: the rules are our own design.

use sqlx::PgConnection;
use uuid::Uuid;

use crate::feed::returned::RETURN;
use crate::store::StoreError;
use crate::store::pseudonym;
use crate::store::record::{PersonId, RecordId};

/// Whose a doubtful pseudonym is, as a steward says it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Whose {
    /// The patient whose records stay.
    Staying,
    /// The patient whose records leave.
    Leaving,
    /// Nobody can tell.
    Unknown,
}

impl Whose {
    /// The same answer with the two patients exchanged.
    pub(super) const fn turned(self) -> Self {
        match self {
            Self::Staying => Self::Leaving,
            Self::Leaving => Self::Staying,
            Self::Unknown => Self::Unknown,
        }
    }
}

/// The two persons after they were taken apart.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Sides {
    /// The person of the records that stay.
    pub(super) staying: PersonId,
    /// The person of the records that leave.
    pub(super) leaving: PersonId,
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
    /// The person its row names.
    pub(super) holder: Uuid,
    /// Whether a steward gave it back.
    returned: bool,
    /// Whether a record that leaves was in its person when it was made.
    leaves: bool,
    /// Whether a record that stays was.
    stays: bool,
}

impl std::fmt::Debug for Held {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Held")
            .field("domain", &self.domain)
            .field("leaves", &self.leaves)
            .field("stays", &self.stays)
            .finish_non_exhaustive()
    }
}

impl Held {
    /// Whose it is, `None` when no record that is left says so.
    pub(super) const fn whose(&self) -> Option<Whose> {
        match (self.stays, self.leaves) {
            (true, true) => Some(Whose::Unknown),
            (true, false) => Some(Whose::Staying),
            (false, true) => Some(Whose::Leaving),
            (false, false) => None,
        }
    }
}

/// Reads whose the pseudonyms of the active `person` are, when the records `leaving` leave
/// it, the one made last first.
///
/// A record its Source replaced counts as the one that replaced it, but for one that leaves:
/// the undo of that merge gives it back.
pub(super) async fn read(
    connection: &mut PgConnection,
    person: PersonId,
    leaving: &[RecordId],
) -> Result<Vec<Held>, StoreError> {
    let leaving: Vec<Uuid> = leaving.iter().map(|record| record.uuid()).collect();
    Ok(sqlx::query_as(
        "WITH RECURSIVE tree (id) AS (
             SELECT $1::uuid
             UNION
             SELECT p.id FROM pix.person p JOIN tree t ON p.merged_into = t.id
         ), made (value, record) AS (
             SELECT s.value, l.record_id
             FROM tree t JOIN pix.pseudonym s ON s.person_id = t.id AND NOT s.returned
             JOIN pix.link l ON l.person_id = coalesce(s.minted_for, s.person_id)
                            AND l.valid @> s.minted_at
             UNION
             SELECT s.value, a.record_id
             FROM tree t JOIN pix.pseudonym s ON s.person_id = t.id AND s.returned
             JOIN pix.merge m ON m.merged_id = s.person_id AND m.reverted_at IS NULL
             JOIN pix.steward_action a ON a.merge_id = m.id AND a.kind = $3
                                      AND a.record_id IS NOT NULL
         ), now (value, record) AS (
             SELECT value, record FROM made
             UNION
             SELECT n.value, r.replaced_by FROM now n JOIN pix.source_record r ON r.id = n.record
             WHERE r.replaced_by IS NOT NULL AND n.record <> ALL($2)
         )
         SELECT s.value, s.domain_id AS domain, s.person_id AS holder, s.returned,
                EXISTS (SELECT 1 FROM now n WHERE n.value = s.value AND n.record = ANY($2)) AS leaves,
                EXISTS (SELECT 1 FROM now n JOIN pix.link l ON l.record_id = n.record
                        WHERE n.value = s.value AND n.record <> ALL($2)
                          AND l.person_id = $1 AND upper_inf(l.valid)) AS stays
         FROM tree t JOIN pix.pseudonym s ON s.person_id = t.id
         ORDER BY s.minted_at DESC, s.value",
    )
    .bind(person.uuid())
    .bind(&leaving)
    .bind(RETURN)
    .fetch_all(&mut *connection)
    .await?)
}

/// Returns whether a steward has to say whose one of `held` is.
pub(super) fn in_doubt(held: &[Held]) -> bool {
    held.iter().any(|one| one.whose() == Some(Whose::Unknown))
}

/// Puts each of `held` on its patient of `sides`, a doubtful one where `said` says, and
/// returns what was made for a person who had none left.
///
/// The caller holds both persons, changed their records, and announces them afterwards.
pub(super) async fn settle(
    connection: &mut PgConnection,
    held: &[Held],
    sides: Sides,
    said: Whose,
) -> Result<Vec<Minted>, StoreError> {
    for one in held {
        let whose = match one.whose() {
            Some(Whose::Unknown) => said,
            Some(known) => known,
            None => continue,
        };
        match whose {
            Whose::Staying => give(connection, one, sides.staying).await?,
            Whose::Leaving => give(connection, one, sides.leaving).await?,
            Whose::Unknown => set_aside(connection, one, sides).await?,
        }
    }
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

/// Gives the pseudonym `one` to `person`, unless it leads there already.
async fn give(
    connection: &mut PgConnection,
    one: &Held,
    person: PersonId,
) -> Result<(), StoreError> {
    let (there, has): (bool, bool) = sqlx::query_as(
        "WITH RECURSIVE chain (id, merged_into) AS (
             SELECT p.id, p.merged_into FROM pix.pseudonym s
             JOIN pix.person p ON p.id = s.person_id WHERE s.value = $1
             UNION
             SELECT p.id, p.merged_into FROM pix.person p JOIN chain c ON p.id = c.merged_into
         )
         SELECT EXISTS (SELECT 1 FROM chain WHERE id = $2),
                EXISTS (SELECT 1 FROM pix.pseudonym WHERE person_id = $2 AND domain_id = $3)",
    )
    .bind(one.value)
    .bind(person.uuid())
    .bind(one.domain)
    .fetch_one(&mut *connection)
    .await?;
    if there {
        return Ok(());
    }
    let receiver = if has {
        empty(connection, Some(person)).await?
    } else {
        person.uuid()
    };
    hand_over(connection, one.value, receiver, has && one.returned).await?;
    // A question about one its patient still has goes with it.
    sqlx::query(
        "UPDATE pix.pseudonym_question SET first_person = $2
         WHERE value = $1 AND state = 'open' AND NOT aside",
    )
    .bind(one.value)
    .bind(person.uuid())
    .execute(&mut *connection)
    .await?;
    Ok(())
}

/// Takes the pseudonym `one` from both of `sides` and asks a steward whose it is.
async fn set_aside(
    connection: &mut PgConnection,
    one: &Held,
    sides: Sides,
) -> Result<(), StoreError> {
    withdraw(connection, one.value).await?;
    sqlx::query(
        "INSERT INTO pix.pseudonym_question (value, first_person, second_person, aside)
         VALUES ($1, $2, $3, true)
         ON CONFLICT (value) WHERE state = 'open' DO UPDATE SET aside = true",
    )
    .bind(one.value)
    .bind(sides.staying.uuid())
    .bind(sides.leaving.uuid())
    .execute(&mut *connection)
    .await?;
    Ok(())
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

/// Sees to it that `person` has a current pseudonym in `domain`: the last made of those of
/// the persons merged into it, or a new one, which it returns.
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
    let told = pseudonym::told(connection, &[person.uuid()], domain).await?;
    if let Some(last) = told.last() {
        hand_over(connection, last.value, person.uuid(), false).await?;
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
