// SPDX-FileCopyrightText: Cadasto B.V.
// SPDX-License-Identifier: BUSL-1.1

//! The link of a master identity to a related person, a mother's to the one that
//! stands for her at her newborn (#1335), behind `FERROPIX_E2E`: the Registry keeps
//! it by its reference, gives it back in ITI-78 and in ITI-93, and joins nobody by it
//! (PMIR 1.6.0 §2:3.93.4.1.2.5 and §2:3.93.4.1.3).
#![expect(
    clippy::disallowed_types,
    reason = "the test seam: the bodies and answers are JSON values"
)]

use ferropix_testkit::containers::e2e_enabled;
use ferropix_testkit::synthetic::{HOSPITAL_DOMAIN, LABORATORY_DOMAIN};
use http::StatusCode;
use serde_json::{Value, json};

use super::pixm::{Harness, synthetic_seeds};
use super::registry::{FHIR_JSON, FIRST, SECOND, feed, read_patient, with_master};
use super::told::{on, outcome, relative, vendored, warned};
use super::undone::owner;

/// A `seealso` link to the related person `reference`.
fn seealso(reference: &str) -> Value {
    json!({"other": {"reference": reference}, "type": "seealso"})
}

/// The links ITI-78 answers for the person `id`.
async fn links(harness: &Harness, id: &str) -> Value {
    let read = read_patient(harness, id).await;
    assert_eq!(StatusCode::OK, read.status, "{}", read.body);
    read.json()["link"].clone()
}

#[tokio::test]
async fn iti_78_reads_the_related_person_back_and_an_update_without_the_link_removes_it() {
    if !e2e_enabled() {
        return;
    }
    let harness = Harness::start(with_master()).await;
    let mut created = vendored("Create");
    let answer = feed(&harness, &created, FHIR_JSON).await;
    let unread = vec![relative()];
    let told = (String::from("ok"), unread);
    assert_eq!(told, outcome(&answer), "{}", answer.body);
    assert!(
        links(&harness, SECOND).await.is_null(),
        "a urn:uuid says of no server that it holds the related person"
    );
    let harness = Harness::start(with_master()).await;
    created["entry"][1]["resource"]["entry"][1]["fullUrl"] =
        json!(format!("https://ehr.example.org/fhir/Patient/{SECOND}"));
    let answer = feed(&harness, &created, FHIR_JSON).await;
    let applied = (String::from("ok"), Vec::new());
    assert_eq!(applied, outcome(&answer), "{}", answer.body);
    assert_eq!(
        json!([seealso(
            "https://ehr.example.org/fhir/RelatedPerson/ex-related-mom"
        )]),
        links(&harness, SECOND).await
    );
    assert!(links(&harness, FIRST).await.is_null(), "nobody stated one");
    let entries = created["entry"][1]["resource"]["entry"]
        .as_array_mut()
        .expect("entries");
    entries.remove(0);
    entries[0]["request"] = json!({"method": "PUT", "url": format!("Patient/{SECOND}")});
    entries[0]["response"]["status"] = json!("200");
    let resource = entries[0]["resource"].as_object_mut().expect("a Patient");
    resource.remove("link");
    let answer = feed(&harness, &created, FHIR_JSON).await;
    assert_eq!(applied, outcome(&answer), "{}", answer.body);
    assert!(links(&harness, SECOND).await.is_null());
}

#[tokio::test]
async fn nothing_but_the_reference_of_a_related_person_is_kept_and_the_source_is_told() {
    if !e2e_enabled() {
        return;
    }
    let harness = Harness::start(with_master()).await;
    let mut create = vendored("Create");
    let number = json!({"system": HOSPITAL_DOMAIN, "value": "H-400418"});
    create["entry"][1]["resource"]["entry"][1]["resource"]["link"] = json!([
        {"type": "seealso", "other": {
            "reference": "https://ehr.example.org/fhir/RelatedPerson/mom",
            "type": "RelatedPerson",
            "display": "Zandvliet-Secret",
            "identifier": number
        }},
        {"type": "seealso", "other": {"type": "RelatedPerson", "identifier": number}},
        {"type": "refer", "other": {"reference": "RelatedPerson/mom"}},
    ]);
    let answer = feed(&harness, &create, FHIR_JSON).await;
    let told = [0, 1, 2].map(|place| on(1, &format!(".link[{place}]"), "not-supported"));
    assert_eq!(
        (String::from("ok"), told.to_vec()),
        outcome(&answer),
        "{}",
        answer.body
    );
    assert_eq!(
        json!([seealso("https://ehr.example.org/fhir/RelatedPerson/mom")]),
        links(&harness, SECOND).await
    );
    let stored: Vec<String> =
        sqlx::query_scalar("SELECT demographics::text FROM pix.source_record_version")
            .fetch_all(harness.store.pool())
            .await
            .expect("the versions read");
    for value in ["H-400418", "Zandvliet-Secret"] {
        assert!(!answer.body.contains(value), "no value is told");
        assert!(stored.iter().all(|text| !text.contains(value)));
    }
}

// NOTE: FHIR R4 Patient §8.1.8 puts the link on the mother's Patient alone; a source that puts it
// on her children too says that they are she, and the index joins nobody on that word.
#[tokio::test]
async fn a_shared_related_person_joins_neither_two_children_nor_the_mother() {
    if !e2e_enabled() {
        return;
    }
    let harness = Harness::start(synthetic_seeds()).await;
    for (value, family, birth) in [
        ("H-1", "Zandvliet", "2026-12-20"),
        ("H-2", "Proefsma", "2025-01-02"),
        ("H-3", "Wooten", "1994-05-06"),
    ] {
        let patient = json!({
            "resourceType": "Patient",
            "identifier": [{"system": HOSPITAL_DOMAIN, "value": value}],
            "name": [{"family": family}],
            "birthDate": birth,
            "link": [seealso("https://ehr.example.org/fhir/RelatedPerson/mom")]
        });
        let patient = serde_json::from_value(patient).expect("a document");
        let answer = harness.feed(HOSPITAL_DOMAIN, value, &patient).await;
        assert_eq!(StatusCode::CREATED, answer.status, "{}", answer.body);
        assert!(warned(&answer.json()["issue"]).is_empty(), "it is kept");
    }
    let mut persons = Vec::new();
    for value in ["H-1", "H-2", "H-3"] {
        persons.extend(owner(&harness, HOSPITAL_DOMAIN, value).await);
    }
    persons.sort();
    persons.dedup();
    assert_eq!(3, persons.len(), "each is a person of their own");
    let pairs: i64 = sqlx::query_scalar("SELECT count(*) FROM pix.candidate")
        .fetch_one(harness.store.pool())
        .await
        .expect("the candidates count");
    assert_eq!(0, pairs, "nor is a pair waiting for a steward");
}

// NOTE: FHIR R4 references.html: an absolute reference under a server's own base names a resource
// of that server, and FerroPIX serves no RelatedPerson.
#[tokio::test]
async fn a_related_person_at_ferropix_itself_is_not_stored_and_the_source_is_told() {
    if !e2e_enabled() {
        return;
    }
    let harness = Harness::start(with_master()).await;
    let base = harness.public_base_url.as_str().trim_end_matches('/');
    for server in [format!("{base}/fhir"), base.to_owned()] {
        let harness = Harness::start(with_master()).await;
        let mut create = vendored("Create");
        create["entry"][1]["resource"]["entry"][1]["fullUrl"] =
            json!(format!("{server}/Patient/{SECOND}"));
        let answer = feed(&harness, &create, FHIR_JSON).await;
        let told = (String::from("ok"), vec![relative()]);
        assert_eq!(told, outcome(&answer), "{server}: {}", answer.body);
        assert!(links(&harness, SECOND).await.is_null(), "{server}");
    }
    for (value, birth, person) in [
        ("H-1", "1987-11-30", format!("{base}/fhir/RelatedPerson/1")),
        ("H-2", "1994-05-06", format!("{base}/RelatedPerson/1")),
        (
            "H-3",
            "1961-02-14",
            format!("{base}/ehr/fhir/RelatedPerson/1"),
        ),
    ] {
        let mother = json!({
            "resourceType": "Patient",
            "identifier": [{"system": HOSPITAL_DOMAIN, "value": value}],
            "birthDate": birth,
            "link": [seealso(&person)]
        });
        let mother = serde_json::from_value(mother).expect("a document");
        let answer = harness.feed(HOSPITAL_DOMAIN, value, &mother).await;
        assert_eq!(StatusCode::CREATED, answer.status, "{}", answer.body);
        let owner = owner(&harness, HOSPITAL_DOMAIN, value).await;
        let read = links(&harness, owner[0].trim_start_matches("Patient/")).await;
        let told = warned(&answer.json()["issue"]);
        if value == "H-3" {
            assert_eq!(json!([seealso(&person)]), read, "another server there");
            assert!(told.is_empty(), "{}", answer.body);
        } else {
            assert!(read.is_null(), "{person}: {read}");
            assert_eq!(1, told.len(), "{person}: {}", answer.body);
        }
    }
}

// NOTE: FHIR R4 bundle.html §2.36.4.1 and references.html: a relative reference names a resource
// of the server that gives it, and FerroPIX serves no RelatedPerson.
#[tokio::test]
async fn one_relative_reference_of_two_sources_does_not_name_one_person() {
    if !e2e_enabled() {
        return;
    }
    let harness = Harness::start(synthetic_seeds()).await;
    let mut served = Vec::new();
    for (system, value, family, birth) in [
        (HOSPITAL_DOMAIN, "H-1", "Zandvliet", "1987-11-30"),
        (LABORATORY_DOMAIN, "L-1", "Wooten", "1994-05-06"),
    ] {
        let mother = json!({
            "resourceType": "Patient",
            "identifier": [{"system": system, "value": value}],
            "name": [{"family": family}],
            "birthDate": birth,
            "link": [seealso("RelatedPerson/1")]
        });
        let mother = serde_json::from_value(mother).expect("a document");
        let answer = harness.feed(system, value, &mother).await;
        assert_eq!(StatusCode::CREATED, answer.status, "{}", answer.body);
        assert_eq!(1, warned(&answer.json()["issue"]).len(), "{}", answer.body);
        let person = owner(&harness, system, value).await;
        let id = person[0].trim_start_matches("Patient/");
        served.push(links(&harness, id).await);
    }
    assert!(
        served.iter().all(Value::is_null),
        "two mothers read as one person: {}",
        served[0]
    );
}
