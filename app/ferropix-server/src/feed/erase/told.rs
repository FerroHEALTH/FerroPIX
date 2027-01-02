// SPDX-FileCopyrightText: Cadasto B.V.
// SPDX-License-Identifier: BUSL-1.1

//! What others were told, wait to be told or ask for of an erased record: the messages
//! that wait, the subscriptions that name it, and the news of the erasure itself
//! (GDPR Art. 17 and 19).

use std::collections::BTreeSet;

use ihe_iti::pmir::server::subscription::Criteria;
use secrecy::ExposeSecret as _;
use sqlx::PgConnection;
use uuid::Uuid;

use crate::feed::announce::{self, Change};
use crate::feed::erase::{EraseError, Recipients};
use crate::feed::load;
use crate::feed::notify;
use crate::store::Store;
use crate::store::ending::{self, Ended, Ender};
use crate::store::outbox::{Channel, News};
use crate::store::pseudonym::Questions;
use crate::store::record::PersonId;
use crate::store::seal::{IdentifierValue, SealError};
use crate::store::subscription::{self, Audience, past_end};

/// What a message that was withdrawn by an erasure reads as its last failure.
const WITHDRAWN: &str = "withdrawn: it told of an erased record";

/// A number an erased record ever carried.
pub(super) struct Number {
    /// The system of its domain.
    system: String,
    /// The number.
    value: IdentifierValue,
    /// Its HMAC.
    pub hmac: Vec<u8>,
    /// Whether no other record carries it.
    alone: bool,
}

/// Returns each number `records` ever carried.
pub(super) async fn numbers(
    connection: &mut PgConnection,
    store: &Store,
    records: &[Uuid],
) -> Result<Vec<Number>, EraseError> {
    type Row = (Uuid, String, Vec<u8>, Option<Vec<u8>>, Option<String>, bool);
    let rows: Vec<Row> = sqlx::query_as(
        "SELECT DISTINCT ON (c.domain_id, c.identifier_hmac)
                c.domain_id, d.system, c.identifier_hmac, c.identifier_sealed, c.identifier_value,
                NOT EXISTS (
                    SELECT 1 FROM pix.carried_identifier o
                    WHERE o.domain_id = c.domain_id AND o.identifier_hmac = c.identifier_hmac
                      AND o.record_id <> ALL($1))
         FROM (SELECT domain_id, identifier_hmac, identifier_sealed, identifier_value
               FROM pix.carried_identifier WHERE record_id = ANY($1)
               UNION ALL
               SELECT domain_id, identifier_hmac, identifier_sealed, identifier_value
               FROM pix.source_record WHERE id = ANY($1)) c
         JOIN pix.identifier_domain d ON d.id = c.domain_id
         ORDER BY c.domain_id, c.identifier_hmac",
    )
    .bind(records)
    .fetch_all(&mut *connection)
    .await?;
    rows.into_iter()
        .map(|(domain, system, hmac, sealed, plain, alone)| {
            let value = opened(store, domain, sealed, plain)?;
            Ok(Number {
                system,
                value,
                hmac,
                alone,
            })
        })
        .collect()
}

/// Opens a number of `domain`, which the store holds as `sealed` or as `plain`.
pub(super) fn opened(
    store: &Store,
    domain: Uuid,
    sealed: Option<Vec<u8>>,
    plain: Option<String>,
) -> Result<IdentifierValue, SealError> {
    match sealed {
        Some(sealed) => store.sealer().open(domain, &sealed),
        None => plain
            .and_then(IdentifierValue::new)
            .ok_or(SealError::Malformed),
    }
}

/// Keeps the subscriptions from being ended by somebody else until the erasure is
/// committed, so that no message of it is written for one that nobody sends to.
pub(super) async fn hold(connection: &mut PgConnection) -> Result<(), EraseError> {
    // NOTE: PostgreSQL 18 §13.3.2: KEY SHARE waits for a FOR UPDATE and stands beside an
    // update of the status, so the sender goes on.
    sqlx::query(
        "SELECT 1 FROM pix.subscription
         WHERE deleted_at IS NULL OR ending_until IS NOT NULL ORDER BY id FOR KEY SHARE",
    )
    .execute(connection)
    .await?;
    Ok(())
}

/// Withdraws every waiting message that tells of one of `touched` or holds one of
/// `numbers`, and returns them, with the persons they told of.
///
/// A row does not say whom it tells of, so that no feed pays for saying it; an erasure
/// opens each waiting one instead. An HL7 v2 message names a person by the numbers
/// alone, and one of another domain can have the same value, so the persons who have it
/// in any domain are told of again. An XCPD answer names its patient by numbers and
/// demographics, so there a number that another record carries too counts as well; the
/// community that asked asks again.
///
/// Whose a pseudonym is was said once, so a subscriber whose withdrawn message said it is
/// sent the last word on each.
pub(super) async fn withdraw(
    connection: &mut PgConnection,
    store: &Store,
    touched: &[Uuid],
    numbers: &[Number],
) -> Result<(Vec<Uuid>, BTreeSet<Uuid>), EraseError> {
    let waiting: Vec<(Uuid, String, Vec<u8>)> = sqlx::query_as(
        "SELECT id, channel, payload_sealed FROM pix.outbox
         WHERE delivered_at IS NULL AND abandoned_at IS NULL ORDER BY id FOR UPDATE",
    )
    .fetch_all(&mut *connection)
    .await?;
    let mut withdrawn = Vec::new();
    let mut told = BTreeSet::new();
    let mut values = BTreeSet::new();
    for (id, channel, sealed) in waiting {
        let payload =
            store
                .sealer()
                .open(id, &sealed)
                .map_err(|source| EraseError::Unreadable {
                    message: id,
                    source,
                })?;
        let text = payload.expose();
        let answer = channel == Channel::Xcpd.as_str();
        let found: Vec<&str> = numbers
            .iter()
            .filter(|number| number.alone || answer)
            .map(|number| number.value.expose())
            .filter(|value| names(text, value))
            .collect();
        let ids = ids_in(text);
        if found.is_empty() && !touched.iter().any(|person| ids.contains(person)) {
            continue;
        }
        withdrawn.push(id);
        if !answer {
            told.extend(ids);
            values.extend(found);
        }
    }
    if !withdrawn.is_empty() {
        let undecided: Vec<Uuid> = sqlx::query_scalar(
            "WITH gone AS (
                 UPDATE pix.outbox SET abandoned_at = now(), last_failure = $2
                 WHERE id = ANY($1) RETURNING subscription_id, decides
             )
             SELECT DISTINCT subscription_id FROM gone
             WHERE decides AND subscription_id IS NOT NULL ORDER BY subscription_id",
        )
        .bind(&withdrawn)
        .bind(WITHDRAWN)
        .fetch_all(&mut *connection)
        .await?;
        for subscription in undecided {
            load::questions(connection, subscription).await?;
        }
    }
    told.extend(holders(connection, store, values).await?);
    Ok((withdrawn, told))
}

/// Returns the persons with a record of one of `values` in any domain.
async fn holders(
    connection: &mut PgConnection,
    store: &Store,
    values: BTreeSet<&str>,
) -> Result<Vec<Uuid>, EraseError> {
    if values.is_empty() {
        return Ok(Vec::new());
    }
    let domains: Vec<Uuid> = sqlx::query_scalar("SELECT id FROM pix.identifier_domain ORDER BY id")
        .fetch_all(&mut *connection)
        .await?;
    let mut holders = Vec::new();
    for value in values.into_iter().filter_map(IdentifierValue::new) {
        let hmacs: Vec<_> = domains
            .iter()
            .map(|domain| store.sealer().hmac(*domain, &value).to_vec())
            .collect();
        let persons: Vec<Uuid> = sqlx::query_scalar(
            "SELECT l.person_id FROM unnest($1::uuid[], $2::bytea[]) AS n (domain_id, hmac)
             JOIN pix.source_record r
               ON r.domain_id = n.domain_id AND r.identifier_hmac = n.hmac
             JOIN pix.link l ON l.record_id = r.id AND upper_inf(l.valid)",
        )
        .bind(&domains)
        .bind(&hmacs)
        .fetch_all(&mut *connection)
        .await?;
        holders.extend(persons);
    }
    Ok(holders)
}

/// Returns each UUID `text` holds.
fn ids_in(text: &str) -> BTreeSet<Uuid> {
    text.split(|letter: char| !letter.is_ascii_hexdigit() && letter != '-')
        .filter(|word| word.len() == 36)
        .filter_map(|word| Uuid::parse_str(word).ok())
        .collect()
}

/// Whether the message `text` holds the number `value` as a whole: a component of an
/// HL7 v2 `CX`, or a quoted value of JSON or XML.
fn names(text: &str, value: &str) -> bool {
    text.match_indices(value).any(|(at, found)| {
        let before = text.get(..at).and_then(|before| before.chars().next_back());
        let after = text
            .get(at.saturating_add(found.len())..)
            .and_then(|after| after.chars().next());
        matches!(
            (before, after),
            (Some('|' | '~'), Some('^')) | (Some('"'), Some('"'))
        )
    })
}

/// Ends each live subscription that asks for one of `gone` or one of `numbers`, empties it
/// and those that ended before, and returns the ones it ended.
///
/// The messages of the erasure are written by now, and go out first ([`ending`]).
pub(super) async fn unasked(
    connection: &mut PgConnection,
    gone: &BTreeSet<PersonId>,
    numbers: &[Number],
) -> Result<Vec<Ended>, EraseError> {
    let mut rows: Vec<(Uuid, String)> =
        sqlx::query_as("SELECT id, criteria FROM pix.subscription ORDER BY id")
            .fetch_all(&mut *connection)
            .await?;
    rows.retain(|(_, criteria)| asks_for(criteria, gone, numbers));
    let ids: Vec<Uuid> = rows.into_iter().map(|(id, _)| id).collect();
    let mut ended = Vec::new();
    for id in &ids {
        ended.extend(ending::end(connection, *id, Ender::Administrator).await?);
    }
    if !ids.is_empty() {
        sqlx::query(
            "UPDATE pix.subscription SET criteria = '', resource = '{}' WHERE id = ANY($1)",
        )
        .bind(&ids)
        .execute(connection)
        .await?;
    }
    Ok(ended)
}

/// Returns whom the act `act` tells and whom it does not, once it wrote its messages,
/// withdrew `messages` and ended `ended`.
///
/// A subscriber held the person when a message to it was withdrawn or its criteria named
/// them, so one with no message of the act is not told. One that is ending is sent a
/// deletion alone, and so is one past the end its subscriber stated: each is named without
/// one, whatever its criteria were, since it can hold the person. An ITI-10 notification
/// names the numbers that are left alone, so a consumer without one is not told either. A
/// message about somebody else tells nobody of the act.
pub(super) async fn recipients(
    connection: &mut PgConnection,
    store: &Store,
    act: Uuid,
    messages: &[Uuid],
    ended: &[Ended],
) -> Result<Recipients, EraseError> {
    let waiting: Vec<String> = sqlx::query_scalar(
        "SELECT DISTINCT destination FROM pix.outbox
         WHERE erasure = $1 AND news <> 'other'
           AND delivered_at IS NULL AND abandoned_at IS NULL",
    )
    .bind(act)
    .fetch_all(&mut *connection)
    .await?;
    let waiting: BTreeSet<String> = waiting.into_iter().collect();
    let ids: Vec<Uuid> = ended.iter().map(|one| one.id).collect();
    let passed: Vec<String> = sqlx::query_scalar(concat!(
        "SELECT DISTINCT s.endpoint FROM pix.subscription s
         WHERE (s.id = ANY($2) OR s.ending_until IS NOT NULL
                OR (s.deleted_at IS NULL AND ",
        past_end!(),
        ")
                OR s.id IN (SELECT o.subscription_id FROM pix.outbox o WHERE o.id = ANY($3)))
           AND NOT EXISTS (SELECT 1 FROM pix.outbox w
                WHERE w.subscription_id = s.id AND w.erasure = $1 AND w.news <> 'other'
                  AND w.delivered_at IS NULL AND w.abandoned_at IS NULL)"
    ))
    .bind(act)
    .bind(&ids)
    .bind(messages)
    .fetch_all(connection)
    .await?;
    let consumers = store.consumers().into_iter();
    let mut untold: BTreeSet<String> = consumers
        .flat_map(|settings| settings.consumers.iter())
        .map(|consumer| consumer.name.clone())
        .filter(|name| !waiting.contains(name))
        .collect();
    let shown = |endpoints: Vec<String>| endpoints.into_iter().map(|one| recipient(&one));
    untold.extend(shown(passed));
    Ok(Recipients {
        waiting: shown(waiting.into_iter().collect()).collect(),
        untold,
    })
}

/// The recipient `destination` without the credentials an endpoint can hold; an HL7 v2
/// consumer has a name.
fn recipient(destination: &str) -> String {
    if destination.starts_with("http") {
        subscription::address(destination)
    } else {
        destination.to_owned()
    }
}

/// Whether `criteria` ask for one of `gone` by id, or for one of `numbers` that no other
/// record carries.
///
/// A number without its system, or said to have none, is the number still.
fn asks_for(criteria: &str, gone: &BTreeSet<PersonId>, numbers: &[Number]) -> bool {
    match Criteria::parse(criteria) {
        Ok(Criteria::Id(id)) => {
            Uuid::parse_str(&id).is_ok_and(|id| gone.contains(&PersonId::from_uuid(id)))
        }
        Ok(Criteria::Identifier {
            system,
            value: Some(value),
        }) => {
            let system = system.filter(|system| !system.is_empty());
            numbers.iter().any(|number| {
                number.alone
                    && number.value.expose() == value.expose_secret()
                    && system
                        .as_ref()
                        .is_none_or(|system| *system == number.system)
            })
        }
        _ => false,
    }
}

/// Writes the messages of `changes`, which are `news` of the erasure, and marks each as such.
///
/// A subscriber that is off takes its messages when it comes back. The erasure withdrew
/// what waited for it, so without this it would keep the person for good (GDPR Art. 19).
/// One that is ending is told of a deletion alone, which holds no demographics.
pub(super) async fn tell(
    connection: &mut PgConnection,
    store: &Store,
    changes: &[Change],
    news: News,
) -> Result<(), EraseError> {
    let audience = match news {
        News::Deletion => Audience::Deleted,
        News::Stays | News::Other => Audience::Holding,
    };
    marked(connection, news.as_str()).await?;
    notify::notify(&mut *connection, store, changes).await?;
    announce::feed(connection, store, changes, audience).await?;
    marked(connection, "").await
}

/// Tells every other patient whose a pseudonym could have been that goes with `gone` the last word
/// on it, for each subscription whose load is not over: that load finds it no more (#1473).
///
/// Each of them has a message of their own, so the erasure of one leaves the word of the others.
pub(super) async fn last_words(
    connection: &mut PgConnection,
    store: &Store,
    gone: &[Uuid],
) -> Result<(), EraseError> {
    let asked: Vec<(Uuid, Uuid)> = sqlx::query_as(
        "SELECT DISTINCT s.domain_id, p.id
         FROM pix.pseudonym s JOIN pix.pseudonym_question q ON q.value = s.value
         CROSS JOIN LATERAL (SELECT q.first_person UNION ALL
                             SELECT o.person FROM pix.pseudonym_question_other o
                             WHERE o.question = q.id) AS p (id)
         WHERE s.person_id = ANY($1) AND p.id <> ALL($1)
         ORDER BY s.domain_id, p.id",
    )
    .bind(gone)
    .fetch_all(&mut *connection)
    .await?;
    if asked.is_empty() {
        return Ok(());
    }
    let loading: BTreeSet<(Uuid, Uuid)> = sqlx::query_as::<_, (Uuid, Uuid)>(
        "SELECT domain_id, subscription_id FROM pix.pseudonym_load
         WHERE domain_id IS NOT NULL AND done_at IS NULL",
    )
    .fetch_all(&mut *connection)
    .await?
    .into_iter()
    .collect();
    let subscriptions = subscription::fed_in(&mut *connection, Audience::Holding).await?;
    marked(connection, News::Other.as_str()).await?;
    for (domain, patient) in asked {
        let mut waiting = subscriptions.clone();
        waiting.retain(|fed| loading.contains(&(domain, fed.id)));
        let persons = load::active(connection, &[patient]).await?;
        let told = (persons.as_slice(), domain, Questions::All);
        announce::tell_pseudonyms(connection, store, told, &waiting).await?;
    }
    marked(connection, "").await
}

/// Has each message the transaction writes from here on be the `news` of the erasure.
async fn marked(connection: &mut PgConnection, news: &str) -> Result<(), EraseError> {
    sqlx::query("SELECT set_config('pix.erasure_news', $1, true)")
        .bind(news)
        .execute(connection)
        .await?;
    Ok(())
}

/// Returns each of `persons` who is served with a death that another record than the one that leads
/// states, with the digest of it, so that an erasure that ends or changes one is told.
pub(super) async fn deaths(
    connection: &mut PgConnection,
    persons: &[Uuid],
) -> Result<BTreeSet<(Uuid, i64)>, EraseError> {
    let rows: Vec<(Uuid, i64)> = sqlx::query_as(
        "SELECT person_id, hashtextextended(deceased::text, 0) FROM pix.person_served
         WHERE person_id = ANY($1) AND deceased IS NOT NULL",
    )
    .bind(persons)
    .fetch_all(&mut *connection)
    .await?;
    Ok(rows.into_iter().collect())
}

/// Returns the change that tells of each of `told` who is a person still, as they are now.
pub(super) async fn standing(
    connection: &mut PgConnection,
    told: &BTreeSet<Uuid>,
) -> Result<Vec<Change>, EraseError> {
    let told: Vec<Uuid> = told.iter().copied().collect();
    let rows: Vec<(Uuid, bool)> = sqlx::query_as(
        "SELECT id, status = 'merged' FROM pix.person WHERE id = ANY($1) ORDER BY id",
    )
    .bind(&told)
    .fetch_all(&mut *connection)
    .await?;
    Ok(rows
        .into_iter()
        .map(|(id, merged)| {
            let person = PersonId::from_uuid(id);
            if merged {
                Change::Merged(person)
            } else {
                Change::Updated(person)
            }
        })
        .collect())
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;

    use uuid::Uuid;

    use super::{Number, asks_for, ids_in, names};
    use crate::store::record::PersonId;
    use crate::store::seal::IdentifierValue;

    #[test]
    fn a_number_is_found_as_a_whole_value_alone() {
        assert!(names("PID|1||H-1^^^HOSP&2.999&ISO||", "H-1"));
        assert!(names("PID|1||X^^^A~H-1^^^HOSP||", "H-1"));
        assert!(names(r#"{"value":"H-1"}"#, "H-1"));
        for other in ["PID|1||H-12^^^HOSP||", "PID|1||AH-1^^^HOSP||", "H-1"] {
            assert!(!names(other, "H-1"), "{other}");
        }
    }

    #[test]
    fn the_ids_of_a_message_are_read_from_its_references_and_ids() {
        let id = "01a2c095-4122-762b-a625-efacdbc53f90";
        let message = format!(r#"{{"id":"{id}","reference":"Patient/{id}","date":"2026-12-29"}}"#);
        assert_eq!(1, ids_in(&message).len());
    }

    /// Whether `criteria` ask for the person `7…7` or the number `H,1` of the hospital,
    /// which `alone` says no other record carries.
    fn asked(criteria: &str, alone: bool) -> bool {
        let gone = BTreeSet::from([PersonId::from_uuid(Uuid::from_u128(7))]);
        let number = Number {
            system: String::from("urn:oid:2.999.1"),
            value: IdentifierValue::new("H,1").expect("a value"),
            hmac: Vec::new(),
            alone,
        };
        asks_for(criteria, &gone, &[number])
    }

    #[test]
    fn criteria_name_a_number_in_every_form_fhir_gives_it() {
        for criteria in [
            r"Patient?identifier=urn:oid:2.999.1|H\,1",
            "Patient?identifier=urn%3Aoid%3A2.999.1%7CH%5C%2C1",
            r"Patient?identifier=H\,1",
            r"Patient?identifier=|H\,1",
            "Patient?_id=00000000-0000-0000-0000-000000000007",
        ] {
            assert!(asked(criteria, true), "{criteria}");
        }
    }

    #[test]
    fn criteria_that_ask_for_somebody_else_name_nobody() {
        for criteria in [
            "Patient",
            r"Patient?identifier=urn:oid:2.999.1|H\,12",
            r"Patient?identifier=urn:oid:2.999.2|H\,1",
            "Patient?identifier=urn:oid:2.999.1|",
            "Patient?_id=00000000-0000-0000-0000-000000000008",
        ] {
            assert!(!asked(criteria, true), "{criteria}");
        }
        assert!(!asked(r"Patient?identifier=H\,1", false), "it is shared");
    }
}
