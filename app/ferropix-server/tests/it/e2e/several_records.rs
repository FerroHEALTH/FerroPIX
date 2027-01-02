// SPDX-FileCopyrightText: Cadasto B.V.
// SPDX-License-Identifier: BUSL-1.1

//! What a person of several records shows, behind `FERROPIX_E2E`: what the master
//! identity alone states stays beside the record that leads (#1343, PMIR 1.6.0
//! §2:3.93.4.1.3), and a person is inactive when each Source says so of its record
//! (#1340, FHIR R4 `Patient.active`).
//!
//! Every name, date and identifier is synthetic.
#![expect(
    clippy::disallowed_types,
    reason = "the test seam: the bodies and answers are JSON values"
)]

use ferropix_server::config::section::db::DbSettings;
use ferropix_server::hl7v2::cursor::Cursors;
use ferropix_server::pdqm::patient::{Person, patients};
use ferropix_server::store::{Job, Store};
use ferropix_testkit::containers::{Postgres, e2e_enabled, postgres};
use ferropix_testkit::synthetic::{HOSPITAL_DOMAIN, LABORATORY_DOMAIN};
use http::{Method, StatusCode};
use serde_json::{Value, json};

use super::hl7v2::changes::{accepted, told};
use super::hl7v2::{V2, bsn_cx};
use super::match_identifiers::matched;
use super::pixm::{Harness, synthetic_seeds};
use super::registry::{FHIR_JSON, SECOND, feed, read_patient, with_master};
use super::told::{on, outcome, vendored, warned};
use super::undone::owner;
use super::{BSN_SYSTEM, app_role, bsn, fresh_key, settings};

/// The `Patient` every Source of a case states, `more` over it.
pub(super) fn patient(identifiers: &[(&str, &str)], more: &Value) -> Value {
    let listed: Vec<Value> = identifiers
        .iter()
        .map(|(system, value)| json!({"system": system, "value": value}))
        .collect();
    let mut patient = json!({
        "resourceType": "Patient",
        "identifier": listed,
        "name": [{"family": "Zandvliet", "given": ["Mira"]}],
        "gender": "female",
        "birthDate": "1987-11-30"
    });
    let members = patient.as_object_mut().expect("an object");
    members.extend(more.as_object().expect("an object").clone());
    patient
}

/// Feeds the master identity [`SECOND`] of the patient with `more`, and returns the
/// warnings.
pub(super) async fn master(harness: &Harness, more: &Value) -> Vec<(String, String)> {
    let mut message = vendored("Create");
    let entries = message["entry"][1]["resource"]["entry"]
        .as_array_mut()
        .expect("entries");
    entries.remove(0);
    let mut stated = patient(&[(BSN_SYSTEM, bsn(0).expose())], more);
    stated["id"] = json!(SECOND);
    entries[0]["resource"] = stated;
    let answer = feed(harness, &message, FHIR_JSON).await;
    let (code, warnings) = outcome(&answer);
    assert_eq!("ok", code, "{}", answer.body);
    warnings
}

/// Feeds `value` of `system`, with the BSN, and returns the warnings.
pub(super) async fn source(
    harness: &Harness,
    own: (&str, &str),
    more: &Value,
) -> Vec<(String, String)> {
    let number = bsn(0);
    let stated = patient(&[own, (BSN_SYSTEM, number.expose())], more);
    let body = serde_json::from_value(stated).expect("a patient");
    let answer = harness.feed(own.0, own.1, &body).await;
    assert!(answer.status.is_success(), "{}", answer.body);
    warned(&answer.json()["issue"])
}

/// The person of the hospital's `H-1`, as ITI-78 serves it.
pub(super) async fn served(harness: &Harness) -> Value {
    let person = owner(harness, HOSPITAL_DOMAIN, "H-1").await;
    let id = person[0].trim_start_matches("Patient/");
    let read = read_patient(harness, id).await;
    assert_eq!(StatusCode::OK, read.status, "{}", read.body);
    read.json()
}

/// How many patients `query` of ITI-78 finds.
async fn found(harness: &Harness, query: &str) -> usize {
    let uri = format!("/fhir/Patient?{query}");
    let answer = harness
        .send(Method::GET, &uri, Some(&harness.consumer()), &[], None)
        .await;
    assert_eq!(StatusCode::OK, answer.status, "{}", answer.body);
    answer.json()["entry"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|entry| entry["resource"]["resourceType"] == "Patient")
        .count()
}

/// The hospital's record.
const HOSPITAL: (&str, &str) = (HOSPITAL_DOMAIN, "H-1");

#[tokio::test]
async fn what_the_master_identity_alone_states_stays_beside_a_later_record() {
    if !e2e_enabled() {
        return;
    }
    let harness = Harness::start(with_master()).await;
    let mother = json!({"other": {"reference": "https://ehr.example.org/fhir/RelatedPerson/mom"}, "type": "seealso"});
    let gp = json!([{"reference": "Practitioner/gp-1"}]);
    let more = json!({
        "link": [mother],
        "generalPractitioner": gp
    });
    let told = master(&harness, &more).await;
    assert!(told.is_empty(), "it is kept: {told:?}");
    source(&harness, HOSPITAL, &json!({})).await;
    let shown = served(&harness).await;
    assert_eq!(SECOND, shown["id"], "one person");
    assert_eq!(json!([mother]), shown["link"]);
    assert_eq!(gp, shown["generalPractitioner"]);

    let other = json!({"generalPractitioner": [{"reference": "Practitioner/gp-2"}]});
    source(&harness, HOSPITAL, &other).await;
    let shown = served(&harness).await;
    assert_eq!(
        other["generalPractitioner"], shown["generalPractitioner"],
        "the later word leads"
    );

    master(&harness, &json!({})).await;
    source(&harness, HOSPITAL, &json!({})).await;
    let shown = served(&harness).await;
    for element in ["link", "generalPractitioner"] {
        assert!(
            shown[element].is_null(),
            "taken back by its Source: {element}"
        );
    }
}

/// The server over the store `db` names on `postgres`.
async fn serve(postgres: Postgres, db: &DbSettings) -> Harness {
    let seeds = with_master();
    let store = Store::start(db, &seeds, Job::Migrate)
        .await
        .expect("the store starts");
    Box::pin(Harness::serving(
        (postgres, None),
        (store, false),
        seeds,
        |_settings| {},
    ))
    .await
}

/// Holds that neither ITI-78 nor ITI-119 answers the patient with a contact.
async fn assert_no_contact(harness: &Harness, when: &str) {
    let shown = served(harness).await;
    assert_eq!(SECOND, shown["id"], "{when}: one person");
    assert!(shown["contact"].is_null(), "{when}: {shown}");
    let asked = patient(&[(BSN_SYSTEM, bsn(0).expose())], &json!({}));
    let answer = matched(harness, &asked, false).await;
    assert_eq!(StatusCode::OK, answer.status, "{when}: {}", answer.body);
    let entry = answer.json()["entry"][0]["resource"].clone();
    assert_eq!(SECOND, entry["id"], "{when}");
    assert!(entry["contact"].is_null(), "{when}: {entry}");
}

#[tokio::test]
async fn a_contact_the_leading_source_removes_stays_away() {
    if !e2e_enabled() {
        return;
    }
    let postgres = postgres().await.expect("PostgreSQL starts");
    let url = app_role(&postgres).await;
    let db = settings(&url, &fresh_key(), true);
    let harness = serve(postgres, &db).await;
    let contact = json!({"contact": [{
        "name": {"family": "Proefsma"},
        "telecom": [{"system": "phone", "value": "+31600000002"}],
        "address": {"city": "Voorbeeldstad"}
    }]});
    master(&harness, &contact).await;
    source(&harness, HOSPITAL, &contact).await;
    assert_eq!(contact["contact"], served(&harness).await["contact"]);
    source(&harness, HOSPITAL, &json!({})).await;
    assert_no_contact(&harness, "removed").await;
    let harness = serve(harness.stopped().await, &db).await;
    assert_no_contact(&harness, "after a restart").await;
    master(&harness, &contact).await;
    assert_no_contact(&harness, "after the master identity came again").await;
    let gp = json!([{"reference": "Practitioner/gp-1"}]);
    let more = json!({"contact": contact["contact"], "generalPractitioner": gp});
    master(&harness, &more).await;
    assert_no_contact(&harness, "after a new general practitioner alone").await;
    assert_eq!(gp, served(&harness).await["generalPractitioner"]);
}

#[tokio::test]
async fn a_master_identity_changed_and_changed_back_leads_and_one_sent_again_does_not() {
    if !e2e_enabled() {
        return;
    }
    let harness = Harness::start(with_master()).await;
    let there = json!({"address": [{"city": "Voorbeeldstad"}]});
    master(&harness, &there).await;
    source(&harness, HOSPITAL, &json!({"deceasedBoolean": true})).await;
    master(&harness, &there).await;
    assert_eq!(json!(true), served(&harness).await["deceasedBoolean"]);
    master(&harness, &json!({"address": [{"city": "Proefdorp"}]})).await;
    master(&harness, &there).await;
    assert_eq!(there["address"], served(&harness).await["address"]);
}

/// What the master identity states that a later correction may not bring back.
fn stated() -> Value {
    json!({
        "telecom": [{"system": "phone", "value": "+31600000001"}],
        "address": [{"city": "Voorbeeldstad"}],
        "deceasedDateTime": "2026-12-01"
    })
}

#[tokio::test]
async fn an_address_an_iti_104_revision_leaves_out_does_not_come_back() {
    if !e2e_enabled() {
        return;
    }
    let harness = Harness::start(with_master()).await;
    master(&harness, &stated()).await;
    source(&harness, HOSPITAL, &stated()).await;
    let city = "address-city=Voorbeeldstad";
    assert_eq!(1, found(&harness, city).await);
    source(&harness, HOSPITAL, &json!({})).await;
    let shown = served(&harness).await;
    assert_eq!(SECOND, shown["id"], "one person");
    assert!(shown["address"].is_null(), "{shown}");
    assert_eq!(0, found(&harness, city).await);
}

/// Has the hospital state and then delete the fields at `places` over ITI-8, of a
/// patient whose master identity states [`stated`], and returns the face and the
/// patient as served before and after.
async fn deleted(places: &[(usize, &str)]) -> (V2, Value, Value) {
    let v2 = V2::beside(Harness::start(with_master()).await, Cursors::default()).await;
    master(&v2.pix, &stated()).await;
    let number = format!("H-1^^^HOSP~{}", bsn_cx(0));
    let mut fields = vec![
        (3, number.as_str()),
        (5, "Zandvliet^Mira^^^^^L"),
        (7, "19871130"),
        (8, "F"),
    ];
    let whole = fields.len();
    fields.extend(places);
    accepted(&v2, &told("A01", "D-1", "20261220100000", 0, &fields)).await;
    let before = served(&v2.pix).await;
    assert_eq!(SECOND, before["id"], "one person");
    fields.truncate(whole);
    fields.extend(places.iter().map(|(place, _)| (*place, "\"\"")));
    accepted(&v2, &told("A08", "D-2", "20261221100000", 0, &fields)).await;
    let after = served(&v2.pix).await;
    assert_eq!(SECOND, after["id"], "one person still");
    (v2, before, after)
}

#[tokio::test]
async fn a_death_the_hospital_deletes_does_not_come_back() {
    if !e2e_enabled() {
        return;
    }
    let (_v2, before, after) = Box::pin(deleted(&[(29, "20261201"), (30, "Y")])).await;
    assert_eq!("2026-12-01", before["deceasedDateTime"]);
    assert!(after["deceasedDateTime"].is_null(), "{after}");
    assert!(after["deceasedBoolean"].is_null(), "{after}");
}

#[tokio::test]
async fn an_address_the_hospital_deletes_does_not_come_back() {
    if !e2e_enabled() {
        return;
    }
    let (v2, before, after) = Box::pin(deleted(&[(11, "^^Voorbeeldstad")])).await;
    assert_eq!("Voorbeeldstad", before["address"][0]["city"]);
    assert!(after["address"].is_null(), "{after}");
    assert_eq!(0, found(&v2.pix, "address-city=Voorbeeldstad").await);
}

#[tokio::test]
async fn a_telephone_number_the_hospital_deletes_does_not_come_back() {
    if !e2e_enabled() {
        return;
    }
    let number = "^PRN^PH^^^^^^^^^+31600000001";
    let (v2, before, after) = Box::pin(deleted(&[(13, number)])).await;
    assert_eq!("+31600000001", before["telecom"][0]["value"], "{before}");
    assert!(after["telecom"].is_null(), "{after}");
    assert_eq!(0, found(&v2.pix, "telecom=%2B31600000001").await);
}

#[tokio::test]
async fn a_patient_with_an_iti_8_record_stays_active_and_its_other_source_is_told() {
    if !e2e_enabled() {
        return;
    }
    let v2 = Box::pin(V2::start(Cursors::default())).await;
    let number = format!("H-1^^^HOSP~{}", bsn_cx(0));
    let fields = [
        (3, number.as_str()),
        (5, "Zandvliet^Mira^^^^^L"),
        (7, "19871130"),
        (8, "F"),
    ];
    accepted(&v2, &told("A01", "S-1", "20261220100000", 0, &fields)).await;
    let laboratory = (LABORATORY_DOMAIN, "L-1");
    let warnings = source(&v2.pix, laboratory, &json!({"active": false})).await;
    let place = String::from("Patient.active");
    assert_eq!(vec![(place, String::from("business-rule"))], warnings);
    assert_eq!(json!(true), served(&v2.pix).await["active"]);
}

#[tokio::test]
async fn a_patient_turns_inactive_when_the_domain_of_the_active_record_is_retired() {
    if !e2e_enabled() {
        return;
    }
    let harness = Harness::start(synthetic_seeds()).await;
    let laboratory = (LABORATORY_DOMAIN, "L-1");
    source(&harness, laboratory, &json!({})).await;
    source(&harness, HOSPITAL, &json!({"active": false})).await;
    assert_eq!(json!(true), served(&harness).await["active"]);
    sqlx::query("UPDATE pix.identifier_domain SET retired_at = now() WHERE system = $1")
        .bind(LABORATORY_DOMAIN)
        .execute(harness.store.pool())
        .await
        .expect("the domain retires");
    assert_eq!(json!(false), served(&harness).await["active"]);
}

#[tokio::test]
async fn a_record_that_is_the_only_one_is_inactive_when_its_source_says_so() {
    if !e2e_enabled() {
        return;
    }
    let harness = Harness::start(synthetic_seeds()).await;
    let inactive = json!({"active": false});
    source(&harness, HOSPITAL, &json!({"active": true})).await;
    assert_eq!(json!(true), served(&harness).await["active"]);
    let told = source(&harness, HOSPITAL, &inactive).await;
    assert!(told.is_empty(), "{told:?}");
    assert_eq!(json!(false), served(&harness).await["active"]);
    let family = "family=Zandvliet";
    assert_eq!(1, found(&harness, &format!("{family}&active=false")).await);
    assert_eq!(0, found(&harness, &format!("{family}&active=true")).await);
    source(&harness, HOSPITAL, &json!({})).await;
    assert_eq!(json!(true), served(&harness).await["active"]);
    assert_eq!(1, found(&harness, &format!("{family}&active=true")).await);
}

#[tokio::test]
async fn a_source_whose_patient_another_one_uses_is_told_that_it_stays_active() {
    if !e2e_enabled() {
        return;
    }
    let harness = Harness::start(synthetic_seeds()).await;
    let laboratory = (LABORATORY_DOMAIN, "L-1");
    source(&harness, HOSPITAL, &json!({})).await;
    source(&harness, laboratory, &json!({})).await;
    let inactive = json!({"active": false});
    let told = (
        String::from("Patient.active"),
        String::from("business-rule"),
    );
    assert_eq!(vec![told], source(&harness, laboratory, &inactive).await);
    let person = owner(&harness, HOSPITAL_DOMAIN, "H-1").await;
    assert_eq!(
        person,
        owner(&harness, LABORATORY_DOMAIN, "L-1").await,
        "it merges nothing and parts nobody"
    );
    assert_eq!(json!(true), served(&harness).await["active"]);
    let told = source(&harness, HOSPITAL, &inactive).await;
    assert!(told.is_empty(), "{told:?}");
    assert_eq!(
        json!(false),
        served(&harness).await["active"],
        "both say so"
    );
}

#[tokio::test]
async fn an_iti_93_source_is_told_that_its_inactive_identity_stays_active() {
    if !e2e_enabled() {
        return;
    }
    let harness = Harness::start(with_master()).await;
    let inactive = json!({"active": false});
    let told = master(&harness, &inactive).await;
    assert!(told.is_empty(), "it alone: {told:?}");
    let read = read_patient(&harness, SECOND).await;
    assert_eq!(json!(false), read.json()["active"]);
    source(&harness, HOSPITAL, &json!({})).await;
    assert_eq!(json!(true), served(&harness).await["active"]);
    assert_eq!(
        vec![on(0, "", "business-rule")],
        master(&harness, &inactive).await
    );
}

/// A page of several patients reads what a master identity states by a statement of its
/// own: the patient is the one read alone, and the other patient is given none of it.
#[tokio::test]
async fn a_page_of_several_shows_what_the_master_identity_states_at_its_own_patient() {
    if !e2e_enabled() {
        return;
    }
    let harness = Harness::start(with_master()).await;
    let gp = json!([{"reference": "Practitioner/gp-1"}]);
    master(&harness, &json!({"generalPractitioner": gp})).await;
    source(&harness, HOSPITAL, &json!({})).await;
    let other =
        json!({"name": [{"family": "Zandvliet", "given": ["Ilse"]}], "birthDate": "1950-01-02"});
    let body = serde_json::from_value(patient(&[(LABORATORY_DOMAIN, "L-9")], &other));
    let fed = harness
        .feed(LABORATORY_DOMAIN, "L-9", &body.expect("a patient"))
        .await;
    assert!(fed.status.is_success(), "{}", fed.body);
    let uri = "/fhir/Patient?family=Zandvliet";
    let page = harness
        .send(Method::GET, uri, Some(&harness.consumer()), &[], None)
        .await
        .json();
    let entries = page["entry"].as_array().expect("entries");
    assert_eq!(2, entries.len(), "{page}");
    for entry in entries {
        let shown = &entry["resource"];
        let id = shown["id"].as_str().expect("an id");
        assert_eq!(&read_patient(&harness, id).await.json(), shown);
        let stated = if id == SECOND { &gp } else { &Value::Null };
        assert_eq!(stated, &shown["generalPractitioner"], "{id}");
    }
    assert!(
        entries
            .iter()
            .any(|entry| entry["resource"]["id"] == SECOND)
    );
}

/// A person merged away between the two reads of a page, as the message of a feed outside
/// a snapshot can meet, keeps the demographics the first read gave. The policy of the case
/// hides that person from the second read.
#[tokio::test]
async fn a_patient_the_second_read_of_a_page_misses_keeps_its_demographics() {
    if !e2e_enabled() {
        return;
    }
    let harness = Harness::start(with_master()).await;
    let gp = json!([{"reference": "Practitioner/gp-1"}]);
    master(&harness, &json!({"generalPractitioner": gp})).await;
    source(&harness, HOSPITAL, &json!({})).await;
    let other = json!({"name": [{"family": "Zandvliet", "given": ["Ilse"]}]});
    let body = serde_json::from_value(patient(&[(LABORATORY_DOMAIN, "L-9")], &other));
    let fed = harness
        .feed(LABORATORY_DOMAIN, "L-9", &body.expect("a patient"))
        .await;
    assert!(fed.status.is_success(), "{}", fed.body);
    let second = uuid::Uuid::try_parse(SECOND).expect("an id");
    let found = owner(&harness, LABORATORY_DOMAIN, "L-9").await;
    let beside = found[0].trim_start_matches("Patient/");
    let beside = uuid::Uuid::try_parse(beside).expect("an id");
    let pool = harness.store.pool();
    for statement in [
        "CREATE SEQUENCE pix.reads",
        "CREATE POLICY gone ON pix.person_served
         USING (master_id IS NULL OR nextval('pix.reads') = 1)",
        "ALTER TABLE pix.person_served ENABLE ROW LEVEL SECURITY, FORCE ROW LEVEL SECURITY",
    ] {
        sqlx::query(statement)
            .execute(pool)
            .await
            .expect("the case is set up");
    }
    let mut connection = pool.acquire().await.expect("a connection");
    let persons = [second, beside].map(|id| Person { id, survivor: None });
    let sealer = harness.store.sealer();
    let read = patients(&mut connection, sealer, "https://pix.example", &persons)
        .await
        .expect("the page reads");
    let reads: i64 = sqlx::query_scalar("SELECT last_value FROM pix.reads")
        .fetch_one(pool)
        .await
        .expect("the reads are counted");
    assert_eq!(2, reads, "the second read did not find the person");
    for id in [second, beside] {
        let shown = serde_json::to_value(&read[&id]).expect("a patient");
        assert_eq!("Zandvliet", shown["name"][0]["family"], "{shown}");
    }
}
