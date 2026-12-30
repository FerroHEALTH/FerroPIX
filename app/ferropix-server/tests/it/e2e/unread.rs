// SPDX-FileCopyrightText: Cadasto B.V.
// SPDX-License-Identifier: BUSL-1.1

//! A birth order or a sex that a Source of FHIR states and that is not read (#1350),
//! behind `FERROPIX_E2E`: it is not the same as none, so two children of one birth
//! stay two over ITI-104 and ITI-93, and the Source is told. The cases of ITI-8 are in
//! `hl7v2::unread`. Every name, date and identifier is synthetic.
#![expect(
    clippy::disallowed_types,
    reason = "the test seam: the bodies and answers are JSON values"
)]

use ferropix_operator_api::domain::{DomainPage, Domains};
use ferropix_server::store::unconfirmed::unconfirmed;
use ferropix_testkit::containers::e2e_enabled;
use ferropix_testkit::synthetic::{HOSPITAL_DOMAIN, LABORATORY_DOMAIN, PRACTICE_DOMAIN};
use serde_json::{Value, json};

use super::decisions::queue;
use super::match_identifiers::{graded, grades, matched};
use super::operator::{document, get};
use super::pixm::{Harness, synthetic_seeds};
use super::registry::{FHIR_JSON, FIRST, feed, read_patient, with_master};
use super::told::{on, outcome, relative, vendored, warned};
use super::undone::owner;
use super::{BSN_SYSTEM, bsn};

/// No warning.
const NOTHING: [(String, String); 0] = [];

/// The element of a value its sender does not give, for `reason`, by FHIR R4's own
/// extension.
fn absent(reason: &str) -> Value {
    json!({"extension": [{
        "url": "http://hl7.org/fhir/StructureDefinition/data-absent-reason",
        "valueCode": reason
    }]})
}

/// The day before today, when a newborn of these cases was born, as FHIR writes a date.
///
/// A child whose record began in its first 180 days may still have a stand-in for a name.
pub(super) fn yesterday() -> String {
    let today = jiff::tz::Offset::UTC.to_datetime(jiff::Timestamp::now());
    today.date().yesterday().expect("a day before").to_string()
}

/// An unnamed child of one birth, under the one number typed for both, with `said`.
pub(super) fn child(own: Option<(&str, &str)>, said: &Value) -> Value {
    let mut identifiers = vec![json!({"system": BSN_SYSTEM, "value": bsn(0).expose()})];
    if let Some((system, value)) = own {
        identifiers.insert(0, json!({"system": system, "value": value}));
    }
    let mut patient = json!({
        "resourceType": "Patient",
        "identifier": identifiers,
        "name": [{"family": "Wolderink", "given": ["Baby"]}],
        "birthDate": yesterday()
    });
    for (name, value) in said.as_object().expect("members") {
        patient[name] = value.clone();
    }
    patient
}

/// Feeds [`child`] as `value` of `system` and returns the warnings.
pub(super) async fn fed(
    harness: &Harness,
    system: &str,
    value: &str,
    said: &Value,
) -> Vec<(String, String)> {
    let body = serde_json::from_value(child(Some((system, value)), said)).expect("a patient");
    let answer = harness.feed(system, value, &body).await;
    assert!(answer.status.is_success(), "{}", answer.body);
    warned(&answer.json()["issue"])
}

/// Whether the hospital's H-1 and the laboratory's L-1 are one person.
pub(super) async fn joined(harness: &Harness) -> bool {
    owner(harness, HOSPITAL_DOMAIN, "H-1").await == owner(harness, LABORATORY_DOMAIN, "L-1").await
}

#[tokio::test]
async fn iti_104_joins_no_twins_by_an_order_that_is_not_read() {
    if !e2e_enabled() {
        return;
    }
    let told = |element: &str| vec![(element.to_owned(), String::from("value"))];
    let none = json!({});
    for (said, other, element) in [
        (
            json!({"multipleBirthInteger": 0}),
            &none,
            "Patient.multipleBirth",
        ),
        (
            json!({"multipleBirthInteger": 0}),
            &json!({"multipleBirthBoolean": false}),
            "Patient.multipleBirth",
        ),
        (
            json!({"_multipleBirthInteger": absent("error")}),
            &none,
            "Patient.multipleBirth",
        ),
        (
            json!({"_gender": absent("error")}),
            &json!({"gender": "male"}),
            "Patient.gender",
        ),
        (
            json!({"_multipleBirthBoolean": absent("masked")}),
            &none,
            "Patient.multipleBirth",
        ),
        (
            json!({"_multipleBirthInteger": absent("as-text")}),
            &none,
            "Patient.multipleBirth",
        ),
    ] {
        let harness = Harness::start(synthetic_seeds()).await;
        assert_eq!(
            told(element),
            fed(&harness, HOSPITAL_DOMAIN, "H-1", &said).await
        );
        assert_eq!(
            NOTHING,
            *fed(&harness, LABORATORY_DOMAIN, "L-1", other).await
        );
        assert!(!joined(&harness).await, "{said} beside {other}");
    }
}

#[tokio::test]
async fn iti_104_still_joins_records_that_state_nothing_or_say_that_nothing_is_known() {
    if !e2e_enabled() {
        return;
    }
    for said in [
        json!({}),
        json!({"_multipleBirthBoolean": absent("unknown"), "gender": "unknown"}),
        json!({"_multipleBirthBoolean": absent("asked-declined")}),
    ] {
        let harness = Harness::start(synthetic_seeds()).await;
        // The number of the hospital says which child it is, whatever the birth was.
        let mut said = said;
        said["identifier"] = json!([
            {"system": LABORATORY_DOMAIN, "value": "L-1"},
            {"system": BSN_SYSTEM, "value": bsn(0).expose()},
            {"system": HOSPITAL_DOMAIN, "value": "H-1"}
        ]);
        let boy = json!({"gender": "male"});
        assert_eq!(NOTHING, *fed(&harness, HOSPITAL_DOMAIN, "H-1", &boy).await);
        assert_eq!(
            NOTHING,
            *fed(&harness, LABORATORY_DOMAIN, "L-1", &said).await
        );
        assert!(joined(&harness).await, "{said}");
    }
}

#[tokio::test]
async fn an_older_patient_is_joined_by_name_whatever_is_not_read_of_the_birth_or_the_sex() {
    if !e2e_enabled() {
        return;
    }
    for said in [
        json!({"multipleBirthInteger": 0}),
        json!({"_multipleBirthBoolean": absent("error")}),
        json!({"_gender": absent("error")}),
    ] {
        let harness = Harness::start(synthetic_seeds()).await;
        let other = older(&["Ada"], json!({"gender": "female"}));
        fed(
            &harness,
            HOSPITAL_DOMAIN,
            "H-1",
            &older(&["Ada"], said.clone()),
        )
        .await;
        fed(&harness, LABORATORY_DOMAIN, "L-1", &other).await;
        assert!(joined(&harness).await, "{said}");
    }
}

/// `said` of a patient born in 1961, called `given`, whose record begins today.
fn older(given: &[&str], mut said: Value) -> Value {
    said["birthDate"] = json!("1961-04-12");
    said["name"] = json!([{"family": "Wolderink", "given": given}]);
    said
}

/// Holds that a record of the hospital and one of the laboratory, both of [`older`], stay
/// two and wait for a steward.
///
/// One name, one number and one birth date join no record to a child that is known to be
/// one of several, whenever the records began: a load of old records brings the stand-ins
/// of its day, and twins may share a first given name.
async fn wait_beside_a_known_twin(hospital: (&[&str], Value), laboratory: (&[&str], Value)) {
    let harness = Harness::start(synthetic_seeds()).await;
    for (system, value, (given, said)) in [
        (HOSPITAL_DOMAIN, "H-1", hospital),
        (LABORATORY_DOMAIN, "L-1", laboratory),
    ] {
        fed(&harness, system, value, &older(given, said)).await;
    }
    assert!(!joined(&harness).await, "two children stay two");
    assert_eq!(1, queue(&harness, "").await.total, "the pair waits");
}

#[tokio::test]
async fn an_older_stand_in_that_says_nothing_waits_beside_a_known_second_child() {
    if !e2e_enabled() {
        return;
    }
    let second = json!({"multipleBirthInteger": 2});
    wait_beside_a_known_twin((&["Baby girl"], second), (&["Baby girl"], json!({}))).await;
}

#[tokio::test]
async fn a_shared_first_name_waits_beside_a_child_known_to_be_one_of_several() {
    if !e2e_enabled() {
        return;
    }
    let several = json!({"multipleBirthBoolean": true});
    wait_beside_a_known_twin((&["Mohammed", "Ali"], several), (&["Mohammed"], json!({}))).await;
}

#[tokio::test]
async fn a_shared_first_name_with_an_order_that_is_not_read_waits_beside_a_known_second_child() {
    if !e2e_enabled() {
        return;
    }
    let (second, zero) = (
        json!({"multipleBirthInteger": 2}),
        json!({"multipleBirthInteger": 0}),
    );
    wait_beside_a_known_twin((&["Mohammed", "Ali"], second), (&["Mohammed"], zero)).await;
}

#[tokio::test]
async fn older_stand_ins_of_two_orders_stay_two() {
    if !e2e_enabled() {
        return;
    }
    let (second, first) = (
        json!({"multipleBirthInteger": 2}),
        json!({"multipleBirthInteger": 1}),
    );
    wait_beside_a_known_twin((&["Baby girl"], second), (&["Baby girl"], first)).await;
}

#[tokio::test]
async fn older_stand_ins_of_one_order_are_one_child() {
    if !e2e_enabled() {
        return;
    }
    let harness = Harness::start(synthetic_seeds()).await;
    let second = older(&["Baby girl"], json!({"multipleBirthInteger": 2}));
    fed(&harness, HOSPITAL_DOMAIN, "H-1", &second).await;
    fed(&harness, LABORATORY_DOMAIN, "L-1", &second).await;
    assert!(joined(&harness).await, "one order is one child");
}

#[tokio::test]
async fn an_older_record_that_fits_both_children_of_one_birth_joins_neither() {
    if !e2e_enabled() {
        return;
    }
    let harness = Harness::start(synthetic_seeds()).await;
    for (system, value, said) in [
        (HOSPITAL_DOMAIN, "H-1", json!({"multipleBirthInteger": 1})),
        (LABORATORY_DOMAIN, "L-1", json!({"multipleBirthInteger": 2})),
        (PRACTICE_DOMAIN, "P-1", json!({})),
    ] {
        fed(&harness, system, value, &older(&["Baby girl"], said)).await;
    }
    let practice = owner(&harness, PRACTICE_DOMAIN, "P-1").await;
    assert!(!joined(&harness).await);
    assert_ne!(owner(&harness, HOSPITAL_DOMAIN, "H-1").await, practice);
    assert_ne!(owner(&harness, LABORATORY_DOMAIN, "L-1").await, practice);
}

#[tokio::test]
async fn an_older_patient_whose_name_is_called_temporary_waits() {
    if !e2e_enabled() {
        return;
    }
    let harness = Harness::start(synthetic_seeds()).await;
    let said = |order: Value| {
        json!({
            "birthDate": "1961-04-12",
            "name": [{"use": "temp", "family": "Wolderink", "given": ["Baby"]}],
            "multipleBirthInteger": order
        })
    };
    fed(&harness, HOSPITAL_DOMAIN, "H-1", &said(json!(0))).await;
    fed(&harness, LABORATORY_DOMAIN, "L-1", &said(json!(1))).await;
    assert!(!joined(&harness).await);
}

#[tokio::test]
async fn a_third_record_that_says_nothing_waits_beside_a_person_with_an_order_that_is_not_read() {
    if !e2e_enabled() {
        return;
    }
    let harness = Harness::start(synthetic_seeds()).await;
    let first = json!({"multipleBirthInteger": 1});
    fed(&harness, HOSPITAL_DOMAIN, "H-1", &first).await;
    fed(&harness, LABORATORY_DOMAIN, "L-1", &first).await;
    assert!(joined(&harness).await);
    fed(&harness, HOSPITAL_DOMAIN, "H-1", &json!({})).await;
    let zero = json!({"multipleBirthInteger": 0});
    fed(&harness, LABORATORY_DOMAIN, "L-1", &zero).await;
    fed(&harness, PRACTICE_DOMAIN, "P-1", &json!({})).await;
    assert_ne!(
        owner(&harness, HOSPITAL_DOMAIN, "H-1").await,
        owner(&harness, PRACTICE_DOMAIN, "P-1").await
    );
}

#[tokio::test]
async fn a_match_on_a_sex_that_is_not_read_is_not_certain_when_a_record_states_one() {
    if !e2e_enabled() {
        return;
    }
    let harness = Harness::start(synthetic_seeds()).await;
    fed(
        &harness,
        HOSPITAL_DOMAIN,
        "H-1",
        &json!({"gender": "female", "multipleBirthInteger": 1}),
    )
    .await;
    let first = json!({"multipleBirthInteger": 1});
    fed(&harness, LABORATORY_DOMAIN, "L-1", &first).await;
    assert!(joined(&harness).await);
    let asked = child(
        None,
        &json!({"_gender": absent("error"), "multipleBirthInteger": 1}),
    );
    let found = graded(&matched(&harness, &asked, false).await);
    assert_eq!(vec!["probable"], grades(&found));
    let silent = child(None, &first);
    let found = graded(&matched(&harness, &silent, false).await);
    assert_eq!(vec!["certain"], grades(&found));
}

#[tokio::test]
async fn iti_93_joins_no_twins_by_an_order_that_is_not_read() {
    if !e2e_enabled() {
        return;
    }
    let harness = Harness::start(with_master()).await;
    assert_eq!(
        NOTHING,
        *fed(&harness, HOSPITAL_DOMAIN, "H-1", &json!({})).await
    );
    let mut message = vendored("Create");
    let mut twin = child(None, &json!({"multipleBirthInteger": 0}));
    twin["id"] = json!(FIRST);
    message["entry"][1]["resource"]["entry"][0]["resource"] = twin;
    let answer = feed(&harness, &message, FHIR_JSON).await;
    assert_eq!(
        (String::from("ok"), vec![on(0, "", "value"), relative()]),
        outcome(&answer),
        "{}",
        answer.body
    );
    let master = format!("Patient/{FIRST}");
    assert!(
        !owner(&harness, HOSPITAL_DOMAIN, "H-1")
            .await
            .contains(&master),
        "the hospital's child is not the master identity's"
    );
    let served = read_patient(&harness, FIRST).await.json();
    assert_eq!(0, served["multipleBirthInteger"], "served as it was sent");
}

#[tokio::test]
async fn a_person_joined_before_a_record_of_it_states_an_order_that_is_not_read_is_listed() {
    if !e2e_enabled() {
        return;
    }
    let harness = Harness::start(synthetic_seeds()).await;
    let first = json!({"multipleBirthInteger": 1});
    fed(&harness, HOSPITAL_DOMAIN, "H-1", &first).await;
    fed(&harness, LABORATORY_DOMAIN, "L-1", &first).await;
    assert!(joined(&harness).await);
    assert_eq!(
        0,
        unconfirmed(&harness.store).await.expect("it reads").len()
    );
    fed(
        &harness,
        LABORATORY_DOMAIN,
        "L-1",
        &json!({"multipleBirthInteger": 0}),
    )
    .await;
    assert!(joined(&harness).await, "nothing is undone by itself");
    assert_eq!(
        1,
        unconfirmed(&harness.store).await.expect("it reads").len()
    );
}

#[tokio::test]
async fn the_page_of_a_domain_counts_the_records_with_a_value_that_is_not_read() {
    if !e2e_enabled() {
        return;
    }
    let harness = Harness::start(synthetic_seeds()).await;
    let lost = json!({"multipleBirthInteger": 0, "_gender": absent("error")});
    fed(&harness, HOSPITAL_DOMAIN, "H-1", &lost).await;
    fed(
        &harness,
        HOSPITAL_DOMAIN,
        "H-2",
        &json!({"multipleBirthInteger": 0}),
    )
    .await;
    fed(
        &harness,
        HOSPITAL_DOMAIN,
        "H-3",
        &json!({"gender": "female"}),
    )
    .await;
    fed(
        &harness,
        LABORATORY_DOMAIN,
        "L-1",
        &json!({"multipleBirthInteger": 2}),
    )
    .await;
    let page: Domains = document(&get(&harness, "/operator/domains").await, "the domains");
    let mut counted = Vec::new();
    for system in [HOSPITAL_DOMAIN, LABORATORY_DOMAIN] {
        let domain = page
            .domains
            .iter()
            .find(|domain| domain.system == system)
            .expect("a domain");
        let page: DomainPage = document(
            &get(&harness, &format!("/operator/domains/{}", domain.id)).await,
            "the domain",
        );
        counted.push((page.unread.births, page.unread.genders));
    }
    assert_eq!(vec![(2, 1), (0, 0)], counted);
}
