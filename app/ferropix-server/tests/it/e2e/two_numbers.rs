// SPDX-FileCopyrightText: Cadasto B.V.
// SPDX-License-Identifier: BUSL-1.1

//! The persons that hold two different numbers (#1244), over PostgreSQL 19.
//!
//! Behind `FERROPIX_E2E`: a person a Source's own merge or a changed record
//! gave a second number is counted, listed and named with who states each
//! number; a retired number and two passports are no finding; and the count
//! over 100,000 records answers within the request timeout. Every name, date
//! and identifier is synthetic.

use std::time::Instant;

use ferropix_operator_api::patient::IdentifierType;
use ferropix_operator_api::person::Person;
use ferropix_operator_api::persons::{Persons, TwoNumbers};
use ferropix_server::config::section::domain::{DomainKind, DomainSeed};
use ferropix_testkit::containers::e2e_enabled;
use ferropix_testkit::synthetic::{HOSPITAL_DOMAIN, LABORATORY_DOMAIN};
use fhir_types::codec::Value as Document;

use super::decisions::fed;
use super::operator::{document, get, post, views};
use super::pixm::{Harness, SOURCE, synthetic_seeds};
use super::{BSN_SYSTEM, bsn};

/// A domain of passport numbers, invented for these cases.
const PASSPORTS: &str = "urn:oid:2.999.1.9";

/// An identifier in the domain of the synthetic BSNs, the one at `index`,
/// with the members `more`.
fn national(index: usize, more: &str) -> String {
    let value = bsn(index);
    format!(
        r#"{{"system":"{BSN_SYSTEM}","value":"{}"{more}}}"#,
        value.expose()
    )
}

/// Feeds Sanne as `value` in `system`, carrying `identifiers`, with the
/// members `more`.
async fn feed(harness: &Harness, system: &str, value: &str, identifiers: &[String], more: &str) {
    let own = format!(r#"{{"system":"{system}","value":"{value}"}}"#);
    let all = std::iter::once(own)
        .chain(identifiers.iter().cloned())
        .collect::<Vec<_>>()
        .join(",");
    let body: Document = serde_json::from_str(&format!(
        r#"{{"resourceType":"Patient","identifier":[{all}],"name":[{{"family":"Wolderink","given":["Sanne"]}}],"gender":"female","birthDate":"1966-08-17"{more}}}"#
    ))
    .expect("a patient");
    fed(harness, system, value, &body).await;
}

/// The count the server answers.
pub(super) async fn counted(harness: &Harness) -> u64 {
    let answer = get(harness, "/operator/persons/two-numbers").await;
    document::<TwoNumbers>(&answer, "the count").persons
}

/// The one person the list's filter admits, as its page reads it.
async fn only(harness: &Harness) -> Person {
    let listed: Persons = document(
        &get(harness, "/operator/persons?two_numbers=true").await,
        "the persons with two numbers",
    );
    assert_eq!(1, listed.total, "one person holds two numbers");
    let posted: Persons = document(
        &post(
            harness,
            "/operator/persons/filter",
            r#"{"text":"Wolderink","two_numbers":true}"#,
        )
        .await,
        "the same with a name",
    );
    assert_eq!(listed.rows, posted.rows);
    let id = &listed.rows[0].id;
    document(
        &get(harness, &format!("/operator/persons/{id}")).await,
        "the person",
    )
}

/// The systems of the domains that state each number `person` holds in the
/// BSN domain, in order.
fn stated(person: &Person) -> Vec<Vec<&str>> {
    assert_eq!(1, person.conflicts.len(), "one domain");
    let conflict = &person.conflicts[0];
    assert_eq!(BSN_SYSTEM, conflict.domain.system);
    let mut stated: Vec<Vec<&str>> = conflict
        .numbers
        .iter()
        .map(|number| {
            number
                .stated_by
                .iter()
                .map(|domain| domain.system.as_str())
                .collect()
        })
        .collect();
    stated.sort();
    stated
}

#[tokio::test]
async fn a_record_whose_number_changed_gives_its_person_two() {
    if !e2e_enabled() {
        return;
    }
    let harness = Harness::start(synthetic_seeds()).await;
    feed(&harness, HOSPITAL_DOMAIN, "H-1", &[national(0, "")], "").await;
    feed(&harness, LABORATORY_DOMAIN, "L-1", &[national(0, "")], "").await;
    let seen = views(&harness).await;
    assert_eq!(0, counted(&harness).await, "both records state one number");
    assert_eq!(seen, views(&harness).await, "the count shows no person");
    feed(&harness, LABORATORY_DOMAIN, "L-1", &[national(1, "")], "").await;
    assert_eq!(1, counted(&harness).await);
    let person = only(&harness).await;
    assert_eq!(
        vec![vec![HOSPITAL_DOMAIN], vec![LABORATORY_DOMAIN]],
        stated(&person)
    );
    feed(&harness, LABORATORY_DOMAIN, "L-1", &[national(0, "")], "").await;
    assert_eq!(0, counted(&harness).await, "the source corrected it");
}

#[tokio::test]
async fn a_source_s_own_merge_gives_its_person_two() {
    if !e2e_enabled() {
        return;
    }
    let harness = Harness::start(synthetic_seeds()).await;
    feed(&harness, HOSPITAL_DOMAIN, "H-1", &[national(0, "")], "").await;
    feed(&harness, LABORATORY_DOMAIN, "L-1", &[national(0, "")], "").await;
    feed(&harness, HOSPITAL_DOMAIN, "H-2", &[national(1, "")], "").await;
    assert_eq!(0, counted(&harness).await, "two persons of one number each");
    let replaced = format!(
        r#","active":false,"link":[{{"other":{{"identifier":{{"system":"{HOSPITAL_DOMAIN}","value":"H-2"}}}},"type":"replaced-by"}}]"#
    );
    feed(
        &harness,
        HOSPITAL_DOMAIN,
        "H-1",
        &[national(0, "")],
        &replaced,
    )
    .await;
    assert_eq!(1, counted(&harness).await);
    let person = only(&harness).await;
    assert_eq!(
        vec![vec![HOSPITAL_DOMAIN], vec![LABORATORY_DOMAIN]],
        stated(&person)
    );
    assert!(person.undo.is_some(), "the merge can be undone");
}

#[tokio::test]
async fn a_retired_number_and_two_passports_are_no_finding() {
    if !e2e_enabled() {
        return;
    }
    let mut seeds = synthetic_seeds();
    seeds.push(DomainSeed {
        system: PASSPORTS.to_owned(),
        name: String::from("Synthetic passports"),
        kind: DomainKind::Authoritative,
        identifier_type: IdentifierType::Ppn,
        source_client_id: SOURCE.to_owned(),
        sensitive: true,
        time_zone: None,
    });
    let harness = Harness::start(seeds).await;
    let passport = |value: &str| format!(r#"{{"system":"{PASSPORTS}","value":"{value}"}}"#);
    feed(
        &harness,
        HOSPITAL_DOMAIN,
        "H-1",
        &[
            national(0, r#","use":"old""#),
            national(1, ""),
            passport("P-1"),
            passport("P-2"),
        ],
        "",
    )
    .await;
    assert_eq!(0, counted(&harness).await);
    let listed: Persons = document(&get(&harness, "/operator/persons").await, "every person");
    let id = &listed.rows[0].id;
    let person: Person = document(
        &get(&harness, &format!("/operator/persons/{id}")).await,
        "the person",
    );
    assert_eq!(0, person.conflicts.len());
}

#[tokio::test]
async fn the_count_and_the_list_over_100000_records_answer_within_the_request_timeout() {
    if !e2e_enabled() {
        return;
    }
    let harness = Harness::start(synthetic_seeds()).await;
    super::pdqm_search::paging::bulk(&harness.store, 100_000, "two", None).await;
    let numbers = super::domain(&harness.store, BSN_SYSTEM).await;
    sqlx::query(
        "INSERT INTO pix.carried_identifier
             (record_id, version, domain_id, identifier_hmac, identifier_value, key_id)
         SELECT r.id, 1, $1, sha256(convert_to(r.id::text || n, 'UTF8')), 'N-' || n, r.key_id
         FROM pix.source_record r
         CROSS JOIN generate_series(1, 2) n
         WHERE n = 1 OR get_byte(uuid_send(r.id), 0) = 0",
    )
    .bind(numbers.id.uuid())
    .execute(harness.store.pool())
    .await
    .expect("each record carries a number, some two");
    let filled: u64 = sqlx::query(
        "INSERT INTO pix.record_block (record_id, domain_id, active, removed, person_id, carried)
         SELECT r.id, r.domain_id, true, false, l.person_id,
                (SELECT string_agg(uuid_send(c.domain_id) || c.identifier_hmac, ''::bytea
                                   ORDER BY c.identifier_hmac)
                 FROM pix.carried_identifier c WHERE c.record_id = r.id)
         FROM pix.source_record r JOIN pix.link l ON l.record_id = r.id",
    )
    .execute(harness.store.pool())
    .await
    .expect("the head block rows")
    .rows_affected();
    assert_eq!(100_000, filled);
    let expected: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM pix.source_record WHERE get_byte(uuid_send(id), 0) = 0",
    )
    .fetch_one(harness.store.pool())
    .await
    .expect("the records with two");
    let timeout = ferrohealth_server::section::ServerSection::default()
        .request_timeout
        .get();
    let started = Instant::now();
    assert_eq!(u64::try_from(expected).unwrap(), counted(&harness).await);
    let count = started.elapsed();
    assert!(count < timeout, "the count took {count:?}");
    let started = Instant::now();
    let listed: Persons = document(
        &get(&harness, "/operator/persons?two_numbers=true").await,
        "the first page",
    );
    let page = started.elapsed();
    assert_eq!(u64::try_from(expected).unwrap(), listed.total);
    assert!(page < timeout, "the first page took {page:?}");
    eprintln!("100,000 records: the count in {count:?}, the first page in {page:?}");
}
