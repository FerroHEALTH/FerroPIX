// SPDX-FileCopyrightText: Cadasto B.V.
// SPDX-License-Identifier: BUSL-1.1

//! A pseudonym given back to a patient after a restore of an older store.
//!
//! A store restored from a backup lacks the patients registered since, so a
//! patient registered again gets a new pseudonym, and a consumer finds no
//! record under it. This gives the one they had back. A value belongs to one
//! person for good, so the value is a new row on a person of its own with no
//! record, which is merged into the patient. That is the one way in, whatever
//! the patient has already, and the undo of that merge is the one way back.
//!
//! Nothing in the store can tell whether the value was this patient's. So it
//! takes the word of a steward with a reason, and no error names a number or a
//! value. No specification governs it: our own design (#1280).

use sqlx::{PgConnection, Postgres, Transaction};
use uuid::{Uuid, Variant};

use crate::feed::link::MergeKind;
use crate::feed::link::merge::{Recording, merge_recorded};
use crate::feed::{Context, FeedError, announce, merging};
use crate::store::record::PersonId;
use crate::store::xref::{self, Ask, Lookup};
use crate::store::{Store, StoreError};

/// The kind of the steward action that gives a pseudonym back.
pub const RETURN: &str = "pseudonym-return";

/// One pseudonym to give back.
///
/// `Debug` shows the namespace and the system alone.
#[derive(Clone)]
pub struct Asked {
    /// The namespace of the pseudonymisation domain.
    pub namespace: String,
    /// The pseudonym the patient had.
    pub value: Uuid,
    /// The system of an identifier the patient is known by.
    pub system: String,
    /// That identifier's value.
    pub number: String,
    /// Why.
    pub reason: String,
}

impl std::fmt::Debug for Asked {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Asked")
            .field("namespace", &self.namespace)
            .field("system", &self.system)
            .finish_non_exhaustive()
    }
}

/// What giving a pseudonym back does.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Returned {
    /// The patient.
    pub person: PersonId,
    /// The pseudonymisation domain.
    pub domain: Uuid,
    /// The merge that an undo takes back, `None` when the patient held the
    /// value already and nothing was written.
    pub merge: Option<Uuid>,
}

/// Why a pseudonym was not given back. None names a number or a value.
#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum ReturnError {
    /// The value is no random UUID, so FerroPIX never made it.
    #[error("the pseudonym is no version 4 UUID")]
    NotAPseudonym,
    /// No pseudonymisation domain has the namespace.
    #[error("no pseudonymisation domain has this namespace")]
    NoDomain,
    /// The pseudonymisation domain is retired.
    #[error("the pseudonymisation domain is retired")]
    Retired,
    /// No patient has the identifier.
    #[error("no patient has this identifier")]
    NoPatient,
    /// More than one person carries the identifier.
    #[error("more than one person carries this identifier")]
    SeveralPatients,
    /// Another patient has the pseudonym.
    #[error("the pseudonym belongs to another patient")]
    Another,
    /// The patient moved, or another request took the value, meanwhile.
    #[error("the patient changed meanwhile")]
    Changed,
    /// The store refused a statement.
    #[error("the store refused the return")]
    Feed(#[from] FeedError),
}

impl From<StoreError> for ReturnError {
    fn from(source: StoreError) -> Self {
        Self::Feed(source.into())
    }
}

impl From<sqlx::Error> for ReturnError {
    fn from(source: sqlx::Error) -> Self {
        Self::Feed(StoreError::from(source).into())
    }
}

/// Gives the pseudonym `asked` names back to its patient as `context`'s actor,
/// and returns the transaction open: the caller writes the audit record and
/// commits, or drops it to have only checked.
///
/// # Errors
///
/// Returns the [`ReturnError`] that says why it was not given back.
pub async fn give(
    store: &Store,
    asked: &Asked,
    context: &Context,
) -> Result<(Transaction<'static, Postgres>, Returned), ReturnError> {
    if asked.value.get_version_num() != 4 || asked.value.get_variant() != Variant::RFC4122 {
        return Err(ReturnError::NotAPseudonym);
    }
    let mut transaction = store.pool().begin().await?;
    let domain: Option<(Uuid, bool)> = sqlx::query_as(
        "SELECT id, retired_at IS NOT NULL FROM pix.pseudonym_domain
         WHERE namespace = $1 FOR SHARE",
    )
    .bind(&asked.namespace)
    .fetch_optional(&mut *transaction)
    .await?;
    let domain = match domain {
        None => return Err(ReturnError::NoDomain),
        Some((_, true)) => return Err(ReturnError::Retired),
        Some((domain, false)) => domain,
    };
    let person = patient(&mut transaction, store, asked).await?;
    let held = holder(&mut transaction, asked.value).await?;
    if held.is_some_and(|held| held.domain == domain && held.survivor == person.uuid()) {
        let returned = Returned {
            person,
            domain,
            merge: None,
        };
        return Ok((transaction, returned));
    }
    let spare = match held {
        None => None,
        Some(held) if held.domain == domain && held.spare => Some(PersonId::from_uuid(held.person)),
        Some(_) => return Err(ReturnError::Another),
    };
    let persons: Vec<PersonId> = std::iter::once(person).chain(spare).collect();
    merging::hold(&mut transaction, &persons, Vec::new()).await?;
    // A merge that committed before the persons were held gave the number another person.
    if patient(&mut transaction, store, asked).await? != person {
        return Err(ReturnError::Changed);
    }
    let holder = match spare {
        Some(spare) => spare,
        None => new_holder(&mut transaction, domain, asked.value).await?,
    };
    let recording = Recording {
        context,
        kind: RETURN,
        candidate: None,
        reason: Some(asked.reason.as_str()),
    };
    let merged = merge_recorded(
        &mut transaction,
        holder,
        person,
        MergeKind::Steward,
        recording,
    )
    .await
    .map_err(|error| match error {
        FeedError::Contention => ReturnError::Changed,
        other => ReturnError::Feed(other),
    })?;
    announce::minted(&mut transaction, store, person, domain).await?;
    let returned = Returned {
        person,
        domain,
        merge: Some(merged.merge),
    };
    Ok((transaction, returned))
}

/// Returns the one active person the identifier of `asked` is cross-referenced
/// to.
async fn patient(
    connection: &mut PgConnection,
    store: &Store,
    asked: &Asked,
) -> Result<PersonId, ReturnError> {
    let ask = Ask {
        system: &asked.system,
        value: &asked.number,
        targets: &[],
        pseudonyms: false,
    };
    match xref::query(connection, store, &ask).await?.lookup {
        Lookup::Found(found) => Ok(found.person),
        Lookup::Ambiguous => Err(ReturnError::SeveralPatients),
        Lookup::UnknownDomain | Lookup::NotFound => Err(ReturnError::NoPatient),
    }
}

/// Who holds a pseudonym.
#[derive(Debug, Clone, Copy, sqlx::FromRow)]
struct Holder {
    /// The person the row names.
    person: Uuid,
    /// The active person it leads to.
    survivor: Uuid,
    /// The pseudonymisation domain.
    domain: Uuid,
    /// Whether it was given back, and the undo left it on a person that never
    /// had a record, so it is free to be given to its patient.
    spare: bool,
}

/// Reads who holds `value`, in any domain.
async fn holder(connection: &mut PgConnection, value: Uuid) -> Result<Option<Holder>, sqlx::Error> {
    sqlx::query_as(
        "WITH RECURSIVE chain (id, merged_into) AS (
             SELECT p.id, p.merged_into FROM pix.pseudonym s
             JOIN pix.person p ON p.id = s.person_id WHERE s.value = $1
             UNION
             SELECT p.id, p.merged_into FROM pix.person p JOIN chain c ON p.id = c.merged_into
         )
         SELECT s.person_id AS person, c.id AS survivor, s.domain_id AS domain,
                s.returned AND c.id = s.person_id
                    AND NOT EXISTS (SELECT 1 FROM pix.link l WHERE l.person_id = s.person_id)
                    AS spare
         FROM pix.pseudonym s JOIN chain c ON c.merged_into IS NULL
         WHERE s.value = $1",
    )
    .bind(value)
    .fetch_optional(&mut *connection)
    .await
}

/// Makes the person that holds the returned `value` of `domain`, with no record.
async fn new_holder(
    connection: &mut PgConnection,
    domain: Uuid,
    value: Uuid,
) -> Result<PersonId, ReturnError> {
    let person: Uuid = sqlx::query_scalar("INSERT INTO pix.person DEFAULT VALUES RETURNING id")
        .fetch_one(&mut *connection)
        .await?;
    let kept = sqlx::query(
        "INSERT INTO pix.pseudonym (person_id, domain_id, value, returned)
         VALUES ($1, $2, $3, true) ON CONFLICT (value) DO NOTHING",
    )
    .bind(person)
    .bind(domain)
    .bind(value)
    .execute(&mut *connection)
    .await?;
    if kept.rows_affected() == 1 {
        Ok(PersonId::from_uuid(person))
    } else {
        Err(ReturnError::Changed)
    }
}
