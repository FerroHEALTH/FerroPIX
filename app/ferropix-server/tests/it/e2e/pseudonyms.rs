// SPDX-FileCopyrightText: Cadasto B.V.
// SPDX-License-Identifier: BUSL-1.1

//! Pseudonyms over PostgreSQL 19 (#114, #115), behind `FERROPIX_E2E`:
//! - an ITI-83 query from a domain's consumer that names the domain as
//!   `targetSystem` mints the person's pseudonym on the first ask and answers
//!   the same value on every later one, by GET and by POST;
//! - only a domain's consumer reads its pseudonyms (#339): another Consumer
//!   naming the domain gets none and mints none, and a query naming no
//!   `targetSystem` mints nothing and carries the caller's own domains
//!   alone;
//! - a retired domain answers `targetSystem not found`;
//! - parallel first asks yield one pseudonym;
//! - a mint is its own audit record;
//! - a pseudonym resolves to the survivor while merged and back after the
//!   revert;
//! - the reverse resolution is a steward action and a disclosure;
//! - no pseudonym reaches the log.
//!
//! Every name, date and identifier is synthetic.
#![expect(
    clippy::disallowed_types,
    reason = "the test seam: the answers are read as JSON values"
)]

use std::collections::BTreeSet;

use ferropix_operator_api::pseudonym::PseudonymDomainPage;
use ferropix_server::config::section::pseudonym::{Clients, PseudonymSeed};
use ferropix_server::feed::Context;
use ferropix_server::feed::merging::{self, MergeRequest};
use ferropix_server::store::record::{Channel, PersonId};
use ferropix_server::store::{Store, pseudonym};
use ferropix_testkit::containers::e2e_enabled;
use ferropix_testkit::synthetic::{HOSPITAL_DOMAIN, LABORATORY_DOMAIN};
use http::{Method, StatusCode, header};
use serde_json::Value;
use uuid::Uuid;

use super::decisions::{fed, patient};
use super::leak::Capture;
use super::operator::{get, post};
use super::pixm::{Answer, Harness, pix_parameters, pix_uri, synthetic_seeds};
use crate::auth::bearer;

/// The clinical domain's namespace.
pub(super) const NAMESPACE: &str = "urn:oid:2.999.7.1";

/// The client of the clinical record, a consumer of the clinical domain.
pub(super) const EHR: &str = "synthetic-ehr";

/// The client of the interface engine, the domain's other consumer.
const BRIDGE: &str = "synthetic-bridge";

/// The client a query over many patients asks with, which only reads.
pub(super) const COHORT: &str = "synthetic-cohort";

/// The research domain's namespace.
pub(super) const RESEARCH: &str = "urn:oid:2.999.7.2";

/// The client the research domain's pseudonyms are minted for.
pub(super) const REGISTRY: &str = "synthetic-registry";

/// A Consumer that is no pseudonymisation domain's consumer.
pub(super) const OTHER: &str = "synthetic-consumer";

/// Starts the harness with the clinical pseudonymisation domain.
pub(super) async fn started() -> Harness {
    let harness = Harness::start(synthetic_seeds()).await;
    clinical(&harness.store).await;
    harness
}

/// Seeds `store` with the clinical pseudonymisation domain.
pub(super) async fn clinical(store: &Store) {
    pseudonym::seed(
        store,
        &[PseudonymSeed {
            namespace: NAMESPACE.to_owned(),
            name: String::from("Clinical domain"),
            clients: Clients {
                consumers: vec![EHR.to_owned(), BRIDGE.to_owned()],
                readers: vec![COHORT.to_owned()],
            },
            subscribers: Vec::new(),
        }],
    )
    .await
    .expect("the domain is seeded");
}

/// A Consumer token of `client`.
pub(super) fn token(harness: &Harness, client: &str) -> String {
    bearer(&harness.issuer.token(client, "system/Patient.rs"))
}

/// ITI-83 by GET from the hospital's `value`, as `client`, asking `targets`.
pub(super) async fn ask(harness: &Harness, client: &str, value: &str, targets: &[&str]) -> Answer {
    harness
        .send(
            Method::GET,
            &pix_uri(HOSPITAL_DOMAIN, value, targets),
            Some(&token(harness, client)),
            &[(header::ACCEPT, "application/fhir+json")],
            None,
        )
        .await
}

/// ITI-83 by POST from the hospital's `value`, as `client`, asking `targets`.
async fn ask_posted(harness: &Harness, client: &str, value: &str, targets: &[&str]) -> Answer {
    harness
        .send(
            Method::POST,
            "/fhir/Patient/$ihe-pix",
            Some(&token(harness, client)),
            &[
                (header::CONTENT_TYPE, "application/fhir+json"),
                (header::ACCEPT, "application/fhir+json"),
            ],
            Some(pix_parameters(HOSPITAL_DOMAIN, value, targets)),
        )
        .await
}

/// The pseudonyms of the clinical domain an ITI-83 answer carries.
pub(super) fn pseudonyms(answer: &Answer) -> Vec<String> {
    pseudonyms_in(answer, NAMESPACE)
}

/// The pseudonyms of the domain `namespace` an ITI-83 answer carries.
pub(super) fn pseudonyms_in(answer: &Answer, namespace: &str) -> Vec<String> {
    assert_eq!(StatusCode::OK, answer.status, "{}", answer.body);
    answer
        .identifiers()
        .into_iter()
        .filter_map(|identifier| {
            identifier
                .strip_prefix(&format!("{namespace}|"))
                .map(str::to_owned)
        })
        .collect()
}

/// The pseudonyms of the clinical domain an ITI-83 answer carries, the
/// current ones and the ones it states as `old`.
pub(super) fn current_and_old(answer: &Answer) -> (Vec<String>, Vec<String>) {
    assert_eq!(StatusCode::OK, answer.status, "{}", answer.body);
    let body = answer.json();
    let stated: Vec<(String, bool)> = body["parameter"]
        .as_array()
        .into_iter()
        .flatten()
        .map(|parameter| &parameter["valueIdentifier"])
        .filter(|identifier| identifier["system"] == NAMESPACE)
        .map(|identifier| {
            let value = identifier["value"].as_str().unwrap_or_default();
            (value.to_owned(), identifier["use"] == "old")
        })
        .collect();
    let of = |wanted: bool| {
        stated
            .iter()
            .filter(|(_, old)| *old == wanted)
            .map(|(value, _)| value.clone())
            .collect()
    };
    (of(false), of(true))
}

/// Seeds the research domain beside the clinical one.
pub(super) async fn research(harness: &Harness) {
    pseudonym::seed(
        &harness.store,
        &[PseudonymSeed {
            namespace: RESEARCH.to_owned(),
            name: String::from("Research domain"),
            clients: Clients {
                consumers: vec![REGISTRY.to_owned()],
                readers: Vec::new(),
            },
            subscribers: Vec::new(),
        }],
    )
    .await
    .expect("the research domain is seeded");
}

/// ITI-83 by GET from the laboratory's `L-704`, as the clinical domain's
/// consumer, asking its pseudonym.
pub(super) async fn lab_ask(harness: &Harness) -> Answer {
    harness
        .send(
            Method::GET,
            &pix_uri(LABORATORY_DOMAIN, "L-704", &[NAMESPACE]),
            Some(&token(harness, EHR)),
            &[(header::ACCEPT, "application/fhir+json")],
            None,
        )
        .await
}

/// The rows of the pseudonym table.
pub(super) async fn minted(harness: &Harness) -> i64 {
    sqlx::query_scalar("SELECT count(*) FROM pix.pseudonym")
        .fetch_one(harness.store.pool())
        .await
        .expect("the pseudonyms count")
}

/// Feeds the hospital's `value` for a patient of `family`.
pub(super) async fn hospital(harness: &Harness, value: &str, family: &str) {
    fed(
        harness,
        HOSPITAL_DOMAIN,
        value,
        &patient(HOSPITAL_DOMAIN, value, family, "Ada", "1971-03-05"),
    )
    .await;
}

/// The person the record of `value` is in.
pub(super) async fn person_of(harness: &Harness, value: &str) -> Uuid {
    sqlx::query_scalar(
        "SELECT l.person_id FROM pix.link l JOIN pix.source_record r ON r.id = l.record_id
         WHERE upper_inf(l.valid) AND r.identifier_value = $1",
    )
    .bind(value)
    .fetch_one(harness.store.pool())
    .await
    .expect("the record's person")
}

/// The body that resolves `value` in [`NAMESPACE`] with a steward's reason.
fn resolve(value: &str) -> String {
    serde_json::json!({
        "namespace": NAMESPACE,
        "pseudonym": value,
        "reason": "Synthfamily asked by phone"
    })
    .to_string()
}

/// Holds the domain's page while one of its two persons is merged into
/// the other and one resolution is made.
async fn merged_page(harness: &Harness) {
    let page = domain_page(harness).await;
    assert_eq!(2, page.added_this_month, "two pseudonyms minted this month");
    assert_eq!(
        1, page.repointed_this_month,
        "the merged person's re-points"
    );
    assert_eq!(1, page.domain.resolutions_30d);
    assert_eq!(
        vec!["Synthfamily asked by phone"],
        page.latest
            .iter()
            .map(|entry| entry.reason.as_str())
            .collect::<Vec<_>>()
    );
}

/// Holds the domain's page once the merge is undone and `pseudonym`
/// resolved again.
async fn reverted_page(harness: &Harness, pseudonym: &str) {
    let page = domain_page(harness).await;
    assert_eq!(
        0, page.repointed_this_month,
        "an undone merge re-points nothing"
    );
    assert_eq!(2, page.domain.resolutions_30d);
    assert_eq!(2, page.latest.len(), "the newest first, both listed");
    assert!(
        !serde_json::to_string(&page)
            .expect("JSON")
            .contains(pseudonym),
        "the page names no pseudonym"
    );
}

/// Reads the page of the domain [`NAMESPACE`] through the operator API.
async fn domain_page(harness: &Harness) -> PseudonymDomainPage {
    let id: Uuid = sqlx::query_scalar("SELECT id FROM pix.pseudonym_domain WHERE namespace = $1")
        .bind(NAMESPACE)
        .fetch_one(harness.store.pool())
        .await
        .expect("the domain");
    let answer = get(harness, &format!("/operator/pseudonym-domains/{id}")).await;
    assert_eq!(StatusCode::OK, answer.status, "{}", answer.body);
    serde_json::from_str(&answer.body).expect("a pseudonym domain page")
}

/// The records of the audit trail that disclose a pseudonym's person.
pub(super) async fn disclosure_records(harness: &Harness) -> usize {
    harness
        .audit_texts()
        .await
        .iter()
        .filter(|text| text.contains("PrivacyDisclosure") && text.contains("pseudonym-resolution"))
        .count()
}

/// The records of the audit trail that name a minted pseudonym.
pub(super) async fn mint_records(harness: &Harness) -> usize {
    harness
        .audit_texts()
        .await
        .iter()
        .filter(|text| text.contains("IHE.BasicAudit.Create") && text.contains("\"pseudonym\""))
        .count()
}

#[tokio::test]
async fn the_consumer_mints_on_the_first_ask_and_reads_the_same_value_after() {
    if !e2e_enabled() {
        return;
    }
    let harness = started().await;
    hospital(&harness, "H-701", "Kroonenberg").await;
    let first = pseudonyms(&ask(&harness, EHR, "H-701", &[NAMESPACE]).await);
    assert_eq!(1, first.len(), "the pseudonym is answered");
    assert!(Uuid::parse_str(&first[0]).is_ok(), "a UUID");
    assert_eq!(
        1,
        mint_records(&harness).await,
        "the mint is its own record"
    );
    assert_eq!(
        first,
        pseudonyms(&ask_posted(&harness, EHR, "H-701", &[NAMESPACE]).await),
        "the same value by POST"
    );
    assert_eq!(
        first,
        pseudonyms(&ask(&harness, EHR, "H-701", &[NAMESPACE]).await)
    );
    assert_eq!(1, minted(&harness).await);
    assert_eq!(1, mint_records(&harness).await, "no mint, no record");
    assert_eq!(
        first,
        pseudonyms(&ask(&harness, EHR, "H-701", &[]).await),
        "the consumer's own minted pseudonym is among every identifier"
    );
    assert_eq!(
        first,
        pseudonyms(&ask_posted(&harness, EHR, "H-701", &[]).await),
        "and by POST"
    );
}

#[tokio::test]
async fn two_consumers_of_a_domain_read_one_pseudonym_each_under_its_own_name() {
    if !e2e_enabled() {
        return;
    }
    let harness = started().await;
    for index in 0..8 {
        let value = format!("H-76{index}");
        hospital(&harness, &value, "Kroonenberg").await;
        let (record, engine) = tokio::join!(
            ask(&harness, EHR, &value, &[NAMESPACE]),
            ask_posted(&harness, BRIDGE, &value, &[NAMESPACE]),
        );
        let (record, engine) = (pseudonyms(&record), pseudonyms(&engine));
        assert_eq!(
            1,
            record.len(),
            "{value}: the first ask of both is answered"
        );
        assert_eq!(record, engine, "{value}: with one pseudonym");
    }
    assert_eq!(8, minted(&harness).await, "one for each person");
    assert_eq!(8, mint_records(&harness).await, "and one record for each");
    hospital(&harness, "H-769", "Kroonenberg").await;
    let first = pseudonyms(&ask(&harness, BRIDGE, "H-769", &[NAMESPACE]).await);
    assert_eq!(1, first.len(), "the engine may ask before the record does");
    assert_eq!(
        first,
        pseudonyms(&ask(&harness, EHR, "H-769", &[]).await),
        "and the record reads what it minted"
    );
    let records = harness.audit_texts().await;
    let of = |client: &str| {
        records
            .iter()
            .filter(|text| text.contains("ITI-83") && text.contains(client))
            .count()
    };
    assert_eq!((9, 9), (of(EHR), of(BRIDGE)), "each read names its client");
}

#[tokio::test]
async fn a_client_that_only_reads_causes_no_pseudonym_and_reads_the_one_there_is() {
    if !e2e_enabled() {
        return;
    }
    let harness = started().await;
    hospital(&harness, "H-770", "Kroonenberg").await;
    for answer in [
        ask(&harness, COHORT, "H-770", &[NAMESPACE]).await,
        ask_posted(&harness, COHORT, "H-770", &[NAMESPACE]).await,
        ask(&harness, COHORT, "H-770", &[]).await,
    ] {
        assert_eq!(
            Vec::<String>::new(),
            pseudonyms(&answer),
            "a person nobody registered has none"
        );
    }
    assert_eq!(0, minted(&harness).await, "and a question makes none");
    let made = pseudonyms(&ask(&harness, EHR, "H-770", &[NAMESPACE]).await);
    assert_eq!(1, made.len());
    assert_eq!(
        made,
        pseudonyms(&ask(&harness, COHORT, "H-770", &[NAMESPACE]).await)
    );
    assert_eq!(
        made,
        pseudonyms(&ask(&harness, COHORT, "H-770", &[]).await),
        "among every identifier too"
    );
}

#[tokio::test]
async fn another_consumer_never_reads_or_mints_a_domains_pseudonym() {
    if !e2e_enabled() {
        return;
    }
    let harness = started().await;
    hospital(&harness, "H-702", "Kroonenberg").await;
    let before = ask(&harness, OTHER, "H-702", &[NAMESPACE]).await;
    assert_eq!(
        Vec::<String>::new(),
        pseudonyms(&before),
        "no pseudonym, none minted"
    );
    assert_eq!(
        Vec::<String>::new(),
        pseudonyms(&ask(&harness, EHR, "H-702", &[]).await),
        "a query naming no targetSystem mints nothing"
    );
    assert_eq!(0, minted(&harness).await);
    let value = pseudonyms(&ask(&harness, EHR, "H-702", &[NAMESPACE]).await);
    assert_eq!(1, value.len(), "the consumer mints");
    for answer in [
        ask(&harness, OTHER, "H-702", &[NAMESPACE]).await,
        ask_posted(&harness, OTHER, "H-702", &[NAMESPACE]).await,
        ask(&harness, OTHER, "H-702", &[]).await,
        ask_posted(&harness, OTHER, "H-702", &[]).await,
    ] {
        assert_eq!(
            Vec::<String>::new(),
            pseudonyms(&answer),
            "another Consumer never reads the minted value"
        );
        assert!(
            !answer.body.contains(&value[0]),
            "the pseudonym is nowhere in the answer"
        );
    }
    assert_eq!(1, minted(&harness).await, "another Consumer mints nothing");
}

#[tokio::test]
async fn a_query_naming_no_target_carries_the_callers_own_domain_alone() {
    if !e2e_enabled() {
        return;
    }
    let harness = started().await;
    research(&harness).await;
    hospital(&harness, "H-708", "Kroonenberg").await;
    let clinical = pseudonyms(&ask(&harness, EHR, "H-708", &[NAMESPACE]).await);
    let registry = pseudonyms_in(
        &ask(&harness, REGISTRY, "H-708", &[RESEARCH]).await,
        RESEARCH,
    );
    assert_eq!(
        (1, 1),
        (clinical.len(), registry.len()),
        "one in each domain"
    );
    assert_eq!(2, minted(&harness).await);
    for answer in [
        ask(&harness, EHR, "H-708", &[]).await,
        ask_posted(&harness, EHR, "H-708", &[]).await,
    ] {
        assert_eq!(clinical, pseudonyms(&answer), "the caller's own domain");
        assert_eq!(
            Vec::<String>::new(),
            pseudonyms_in(&answer, RESEARCH),
            "never another domain's"
        );
    }
    for answer in [
        ask(&harness, REGISTRY, "H-708", &[]).await,
        ask_posted(&harness, REGISTRY, "H-708", &[]).await,
    ] {
        assert_eq!(registry, pseudonyms_in(&answer, RESEARCH));
        assert_eq!(Vec::<String>::new(), pseudonyms(&answer));
    }
    let crossed = ask(&harness, EHR, "H-708", &[RESEARCH]).await;
    assert_eq!(
        Vec::<String>::new(),
        pseudonyms_in(&crossed, RESEARCH),
        "naming another consumer's domain reads nothing"
    );
    assert_eq!(2, minted(&harness).await, "nothing more is minted");
}

#[tokio::test]
async fn a_retired_domain_is_no_target_and_parallel_first_asks_mint_one() {
    if !e2e_enabled() {
        return;
    }
    let harness = started().await;
    hospital(&harness, "H-703", "Kroonenberg").await;
    let (first, second, third, fourth, fifth, sixth) = tokio::join!(
        ask(&harness, EHR, "H-703", &[NAMESPACE]),
        ask(&harness, EHR, "H-703", &[NAMESPACE]),
        ask_posted(&harness, EHR, "H-703", &[NAMESPACE]),
        ask(&harness, EHR, "H-703", &[NAMESPACE]),
        ask_posted(&harness, EHR, "H-703", &[NAMESPACE]),
        ask(&harness, EHR, "H-703", &[NAMESPACE]),
    );
    let values: BTreeSet<Vec<String>> = [first, second, third, fourth, fifth, sixth]
        .iter()
        .map(pseudonyms)
        .collect();
    assert_eq!(1, values.len(), "one value for every ask: {values:?}");
    assert_eq!(1, minted(&harness).await, "one pseudonym");
    assert_eq!(1, mint_records(&harness).await, "one mint, one record");

    sqlx::query("UPDATE pix.pseudonym_domain SET retired_at = now()")
        .execute(harness.store.pool())
        .await
        .expect("retired");
    let refused = ask(&harness, EHR, "H-703", &[NAMESPACE]).await;
    assert_eq!(StatusCode::FORBIDDEN, refused.status, "{}", refused.body);
    assert_eq!("targetSystem not found", refused.issue().1);
}

/// Asserts `count` resolutions, each a steward action with its reason and a disclosure record.
async fn resolutions_recorded(harness: &Harness, count: usize) {
    let actions: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM pix.steward_action WHERE kind = 'pseudonym-resolve' AND reason IS NOT NULL",
    )
    .fetch_one(harness.store.pool())
    .await
    .expect("the actions count");
    assert_eq!(
        Ok(count),
        usize::try_from(actions),
        "each resolution is a steward action"
    );
    assert_eq!(
        count,
        disclosure_records(harness).await,
        "and a disclosure record"
    );
}

#[tokio::test]
async fn a_pseudonym_resolves_to_the_survivor_while_merged_and_back_after_the_revert() {
    if !e2e_enabled() {
        return;
    }
    let capture = Capture::default();
    let _subscriber = tracing::subscriber::set_default(capture.subscriber());
    let harness = started().await;
    hospital(&harness, "H-704", "Kroonenberg").await;
    fed(
        &harness,
        LABORATORY_DOMAIN,
        "L-704",
        &patient(LABORATORY_DOMAIN, "L-704", "Verhoeven", "Bo", "1980-07-08"),
    )
    .await;
    let survivor = person_of(&harness, "H-704").await;
    let merged = person_of(&harness, "L-704").await;
    let kept = pseudonyms(&ask(&harness, EHR, "H-704", &[NAMESPACE]).await);
    let own = pseudonyms(&lab_ask(&harness).await);
    assert_ne!(kept, own, "two persons, two pseudonyms");

    let steward = Context {
        actor: String::from("synthetic-steward"),
        channel: Channel::Fhir,
        request_id: None,
        zone: None,
    };
    let version = |id: Uuid| {
        let store = harness.store.clone();
        async move {
            let mut connection = store.pool().acquire().await.expect("a connection");
            merging::version(&mut connection, PersonId::from_uuid(id))
                .await
                .expect("reads")
                .expect("a person")
        }
    };
    let request = MergeRequest {
        survivor: PersonId::from_uuid(survivor),
        survivor_version: version(survivor).await,
        merged: PersonId::from_uuid(merged),
        merged_version: version(merged).await,
        reason: String::from("one patient"),
    };
    let (transaction, change) = merging::merge(&harness.store, &request, &steward)
        .await
        .expect("merged");
    transaction.commit().await.expect("committed");
    assert_eq!(
        (kept.clone(), own.clone()),
        current_and_old(&lab_ask(&harness).await),
        "the merged identifier answers the survivor's pseudonym, and its own as an old one"
    );
    let resolved = post(&harness, "/operator/pseudonyms/resolve", &resolve(&own[0])).await;
    assert_eq!(StatusCode::OK, resolved.status, "{}", resolved.body);
    let resolution: Value = serde_json::from_str(&resolved.body).expect("JSON");
    assert_eq!(
        survivor.to_string(),
        resolution["person"],
        "the merged person's pseudonym resolves to the survivor"
    );
    merged_page(&harness).await;

    let (transaction, _reverted) = merging::revert(
        &harness.store,
        &merging::Undo {
            merge: change.merge,
            read: version(survivor).await,
            reason: String::from("two patients"),
            whose: None,
        },
        &steward,
    )
    .await
    .expect("reverted");
    transaction.commit().await.expect("committed");
    assert_eq!(
        (own.clone(), Vec::new()),
        current_and_old(&lab_ask(&harness).await),
        "its own again, alone"
    );
    assert_eq!(
        (kept.clone(), Vec::new()),
        current_and_old(&ask(&harness, EHR, "H-704", &[NAMESPACE]).await),
        "and so has the survivor"
    );
    let resolved = post(&harness, "/operator/pseudonyms/resolve", &resolve(&own[0])).await;
    let resolution: Value = serde_json::from_str(&resolved.body).expect("JSON");
    assert_eq!(merged.to_string(), resolution["person"]);
    reverted_page(&harness, &own[0]).await;

    resolutions_recorded(&harness, 2).await;
    let logs = capture.text();
    for value in kept.iter().chain(&own) {
        assert!(
            !logs.contains(value.as_str()),
            "a pseudonym reached the log"
        );
    }
}

#[tokio::test]
async fn a_survivor_without_a_pseudonym_gets_its_own_beside_the_merged_persons() {
    if !e2e_enabled() {
        return;
    }
    let harness = started().await;
    hospital(&harness, "H-705", "Kroonenberg").await;
    fed(
        &harness,
        LABORATORY_DOMAIN,
        "L-704",
        &patient(LABORATORY_DOMAIN, "L-704", "Verhoeven", "Bo", "1980-07-08"),
    )
    .await;
    let old = pseudonyms(&lab_ask(&harness).await);
    let survivor = person_of(&harness, "H-705").await.to_string();
    let merged = person_of(&harness, "L-704").await.to_string();
    let seen = super::merges::preview(&harness, &survivor, &merged).await;
    let made = super::merges::merge(&harness, &seen).await;
    assert_eq!(StatusCode::OK, made.status, "{}", made.body);

    let read = ask(&harness, COHORT, "H-705", &[NAMESPACE]).await;
    assert_eq!(
        (Vec::new(), old.clone()),
        current_and_old(&read),
        "a client that only reads makes none"
    );
    let named_none = ask(&harness, EHR, "H-705", &[]).await;
    assert_eq!((Vec::new(), old.clone()), current_and_old(&named_none));
    assert_eq!(1, minted(&harness).await);

    let (current, beside) = current_and_old(&ask(&harness, EHR, "H-705", &[NAMESPACE]).await);
    assert_eq!(1, current.len(), "the survivor gets one of its own");
    assert_ne!(old, current, "a pseudonym never passes to another person");
    assert_eq!(old, beside, "the merged person's stands beside it");
    assert_eq!(2, minted(&harness).await);
    for targets in [&[NAMESPACE][..], &[]] {
        let other = ask(&harness, OTHER, "H-705", targets).await;
        assert_eq!((Vec::new(), Vec::new()), current_and_old(&other));
        assert!(!other.body.contains(&old[0]), "nobody else gets either");
    }
}

#[tokio::test]
async fn an_administrator_adds_a_domain_and_a_steward_mints_in_it() {
    if !e2e_enabled() {
        return;
    }
    let harness = started().await;
    hospital(&harness, "H-705", "Kroonenberg").await;
    let created = harness
        .send(
            Method::POST,
            "/operator/pseudonym-domains",
            Some(&harness.admin()),
            &[(header::CONTENT_TYPE, "application/json")],
            Some(
                serde_json::json!({
                    "namespace": "urn:oid:2.999.7.2",
                    "name": "Research",
                    "reason": "a study"
                })
                .to_string(),
            ),
        )
        .await;
    assert_eq!(StatusCode::CREATED, created.status, "{}", created.body);
    let domain: Value = serde_json::from_str(&created.body).expect("JSON");
    let taken = harness
        .send(
            Method::POST,
            "/operator/pseudonym-domains",
            Some(&harness.admin()),
            &[(header::CONTENT_TYPE, "application/json")],
            Some(serde_json::json!({"namespace": HOSPITAL_DOMAIN, "name": "Clash"}).to_string()),
        )
        .await;
    assert_eq!(
        StatusCode::CONFLICT,
        taken.status,
        "an identifier domain holds it"
    );
    let person = person_of(&harness, "H-705").await;
    let body =
        serde_json::json!({"person": person.to_string(), "domain": domain["id"]}).to_string();
    let first = post(&harness, "/operator/pseudonyms", &body).await;
    assert_eq!(StatusCode::OK, first.status, "{}", first.body);
    let first: Value = serde_json::from_str(&first.body).expect("JSON");
    assert_eq!(true, first["created"]);
    let again: Value =
        serde_json::from_str(&post(&harness, "/operator/pseudonyms", &body).await.body)
            .expect("JSON");
    assert_eq!(
        false, again["created"],
        "a second mint returns the held one"
    );
    let listed = harness
        .send(
            Method::GET,
            "/operator/pseudonym-domains",
            Some(&harness.steward()),
            &[],
            None,
        )
        .await;
    let listed: Value = serde_json::from_str(&listed.body).expect("JSON");
    let research = listed["domains"]
        .as_array()
        .expect("domains")
        .iter()
        .find(|domain| domain["namespace"] == "urn:oid:2.999.7.2")
        .expect("listed");
    assert_eq!(1, research["pseudonyms"]);
}
