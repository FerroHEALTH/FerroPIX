// SPDX-FileCopyrightText: Cadasto B.V.
// SPDX-License-Identifier: BUSL-1.1

//! The pseudonyms: the UUID a person carries in a pseudonymisation domain,
//! minted on first ask, immutable and attached to the person it was minted
//! for.
//!
//! A person is resolved to its pseudonym through `merged_into`: the caller
//! passes the active survivor, so after a merge both persons' identifiers
//! answer the survivor's pseudonym, with the merged person's beside it as an
//! old one, and after an unmerge each its own. The
//! reverse resolution follows the person a pseudonym was minted for to its
//! survivor the same way. A mint is an insert that returns the row already
//! there, so two first asks at once yield one pseudonym: the primary key
//! `(person_id, domain_id)` holds it. No specification governs the
//! pseudonym: our own design.

use sqlx::PgConnection;
use uuid::Uuid;

use crate::config::section::pseudonym::{Clients, PseudonymSeed};
use crate::store::record::PersonId;
use crate::store::{Store, StoreError};

/// The hops a chain of merged persons is followed.
const MAX_HOPS: i32 = 64;

/// The pseudonym given back to the person `$person` in the domain `$domain`
/// last, each an SQL expression, or `NULL` when none was.
///
/// It stands on a person merged into this one ([`crate::feed::returned`]) and
/// is the current one while the person has none of their own. The holder
/// last changed when it was merged, which says when the value was given back: one
/// given back again keeps its row. A value given back to a person that was merged
/// itself is that person's, so it is not found.
macro_rules! returned {
    ($person:literal, $domain:literal) => {
        concat!(
            "(SELECT given.value FROM pix.person holder
               JOIN pix.pseudonym given ON given.person_id = holder.id
               WHERE holder.merged_into = ",
            $person,
            " AND given.domain_id = ",
            $domain,
            " AND given.returned
               ORDER BY holder.changed_at DESC, holder.id DESC LIMIT 1)"
        )
    };
}

pub(crate) use returned;

/// Whether the undo of its merge took the pseudonym of the row `$row` away
/// again, so it is nobody's until it is given back anew.
///
/// It then stands on an active person that nobody was merged into and that holds
/// no record, which is no patient. A record that joined while a patient was
/// merged into that person stays there after the undo, and makes it one.
macro_rules! withdrawn {
    ($row:literal) => {
        concat!(
            "(",
            $row,
            ".returned
              AND EXISTS (SELECT 1 FROM pix.person w
                          WHERE w.id = ",
            $row,
            ".person_id AND w.merged_into IS NULL)
              AND NOT EXISTS (SELECT 1 FROM pix.person w WHERE w.merged_into = ",
            $row,
            ".person_id)
              AND NOT EXISTS (SELECT 1 FROM pix.link w
                              WHERE upper_inf(w.valid) AND w.person_id = ",
            $row,
            ".person_id))"
        )
    };
}

pub(crate) use withdrawn;

/// One pseudonymisation domain.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PseudonymDomain {
    /// The domain's id.
    pub id: Uuid,
    /// The namespace, the pseudonyms' system.
    pub namespace: String,
    /// The clients that read the domain's pseudonyms through ITI-83.
    pub clients: Clients,
    /// Whether the domain is retired: it mints nothing and answers as
    /// unknown.
    pub retired: bool,
}

impl PseudonymDomain {
    /// Returns whether a caller of client id `client` reads the domain's
    /// pseudonyms through ITI-83: only a client the domain names does, so no
    /// other Consumer can link two domains.
    #[must_use]
    pub fn serves(&self, client: Option<&str>) -> bool {
        self.mints(client) || self.names(&self.clients.readers, client)
    }

    /// Returns whether the ask of a caller of client id `client` mints the
    /// pseudonym of a person that has none.
    #[must_use]
    pub fn mints(&self, client: Option<&str>) -> bool {
        self.names(&self.clients.consumers, client)
    }

    /// Returns whether `clients` name `client` and the domain is in use.
    fn names(&self, clients: &[String], client: Option<&str>) -> bool {
        !self.retired && client.is_some_and(|client| clients.iter().any(|named| named == client))
    }
}

/// A person's pseudonym in one domain.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Resolved {
    /// The pseudonym.
    pub value: Uuid,
    /// Whether this call minted it.
    pub minted: bool,
}

/// Returns the pseudonym of the active person `person` in the domain
/// `domain`, minting one when it has none and `mint` holds.
///
/// It is `None` when the person has none and `mint` does not hold. One given
/// back to it counts as its own, so none is minted beside that.
///
/// # Errors
/// Returns [`StoreError::Query`] when a statement fails.
#[expect(
    clippy::disallowed_methods,
    reason = "a pseudonym is fully random, so it carries no time and links to nothing"
)]
pub async fn resolve(
    connection: &mut PgConnection,
    person: PersonId,
    domain: Uuid,
    mint: bool,
) -> Result<Option<Resolved>, StoreError> {
    if mint {
        let minted: Option<Uuid> = sqlx::query_scalar(concat!(
            "INSERT INTO pix.pseudonym (person_id, domain_id, value)
             SELECT $1, $2, $3 WHERE ",
            returned!("$1", "$2"),
            " IS NULL
             ON CONFLICT (person_id, domain_id) DO NOTHING
             RETURNING value",
        ))
        .bind(person.uuid())
        .bind(domain)
        .bind(Uuid::new_v4())
        .fetch_optional(&mut *connection)
        .await?;
        if let Some(value) = minted {
            return Ok(Some(Resolved {
                value,
                minted: true,
            }));
        }
    }
    let held: Option<Uuid> = sqlx::query_scalar(concat!(
        "SELECT coalesce(
             (SELECT value FROM pix.pseudonym WHERE person_id = $1 AND domain_id = $2), ",
        returned!("$1", "$2"),
        ")",
    ))
    .bind(person.uuid())
    .bind(domain)
    .fetch_one(&mut *connection)
    .await?;
    Ok(held.map(|value| Resolved {
        value,
        minted: false,
    }))
}

/// Each person `$1` with those merged into it, at most `$3` hops away, as the table `line`, and
/// the current pseudonym of an active one in the domain `$2`, as the table `head`.
macro_rules! line {
    () => {
        concat!(
            "line (person, id, active, hops) AS (
             SELECT p.id, p.id, p.merged_into IS NULL, 0 FROM pix.person p WHERE p.id = ANY($1)
             UNION ALL
             SELECT l.person, p.id, l.active, l.hops + 1
             FROM pix.person p JOIN line l ON p.merged_into = l.id
             WHERE l.hops < $3
         ), head (person, value) AS (
             SELECT l.person, coalesce(s.value, ",
            returned!("l.person", "$2"),
            ")
             FROM line l
             LEFT JOIN pix.pseudonym s ON s.person_id = l.id AND s.domain_id = $2
             WHERE l.hops = 0 AND l.active
         )"
        )
    };
}

/// One pseudonym of a person, as a reader of its domain is told it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Told {
    /// The person it belongs to, or whose survivor that person is.
    pub person: Uuid,
    /// The pseudonym.
    pub value: Uuid,
    /// Whether it is the current one of an active person: its own, or while it
    /// has none the one given back to it. Any other of a person that was merged
    /// is an old one.
    pub current: bool,
}

/// Returns every pseudonym in `domain` of each of `persons` and of the persons
/// merged into it, the current one first; none is made.
///
/// # Errors
/// Returns [`StoreError::Query`] when the statement fails.
pub async fn told(
    connection: &mut PgConnection,
    persons: &[Uuid],
    domain: Uuid,
) -> Result<Vec<Told>, StoreError> {
    let rows: Vec<(Uuid, Uuid, bool)> = sqlx::query_as(concat!(
        "WITH RECURSIVE ",
        line!(),
        "
         SELECT l.person, s.value, h.value IS NOT NULL AS current
         FROM line l JOIN pix.pseudonym s ON s.person_id = l.id AND s.domain_id = $2
         LEFT JOIN head h ON h.person = l.person AND h.value = s.value
         ORDER BY l.person, current DESC, s.minted_at, s.value",
    ))
    .bind(persons)
    .bind(domain)
    .bind(MAX_HOPS)
    .fetch_all(&mut *connection)
    .await?;
    Ok(rows
        .into_iter()
        .map(|(person, value, current)| Told {
            person,
            value,
            current,
        })
        .collect())
}

/// Which questions about a pseudonym a message states.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Questions {
    /// The open ones, and one the transaction of the message decided.
    Now,
    /// The last word on each that was ever in question.
    All,
}

/// A pseudonym as a message about a person names it.
#[derive(Clone, PartialEq, Eq)]
pub struct Stated {
    /// The person the message is about.
    pub person: Uuid,
    /// The pseudonym.
    pub value: Uuid,
    /// Whether it is the current one ([`Told::current`]), `None` when the person does not
    /// have it.
    pub current: Option<bool>,
    /// Whose it is, once a steward was asked.
    pub question: Option<Question>,
}

/// Whose a pseudonym in question is, as the message about one of its patients says it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Question {
    /// `open`, `this-patient`, `other-patient` or `neither`.
    pub state: String,
    /// Since when, as a FHIR R4 `dateTime` with its offset and microseconds.
    pub since: String,
}

impl Question {
    /// Whether somebody or something decided it.
    #[must_use]
    pub fn is_decided(&self) -> bool {
        self.state != "open"
    }
}

impl std::fmt::Debug for Stated {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Stated")
            .field("person", &self.person)
            .field("current", &self.current)
            .field("question", &self.question)
            .finish_non_exhaustive()
    }
}

/// Returns what [`told`] does of each of `persons`, and with it each of `questions` that names
/// the person, in one statement.
///
/// # Errors
/// Returns [`StoreError::Query`] when the statement fails.
pub async fn stated(
    connection: &mut PgConnection,
    persons: &[Uuid],
    domain: Uuid,
    questions: Questions,
) -> Result<Vec<Stated>, StoreError> {
    type Row = (Uuid, Uuid, Option<bool>, Option<String>, Option<String>);
    // NOTE: PostgreSQL 18 §9.9: now() is the start of the transaction, so a question another
    // cluster numbered alike before a restore is not of this one.
    let rows: Vec<Row> = sqlx::query_as(concat!(
        "WITH RECURSIVE ",
        line!(),
        ", held (person, value, current, minted_at) AS (
             SELECT l.person, s.value, h.value IS NOT NULL, s.minted_at
             FROM line l JOIN pix.pseudonym s ON s.person_id = l.id AND s.domain_id = $2
             LEFT JOIN head h ON h.person = l.person AND h.value = s.value
         ), named (person, question) AS (
             SELECT l.person, q.id
             FROM line l JOIN pix.pseudonym_question q ON q.first_person = l.id WHERE l.active
             UNION
             SELECT l.person, o.question
             FROM line l JOIN pix.pseudonym_question_other o ON o.person = l.id WHERE l.active
         ), asked (person, value, state, stated_at) AS (
             SELECT DISTINCT ON (n.person, q.value) n.person, q.value, q.state, q.stated_at
             FROM named n
             JOIN pix.pseudonym_question q ON q.id = n.question
             JOIN pix.pseudonym s ON s.value = q.value AND s.domain_id = $2
             WHERE ($4 OR q.state = 'open'
                    OR (q.stated_in = pg_current_xact_id() AND q.stated_at >= now()))
             ORDER BY n.person, q.value, q.stated_at DESC
         )
         SELECT person, value, h.current,
                CASE WHEN a.state = 'open' THEN 'open'
                     WHEN a.state IS NOT NULL AND h.value IS NOT NULL THEN 'this-patient'
                     WHEN a.state = 'neither' THEN 'neither'
                     WHEN a.state IS NOT NULL THEN 'other-patient' END,
                to_char(a.stated_at AT TIME ZONE 'UTC', 'YYYY-MM-DD\"T\"HH24:MI:SS.US') || '+00:00'
         FROM held h FULL JOIN asked a USING (person, value)
         ORDER BY person, h.current DESC NULLS LAST, h.minted_at, value",
    ))
    .bind(persons)
    .bind(domain)
    .bind(MAX_HOPS)
    .bind(questions == Questions::All)
    .fetch_all(&mut *connection)
    .await?;
    Ok(rows
        .into_iter()
        .map(|(person, value, current, state, since)| Stated {
            person,
            value,
            current,
            question: state
                .zip(since)
                .map(|(state, since)| Question { state, since }),
        })
        .collect())
}

/// Returns the active person the pseudonym `value` of the domain
/// `namespace` resolves to.
///
/// It is the person it was minted for, followed through `merged_into` to its
/// survivor; `None` when no unretired domain holds it, or an undo took it away
/// again.
///
/// # Errors
/// Returns [`StoreError::Query`] when the statement fails.
pub async fn reverse(
    connection: &mut PgConnection,
    namespace: &str,
    value: Uuid,
) -> Result<Option<PersonId>, StoreError> {
    let person: Option<Uuid> = sqlx::query_scalar(concat!(
        "WITH RECURSIVE chain (id, merged_into, hops) AS (
             SELECT p.id, p.merged_into, 0 FROM pix.person p
             JOIN pix.pseudonym s ON s.person_id = p.id
             JOIN pix.pseudonym_domain d ON d.id = s.domain_id
             WHERE d.namespace = $1 AND s.value = $2 AND d.retired_at IS NULL
               AND NOT ",
        withdrawn!("s"),
        "
             UNION ALL
             SELECT p.id, p.merged_into, c.hops + 1
             FROM pix.person p JOIN chain c ON p.id = c.merged_into
             WHERE c.hops < $3
         )
         SELECT id FROM chain WHERE merged_into IS NULL",
    ))
    .bind(namespace)
    .bind(value)
    .bind(MAX_HOPS)
    .fetch_optional(&mut *connection)
    .await?;
    Ok(person.map(PersonId::from_uuid))
}

/// Returns the pseudonymisation domain `namespace`, `None` when the store has none.
///
/// # Errors
/// Returns [`StoreError::Query`] when the statement fails.
pub async fn domain(
    connection: &mut PgConnection,
    namespace: &str,
) -> Result<Option<PseudonymDomain>, StoreError> {
    let row: Option<(Uuid, Vec<String>, Vec<String>, bool)> = sqlx::query_as(
        "SELECT id, consumer_client_ids, reader_client_ids, retired_at IS NOT NULL
         FROM pix.pseudonym_domain WHERE namespace = $1",
    )
    .bind(namespace)
    .fetch_optional(&mut *connection)
    .await?;
    Ok(
        row.map(|(id, consumers, readers, retired)| PseudonymDomain {
            id,
            namespace: namespace.to_owned(),
            clients: Clients { consumers, readers },
            retired,
        }),
    )
}

/// Inserts every seeded pseudonymisation domain the store lacks, in one
/// transaction, and leaves a present one as the store holds it, with a warning
/// when `seeds` state another.
///
/// # Errors
/// Returns [`StoreError::Query`] when a statement fails.
pub async fn seed(store: &Store, seeds: &[PseudonymSeed]) -> Result<usize, StoreError> {
    let mut transaction = store.pool().begin().await?;
    let mut inserted = 0;
    for seed in seeds {
        let added = sqlx::query(
            "INSERT INTO pix.pseudonym_domain (namespace, name, consumer_client_ids, reader_client_ids,
                                               subscriber_client_ids)
             VALUES ($1, $2, $3, $4, $5)
             ON CONFLICT (namespace) DO NOTHING",
        )
        .bind(&seed.namespace)
        .bind(&seed.name)
        .bind(&seed.clients.consumers)
        .bind(&seed.clients.readers)
        .bind(&seed.subscribers)
        .execute(&mut *transaction)
        .await?
        .rows_affected();
        if added == 1 {
            inserted += 1;
            tracing::info!(
                namespace = seed.namespace.as_str(),
                "the pseudonymisation domain is seeded"
            );
        } else if let Some((domain, settings)) = differing(&mut transaction, seed).await? {
            tracing::warn!(
                namespace = seed.namespace.as_str(),
                %domain,
                settings = settings.join(", "),
                "the configuration file states other settings for a pseudonymisation domain than the store holds, and the store's settings are used; to change those, use the page of the domain in the console or PATCH /operator/pseudonym-domains/{{id}}; to end this warning, write the same settings in the file or take the entry out"
            );
        }
    }
    crate::feed::load::align(&mut transaction).await?;
    transaction.commit().await?;
    Ok(inserted)
}

/// Returns the id of the open domain `seed` names and the settings the store holds
/// otherwise, by their keys in the file, `None` when it holds each as `seed` states it. The
/// order of a list says nothing.
///
/// # Errors
/// Returns [`StoreError::Query`] when the statement fails.
async fn differing(
    connection: &mut PgConnection,
    seed: &PseudonymSeed,
) -> Result<Option<(Uuid, Vec<String>)>, StoreError> {
    let held: Option<(Uuid, Vec<String>)> = sqlx::query_as(
        "SELECT id, array_remove(ARRAY[
             CASE WHEN name <> $2 THEN 'name' END,
             CASE WHEN NOT (consumer_client_ids @> $3 AND consumer_client_ids <@ $3)
                  THEN 'consumer_client_ids' END,
             CASE WHEN NOT (reader_client_ids @> $4 AND reader_client_ids <@ $4)
                  THEN 'reader_client_ids' END,
             CASE WHEN NOT (subscriber_client_ids @> $5 AND subscriber_client_ids <@ $5)
                  THEN 'subscriber_client_ids' END], NULL)
         FROM pix.pseudonym_domain WHERE namespace = $1 AND retired_at IS NULL",
    )
    .bind(&seed.namespace)
    .bind(&seed.name)
    .bind(&seed.clients.consumers)
    .bind(&seed.clients.readers)
    .bind(&seed.subscribers)
    .fetch_optional(connection)
    .await?;
    Ok(held.filter(|(_, settings)| !settings.is_empty()))
}

#[cfg(test)]
mod tests {
    use uuid::Uuid;

    use super::{Clients, PseudonymDomain};

    #[test]
    fn only_a_named_consumer_is_served_and_a_retired_domain_serves_no_one() {
        let mut domain = PseudonymDomain {
            id: Uuid::nil(),
            namespace: String::from("urn:oid:2.999.9.1"),
            clients: Clients {
                consumers: vec![String::from("ferrobridge")],
                readers: vec![String::from("ferroehr")],
            },
            retired: false,
        };
        assert!(domain.serves(Some("ferroehr")));
        assert!(domain.serves(Some("ferrobridge")));
        assert!(!domain.serves(Some("other")));
        assert!(!domain.serves(None));
        assert!(domain.mints(Some("ferrobridge")));
        assert!(!domain.mints(Some("ferroehr")), "a reader mints nothing");
        assert!(!domain.mints(Some("other")));
        domain.retired = true;
        assert!(!domain.serves(Some("ferroehr")));
        domain.retired = false;
        domain.clients = Clients::default();
        assert!(!domain.serves(Some("ferroehr")));
    }
}
