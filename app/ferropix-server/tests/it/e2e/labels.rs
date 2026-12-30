// SPDX-FileCopyrightText: Cadasto B.V.
// SPDX-License-Identifier: BUSL-1.1

//! The confidentiality of a patient (#1341), behind `FERROPIX_E2E`: the strictest
//! code its Sources state is served with the `Patient` in ITI-78, ITI-119 and ITI-93,
//! it outlives a Source's merge (#1356), a label of another kind is not kept and its
//! Source is told, and no label keeps anybody from reading the patient (FHIR R4
//! `Resource.meta.security`; one kind and the strictest are our own design).
//!
//! Every name, date and identifier is synthetic.
#![expect(
    clippy::disallowed_types,
    reason = "the test seam: the bodies and answers are JSON values"
)]

use ferropix_server::feed::Feeder;
use ferropix_server::feed::master::MasterChange;
use ferropix_server::hl7v2::cursor::Cursors;
use ferropix_server::store::outbox::{self, Wake};
use ferropix_testkit::containers::e2e_enabled;
use ferropix_testkit::synthetic::{HOSPITAL_DOMAIN, LABORATORY_DOMAIN};
use fhir_types::codec::Value as Document;
use http::{Method, StatusCode, header};
use secrecy::ExposeSecret as _;
use serde_json::{Value, json};

use super::feed_sender::{FIRST, MASTER, context, feeding, person, subscribe, with_master};
use super::hl7v2::{V2, adt, code};
use super::match_identifiers::matched;
use super::pixm::{Harness, synthetic_seeds};
use super::registry::{self, FHIR_JSON};
use super::undone::{merge_of, owner, undo};
use super::{BSN_SYSTEM, bsn, feeds, merges};

/// The code system of v3 Confidentiality.
const CONFIDENTIALITY: &str = "http://terminology.hl7.org/CodeSystem/v3-Confidentiality";

/// The code system of the v3 act codes, which hold the sensitivities.
const ACT_CODE: &str = "http://terminology.hl7.org/CodeSystem/v3-ActCode";

/// The one patient of these cases as `value` of `system`, labelled with `codes`.
fn labelled(system: &str, value: &str, codes: &[&str]) -> Value {
    let security: Vec<Value> = codes
        .iter()
        .map(|code| json!({"system": CONFIDENTIALITY, "code": code}))
        .collect();
    let mut patient = json!({
        "resourceType": "Patient",
        "identifier": [
            {"system": system, "value": value},
            {"system": BSN_SYSTEM, "value": bsn(81).expose()}
        ],
        "name": [{"family": "Zandvliet", "given": ["Mira"]}],
        "gender": "female",
        "birthDate": "1950-01-02"
    });
    if !security.is_empty() {
        patient["meta"] = json!({"security": security});
    }
    patient
}

/// Feeds [`labelled`] by ITI-104.
async fn fed(harness: &Harness, system: &str, value: &str, codes: &[&str]) {
    let patient: Document =
        serde_json::from_value(labelled(system, value, codes)).expect("a patient");
    let answer = harness.feed(system, value, &patient).await;
    assert!(answer.status.is_success(), "{}", answer.body);
}

/// The codes of the labels of `patient`, sorted.
fn codes(patient: &Value) -> Vec<String> {
    let mut codes: Vec<String> = patient["meta"]["security"]
        .as_array()
        .into_iter()
        .flatten()
        .map(|label| {
            assert_eq!(CONFIDENTIALITY, label["system"]);
            label["code"].as_str().unwrap_or_default().to_owned()
        })
        .collect();
    codes.sort();
    codes
}

/// The labels the person of the hospital's `H-1` is read with.
async fn served(harness: &Harness) -> Vec<String> {
    read(harness, "H-1").await
}

/// The labels the person of the hospital's `value` is read with.
async fn read(harness: &Harness, value: &str) -> Vec<String> {
    let person = owner(harness, HOSPITAL_DOMAIN, value).await;
    let answer = harness
        .send(
            Method::GET,
            &format!("/fhir/{}", person[0]),
            Some(&harness.consumer()),
            &[(header::ACCEPT, FHIR_JSON)],
            None,
        )
        .await;
    assert_eq!(StatusCode::OK, answer.status, "{}", answer.body);
    codes(&answer.json())
}

/// A harness that holds the patient of two Sources in one person, the
/// hospital's labelled with `hospital` and the laboratory's with `laboratory`.
async fn two_sources(hospital: &[&str], laboratory: &[&str]) -> Harness {
    let harness = Harness::start(synthetic_seeds()).await;
    fed(&harness, HOSPITAL_DOMAIN, "H-1", hospital).await;
    fed(&harness, LABORATORY_DOMAIN, "L-1", laboratory).await;
    assert_eq!(
        owner(&harness, HOSPITAL_DOMAIN, "H-1").await,
        owner(&harness, LABORATORY_DOMAIN, "L-1").await,
        "one person"
    );
    harness
}

#[tokio::test]
async fn a_label_is_served_and_keeps_no_consumer_from_the_patient() {
    if !e2e_enabled() {
        return;
    }
    let harness = Harness::start(synthetic_seeds()).await;
    fed(&harness, HOSPITAL_DOMAIN, "H-1", &["R"]).await;
    assert_eq!(vec!["R"], served(&harness).await);
}

#[tokio::test]
async fn a_match_answers_the_patient_with_its_label() {
    if !e2e_enabled() {
        return;
    }
    let harness = Harness::start(synthetic_seeds()).await;
    fed(&harness, HOSPITAL_DOMAIN, "H-1", &["V"]).await;
    let asked = labelled(HOSPITAL_DOMAIN, "H-1", &[]);
    let answer = matched(&harness, &asked, false).await;
    assert_eq!(StatusCode::OK, answer.status, "{}", answer.body);
    assert_eq!(vec!["V"], codes(&answer.json()["entry"][0]["resource"]));
}

#[tokio::test]
async fn the_strictest_code_of_two_sources_is_served_alone() {
    if !e2e_enabled() {
        return;
    }
    let harness = two_sources(&["R"], &["N"]).await;
    assert_eq!(vec!["R"], served(&harness).await);
}

#[tokio::test]
async fn a_source_without_a_label_takes_none_away() {
    if !e2e_enabled() {
        return;
    }
    let harness = two_sources(&["R"], &[]).await;
    assert_eq!(vec!["R"], served(&harness).await);
}

#[tokio::test]
async fn one_label_of_two_sources_is_served_once() {
    if !e2e_enabled() {
        return;
    }
    let harness = two_sources(&["R"], &["R"]).await;
    assert_eq!(vec!["R"], served(&harness).await);
}

#[tokio::test]
async fn a_revision_that_changes_a_label_alone_is_served_for_either_source() {
    if !e2e_enabled() {
        return;
    }
    let harness = two_sources(&[], &[]).await;
    assert_eq!(Vec::<String>::new(), served(&harness).await);
    fed(&harness, LABORATORY_DOMAIN, "L-1", &["R"]).await;
    assert_eq!(vec!["R"], served(&harness).await, "the laboratory's");
    fed(&harness, HOSPITAL_DOMAIN, "H-1", &["V"]).await;
    assert_eq!(vec!["V"], served(&harness).await, "the hospital's");
}

#[tokio::test]
async fn a_source_lowers_its_own_code_alone() {
    if !e2e_enabled() {
        return;
    }
    let harness = two_sources(&["R"], &["V"]).await;
    fed(&harness, LABORATORY_DOMAIN, "L-1", &["N"]).await;
    assert_eq!(vec!["R"], served(&harness).await, "the hospital's stands");
    fed(&harness, HOSPITAL_DOMAIN, "H-1", &["L"]).await;
    assert_eq!(vec!["N"], served(&harness).await, "each lowered its own");
}

#[tokio::test]
async fn a_revision_that_states_no_label_leaves_the_one_the_source_stated() {
    if !e2e_enabled() {
        return;
    }
    let harness = Harness::start(synthetic_seeds()).await;
    fed(&harness, HOSPITAL_DOMAIN, "H-1", &["R"]).await;
    for _ in 0..2 {
        fed(&harness, HOSPITAL_DOMAIN, "H-1", &[]).await;
        assert_eq!(vec!["R"], served(&harness).await);
    }
}

#[tokio::test]
async fn a_subscriber_is_sent_the_label_of_a_master_identity() {
    if !e2e_enabled() {
        return;
    }
    let harness = Harness::start(with_master()).await;
    let store = feeding(&harness, 3, &Wake::default());
    subscribe(&store, "Patient", "https://subscriber.example.org/pmir").await;
    let feeder = feeds::Fed::with(Feeder::new(store.clone(), &harness.matching), &store);
    let mut patient = labelled(MASTER, FIRST, &["R"]);
    patient["id"] = json!(FIRST);
    patient["identifier"] = json!([{"system": BSN_SYSTEM, "value": bsn(81).expose()}]);
    let document: Document = serde_json::from_value(patient).expect("a patient");
    let patient = ferropix_server::store::demographics::patient(
        &serde_json::to_string(&document).expect("JSON"),
    )
    .expect("a Patient");
    feeder
        .master(
            MasterChange::Create,
            MASTER,
            person(FIRST),
            &patient,
            &context(),
        )
        .await
        .expect("created");
    let sent = outbox::claim(&store, 10, outbox::LEASE)
        .await
        .expect("the outbox reads");
    assert_eq!(1, sent.len(), "one message");
    let message: Value =
        serde_json::from_str(sent[0].payload.expose_secret()).expect("a JSON message");
    assert_eq!(
        vec!["R"],
        codes(&message["entry"][1]["resource"]["entry"][0]["resource"])
    );
}

/// Feeds the hospital's `value` with `labels`, each a system and a code, and
/// returns the expression of each warning of the answer.
async fn told(harness: &Harness, value: &str, labels: &[(&str, &str)]) -> Vec<String> {
    let mut patient = labelled(HOSPITAL_DOMAIN, value, &[]);
    let labels: Vec<Value> = labels
        .iter()
        .map(|(system, code)| json!({"system": system, "code": code}))
        .collect();
    patient["meta"] = json!({"security": labels});
    let patient: Document = serde_json::from_value(patient).expect("a patient");
    let answer = harness.feed(HOSPITAL_DOMAIN, value, &patient).await;
    assert!(answer.status.is_success(), "{}", answer.body);
    assert!(!answer.body.contains("PSY"), "{}", answer.body);
    answer.json()["issue"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|issue| issue["severity"] == "warning")
        .map(|issue| {
            issue["expression"][0]
                .as_str()
                .unwrap_or_default()
                .to_owned()
        })
        .collect()
}

#[tokio::test]
async fn a_label_of_another_kind_is_told_unrepeated_and_leaves_the_confidentiality() {
    if !e2e_enabled() {
        return;
    }
    let harness = Harness::start(synthetic_seeds()).await;
    fed(&harness, HOSPITAL_DOMAIN, "H-1", &["R"]).await;
    let warned = told(&harness, "H-1", &[(ACT_CODE, "PSY")]).await;
    assert_eq!(vec!["Patient.meta.security[0]"], warned);
    assert_eq!(vec!["R"], served(&harness).await);
    let warned = told(
        &harness,
        "H-1",
        &[(CONFIDENTIALITY, "V"), (ACT_CODE, "PSY")],
    )
    .await;
    assert_eq!(vec!["Patient.meta.security[1]"], warned);
    assert_eq!(vec!["V"], served(&harness).await);
}

#[tokio::test]
async fn a_label_that_is_kept_is_told_nothing_of() {
    if !e2e_enabled() {
        return;
    }
    let harness = Harness::start(synthetic_seeds()).await;
    let warned = told(&harness, "H-1", &[(CONFIDENTIALITY, "R")]).await;
    assert_eq!(Vec::<String>::new(), warned);
}

#[tokio::test]
async fn iti_93_tells_a_label_that_is_not_kept_on_the_patient_of_its_change() {
    if !e2e_enabled() {
        return;
    }
    let harness = Harness::start(registry::with_master()).await;
    let ids = [("ex-patient-create1", registry::FIRST)];
    let mut message = registry::bundle("Create", &ids);
    let mut patient = labelled(HOSPITAL_DOMAIN, "H-1", &[]);
    patient["id"] = json!(registry::FIRST);
    patient["identifier"] = json!([{"system": BSN_SYSTEM, "value": bsn(81).expose()}]);
    patient["meta"] = json!({"security": [
        {"system": ACT_CODE, "code": "PSY"},
        {"system": CONFIDENTIALITY, "code": "R"}
    ]});
    let entries = message["entry"][1]["resource"]["entry"]
        .as_array_mut()
        .expect("entries");
    entries.truncate(1);
    entries[0]["resource"] = patient;
    let answer = registry::feed(&harness, &message, FHIR_JSON).await;
    assert!(!answer.body.contains("PSY"), "{}", answer.body);
    let (code, warned) = super::told::outcome(&answer);
    assert_eq!("ok", code, "{}", answer.body);
    assert_eq!(
        vec![(
            format!("{}.resource", registry::entry(0)),
            String::from("not-supported")
        )],
        warned
    );
}

/// Feeds the hospital's `value` as a patient of its own, labelled with `codes`,
/// and replaced by `survivor` when one is given.
async fn own(harness: &Harness, value: &str, codes: &[&str], survivor: Option<&str>) {
    let mut patient = labelled(HOSPITAL_DOMAIN, value, codes);
    let day = value.trim_start_matches("H-");
    patient["identifier"] = json!([{"system": HOSPITAL_DOMAIN, "value": value}]);
    patient["name"] = json!([{"family": format!("Zandvliet{day}"), "given": ["Mira"]}]);
    patient["birthDate"] = json!(format!("19{day}0-0{day}-1{day}"));
    if let Some(survivor) = survivor {
        patient["active"] = json!(false);
        patient["link"] = json!([{"type": "replaced-by", "other": {
            "identifier": {"system": HOSPITAL_DOMAIN, "value": survivor}
        }}]);
    }
    let patient: Document = serde_json::from_value(patient).expect("a patient");
    let answer = harness.feed(HOSPITAL_DOMAIN, value, &patient).await;
    assert!(answer.status.is_success(), "{}", answer.body);
}

/// The person of the hospital's `value`, by its id.
async fn person_of(harness: &Harness, value: &str) -> String {
    owner(harness, HOSPITAL_DOMAIN, value).await[0]
        .trim_start_matches("Patient/")
        .to_owned()
}

#[tokio::test]
async fn the_strictest_code_survives_a_merge_of_the_source_and_goes_with_its_undo() {
    if !e2e_enabled() {
        return;
    }
    let harness = Harness::start(synthetic_seeds()).await;
    own(&harness, "H-1", &["N"], None).await;
    own(&harness, "H-2", &["R"], None).await;
    let subsumed = person_of(&harness, "H-2").await;
    own(&harness, "H-2", &[], Some("H-1")).await;
    assert_eq!(vec!["R"], served(&harness).await, "the subsumed record's");
    undo(&harness, &merge_of(&harness, &subsumed).await).await;
    assert_eq!(vec!["N"], served(&harness).await, "its own again");
    assert_eq!(vec!["R"], read(&harness, "H-2").await, "and the other's");
}

#[tokio::test]
async fn a_merge_message_that_states_a_milder_code_lowers_nothing() {
    if !e2e_enabled() {
        return;
    }
    let harness = Harness::start(synthetic_seeds()).await;
    own(&harness, "H-1", &[], None).await;
    own(&harness, "H-2", &["R"], None).await;
    own(&harness, "H-2", &["N"], Some("H-1")).await;
    assert_eq!(vec!["R"], served(&harness).await);
}

#[tokio::test]
async fn the_source_lowers_the_code_a_merge_gave_by_stating_the_survivors() {
    if !e2e_enabled() {
        return;
    }
    let harness = Harness::start(synthetic_seeds()).await;
    own(&harness, "H-1", &[], None).await;
    own(&harness, "H-2", &["R"], None).await;
    own(&harness, "H-2", &[], Some("H-1")).await;
    own(&harness, "H-1", &[], None).await;
    assert_eq!(vec!["R"], served(&harness).await, "none stated");
    own(&harness, "H-1", &["N"], None).await;
    assert_eq!(vec!["N"], served(&harness).await);
}

#[tokio::test]
async fn the_code_goes_on_with_each_merge_and_unwinds_from_the_last() {
    if !e2e_enabled() {
        return;
    }
    let harness = Harness::start(synthetic_seeds()).await;
    own(&harness, "H-1", &[], None).await;
    own(&harness, "H-2", &["V"], None).await;
    own(&harness, "H-3", &["L"], None).await;
    let second = person_of(&harness, "H-2").await;
    let first = person_of(&harness, "H-1").await;
    own(&harness, "H-2", &[], Some("H-1")).await;
    own(&harness, "H-1", &[], Some("H-3")).await;
    assert_eq!(vec!["V"], read(&harness, "H-3").await, "through H-1");
    undo(&harness, &merge_of(&harness, &first).await).await;
    assert_eq!(vec!["L"], read(&harness, "H-3").await);
    assert_eq!(vec!["V"], served(&harness).await, "H-2 is merged still");
    undo(&harness, &merge_of(&harness, &second).await).await;
    assert_eq!(Vec::<String>::new(), served(&harness).await);
}

#[tokio::test]
async fn an_hl7v2_revision_leaves_the_code_and_an_a40_passes_it_on() {
    if !e2e_enabled() {
        return;
    }
    let v2 = Box::pin(V2::start(Cursors::default())).await;
    own(&v2.pix, "H-1", &[], None).await;
    own(&v2.pix, "H-2", &["R"], None).await;
    let revision = adt("A08", "S-1", "H-2^^^HOSP", 3, "19200212").replace("^Daan", "^Mira");
    assert_eq!("AA", code(&v2.send(&revision).await));
    assert_eq!(vec!["R"], read(&v2.pix, "H-2").await, "after the A08");
    let merge = adt("A40", "S-2", "H-1^^^HOSP", 0, "19100111")
        .replace("^Ada", "^Mira")
        .replace("PV1|1|O\r", "MRG|H-2^^^HOSP\rPV1|1|O\r");
    assert_eq!("AA", code(&v2.send(&merge).await));
    assert_eq!(vec!["R"], served(&v2.pix).await, "after the A40");
}

#[tokio::test]
async fn a_steward_merge_serves_the_strictest_and_a_revert_gives_each_its_own() {
    if !e2e_enabled() {
        return;
    }
    let harness = Harness::start(synthetic_seeds()).await;
    own(&harness, "H-1", &["N"], None).await;
    own(&harness, "H-2", &["R"], None).await;
    let survivor = person_of(&harness, "H-1").await;
    let merged = person_of(&harness, "H-2").await;
    let seen = merges::preview(&harness, &survivor, &merged).await;
    let answer = merges::merge(&harness, &seen).await;
    assert!(answer.status.is_success(), "{}", answer.body);
    assert_eq!(vec!["R"], served(&harness).await);
    undo(&harness, &merge_of(&harness, &merged).await).await;
    assert_eq!(vec!["N"], served(&harness).await);
    assert_eq!(vec!["R"], read(&harness, "H-2").await);
}

#[tokio::test]
async fn a_code_goes_with_its_record_and_with_its_domain() {
    if !e2e_enabled() {
        return;
    }
    let harness = two_sources(&["N"], &["R"]).await;
    let retired = |retired: &'static str| {
        sqlx::query(sqlx::AssertSqlSafe(format!(
            "UPDATE pix.identifier_domain SET retired_at = {retired} WHERE system = $1"
        )))
        .bind(LABORATORY_DOMAIN)
        .execute(harness.store.pool())
    };
    retired("now()").await.expect("the domain is retired");
    assert_eq!(vec!["N"], served(&harness).await, "the domain is retired");
    retired("NULL").await.expect("the domain is back");
    assert_eq!(vec!["R"], served(&harness).await);
    let removal = format!(
        "/fhir/Patient?{}",
        feeds::condition(LABORATORY_DOMAIN, "L-1")
    );
    let answer = harness
        .send(Method::DELETE, &removal, Some(&harness.source()), &[], None)
        .await;
    assert!(answer.status.is_success(), "{}", answer.body);
    assert_eq!(vec!["N"], served(&harness).await, "the record is removed");
}

#[tokio::test]
async fn a_search_answers_the_patient_with_its_label() {
    if !e2e_enabled() {
        return;
    }
    let harness = Harness::start(synthetic_seeds()).await;
    fed(&harness, HOSPITAL_DOMAIN, "H-1", &["R"]).await;
    let answer = harness
        .send(
            Method::GET,
            "/fhir/Patient?family=Zandvliet",
            Some(&harness.consumer()),
            &[(header::ACCEPT, FHIR_JSON)],
            None,
        )
        .await;
    assert_eq!(StatusCode::OK, answer.status, "{}", answer.body);
    assert_eq!(vec!["R"], codes(&answer.json()["entry"][0]["resource"]));
}

#[tokio::test]
async fn an_undo_leaves_the_code_the_survivors_source_stated_since() {
    if !e2e_enabled() {
        return;
    }
    let harness = Harness::start(synthetic_seeds()).await;
    own(&harness, "H-1", &[], None).await;
    own(&harness, "H-2", &["V"], None).await;
    let subsumed = person_of(&harness, "H-2").await;
    own(&harness, "H-2", &[], Some("H-1")).await;
    own(&harness, "H-1", &["R"], None).await;
    undo(&harness, &merge_of(&harness, &subsumed).await).await;
    assert_eq!(vec!["R"], served(&harness).await);
    assert_eq!(vec!["V"], read(&harness, "H-2").await);
}

#[tokio::test]
async fn sources_that_state_no_code_write_none() {
    if !e2e_enabled() {
        return;
    }
    let harness = Harness::start(synthetic_seeds()).await;
    own(&harness, "H-1", &[], None).await;
    own(&harness, "H-2", &[], None).await;
    let subsumed = person_of(&harness, "H-2").await;
    own(&harness, "H-2", &[], Some("H-1")).await;
    undo(&harness, &merge_of(&harness, &subsumed).await).await;
    let held: i64 = sqlx::query_scalar("SELECT count(*) FROM pix.record_confidentiality")
        .fetch_one(harness.store.pool())
        .await
        .expect("the table reads");
    assert_eq!(0, held);
}
