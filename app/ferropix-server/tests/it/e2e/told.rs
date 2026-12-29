// SPDX-FileCopyrightText: Cadasto B.V.
// SPDX-License-Identifier: BUSL-1.1

//! What ITI-104 and ITI-93 tell a Source of an identifier that does not find its
//! patient (#1325) and of a link it does not hold (#1331), behind `FERROPIX_E2E`: a
//! warning beside the success for each, with its place in the message and never its
//! value. PIXm 3.1.0 §2:3.104.4.1.4 leaves the answer to FHIR R4, and PMIR 1.6.0
//! §2:3.93.4.2.2 the outcome to `MessageHeader.response`: our own design.
#![expect(
    clippy::disallowed_types,
    reason = "the test seam: the bodies and answers are JSON values"
)]

use ferropix_testkit::containers::e2e_enabled;
use ferropix_testkit::synthetic::{HOSPITAL_DOMAIN, LABORATORY_DOMAIN};
use fhir_types::codec::Value as Document;
use http::StatusCode;
use serde_json::{Value, json};

use super::pixm::{Answer, Harness, synthetic_seeds};
use super::registry::{FHIR_JSON, FIRST, MASTER, SECOND, bundle, header_of, with_master};
use super::undone::owner;
use super::{BSN_SYSTEM, bsn};
use crate::auth::Captured;

/// A system no domain has.
const NOWHERE: &str = "urn:oid:2.999.9.9";

/// The identifier `value` of `system`.
fn number(system: &str, value: &str) -> Value {
    json!({"system": system, "value": value})
}

/// The `Patient` with `identifiers`, replaced by the hospital's `survivor` when
/// one is given.
fn patient(birth: &str, identifiers: &[Value], survivor: Option<&str>) -> Document {
    let mut patient = json!({
        "resourceType": "Patient",
        "identifier": identifiers,
        "name": [{"family": "Zandvliet", "given": ["Mira"]}],
        "gender": "female",
        "birthDate": birth
    });
    if let Some(survivor) = survivor {
        patient["active"] = json!(false);
        patient["link"] = json!([{
            "type": "replaced-by",
            "other": {"identifier": number(HOSPITAL_DOMAIN, survivor)}
        }]);
    }
    serde_json::from_value(patient).expect("a patient")
}

/// The expression and the code of each warning among `issues`, which hold
/// nothing else beside an information or an error.
fn warned(issues: &Value) -> Vec<(String, String)> {
    issues
        .as_array()
        .expect("issues")
        .iter()
        .filter(|issue| issue["severity"] == "warning")
        .map(|issue| {
            let text = |value: &Value| value.as_str().unwrap_or_default().to_owned();
            (text(&issue["expression"][0]), text(&issue["code"]))
        })
        .collect()
}

/// Feeds the hospital's `value` as `patient` and returns its warnings.
async fn fed(harness: &Harness, value: &str, patient: &Document) -> Vec<(String, String)> {
    let answer = harness.feed(HOSPITAL_DOMAIN, value, patient).await;
    assert!(answer.status.is_success(), "{}", answer.body);
    let told = answer.json();
    assert_eq!("information", told["issue"][0]["severity"], "the success");
    warned(&told["issue"])
}

/// A warning of `code` on the identifier at `place` of an ITI-104 `Patient`.
fn at(place: usize, code: &str) -> (String, String) {
    (format!("Patient.identifier[{place}]"), code.to_owned())
}

/// How many identifiers the store holds.
async fn carried(harness: &Harness) -> i64 {
    sqlx::query_scalar("SELECT count(*) FROM pix.carried_identifier")
        .fetch_one(harness.store.pool())
        .await
        .expect("the identifiers count")
}

#[tokio::test]
async fn iti_104_names_each_identifier_it_does_not_store_and_never_its_value() {
    if !e2e_enabled() {
        return;
    }
    let captured = Captured::default();
    let subscriber = tracing_subscriber::fmt()
        .with_max_level(tracing::Level::TRACE)
        .with_ansi(false)
        .with_writer(captured.clone())
        .finish();
    let harness = Harness::start(synthetic_seeds()).await;
    let _subscriber = tracing::subscriber::set_default(subscriber);
    let mut over = number(BSN_SYSTEM, bsn(61).expose());
    over["period"] = json!({"end": "2020-01-01"});
    let whole = patient(
        "1950-01-02",
        &[
            number(NOWHERE, "X-SECRET"),
            number(HOSPITAL_DOMAIN, "H-1"),
            over,
            number(HOSPITAL_DOMAIN, "H-400417"),
            number(LABORATORY_DOMAIN, "L-7"),
        ],
        None,
    );
    let answer = harness.feed(HOSPITAL_DOMAIN, "H-1", &whole).await;
    assert_eq!(StatusCode::CREATED, answer.status, "{}", answer.body);
    assert_eq!(
        vec![
            at(0, "code-invalid"),
            at(2, "business-rule"),
            at(3, "business-rule"),
        ],
        warned(&answer.json()["issue"])
    );
    assert_eq!(3, carried(&harness).await, "both of the hospital and L-7");
    let logged = String::from_utf8(captured.0.lock().unwrap().clone()).expect("UTF-8");
    assert!(logged.contains("left_out=3"), "the count is logged");
    for value in ["X-SECRET", "H-400417", bsn(61).expose()] {
        assert!(!answer.body.contains(value), "no value is told");
        assert!(!logged.contains(value), "no value is logged");
    }
}

#[tokio::test]
async fn iti_104_names_an_identifier_of_a_retired_domain() {
    if !e2e_enabled() {
        return;
    }
    let harness = Harness::start(synthetic_seeds()).await;
    let whole = patient(
        "1950-01-02",
        &[
            number(HOSPITAL_DOMAIN, "H-1"),
            number(LABORATORY_DOMAIN, "L-7"),
        ],
        None,
    );
    let none: Vec<(String, String)> = Vec::new();
    assert_eq!(none, fed(&harness, "H-1", &whole).await);
    sqlx::query("UPDATE pix.identifier_domain SET retired_at = now() WHERE system = $1")
        .bind(LABORATORY_DOMAIN)
        .execute(harness.store.pool())
        .await
        .expect("the domain retires");
    let told = fed(&harness, "H-1", &whole).await;
    assert_eq!(vec![at(1, "code-invalid")], told);
}

#[tokio::test]
async fn an_iti_104_patient_whose_every_identifier_is_unknown_is_refused() {
    if !e2e_enabled() {
        return;
    }
    let harness = Harness::start(synthetic_seeds()).await;
    let whole = patient(
        "1950-01-02",
        &[number(NOWHERE, "X-1"), number(NOWHERE, "X-2")],
        None,
    );
    let answer = harness.feed(NOWHERE, "X-1", &whole).await;
    assert_eq!(StatusCode::BAD_REQUEST, answer.status, "{}", answer.body);
    assert_eq!("code-invalid", answer.issue().0);
    assert_eq!(0, carried(&harness).await);
}

#[tokio::test]
async fn an_iti_104_merge_names_the_number_the_survivor_does_not_take() {
    if !e2e_enabled() {
        return;
    }
    let harness = Harness::start(synthetic_seeds()).await;
    let of = |value: &str, index: usize| {
        [
            number(HOSPITAL_DOMAIN, value),
            number(BSN_SYSTEM, bsn(index).expose()),
        ]
    };
    fed(
        &harness,
        "H-1",
        &patient("1950-01-02", &of("H-1", 62), None),
    )
    .await;
    fed(
        &harness,
        "H-2",
        &patient("1962-05-06", &of("H-2", 63), None),
    )
    .await;
    let merge = patient("1962-05-06", &of("H-2", 63), Some("H-1"));
    let told = fed(&harness, "H-2", &merge).await;
    assert_eq!(vec![at(1, "business-rule")], told);
}

#[tokio::test]
async fn an_iti_104_revision_is_told_that_it_leaves_out_a_number_a_merge_gave() {
    if !e2e_enabled() {
        return;
    }
    let harness = Harness::start(synthetic_seeds()).await;
    let given = bsn(64);
    let numbers = |value: &str| {
        [
            number(HOSPITAL_DOMAIN, value),
            number(BSN_SYSTEM, given.expose()),
        ]
    };
    let short = |value: &str| [number(HOSPITAL_DOMAIN, value)];
    let none: Vec<(String, String)> = Vec::new();
    for (survivor, [birth, other]) in [
        ("H-1", ["1950-01-02", "1962-05-06"]),
        ("H-3", ["1971-03-04", "1983-07-08"]),
    ] {
        let subsumed = format!("{survivor}2");
        let plain = patient(birth, &short(survivor), None);
        fed(&harness, survivor, &plain).await;
        let second = patient(other, &numbers(&subsumed), None);
        fed(&harness, &subsumed, &second).await;
        let merge = patient(other, &short(&subsumed), Some(survivor));
        assert_eq!(none, fed(&harness, &subsumed, &merge).await);
        assert_eq!(
            owner(&harness, HOSPITAL_DOMAIN, survivor).await,
            owner(&harness, BSN_SYSTEM, given.expose()).await
        );
        if survivor == "H-3" {
            let whole = patient(birth, &numbers(survivor), None);
            assert_eq!(none, fed(&harness, survivor, &whole).await, "it lists it");
            continue;
        }
        let told = fed(&harness, survivor, &plain).await;
        let dropped = (String::new(), String::from("business-rule"));
        assert_eq!(vec![dropped], told);
        let nobody = harness.pix_get(BSN_SYSTEM, given.expose(), &[]).await;
        assert_ne!(StatusCode::OK, nobody.status, "{}", nobody.body);
        assert_eq!(none, fed(&harness, survivor, &plain).await, "told once");
    }
}

#[tokio::test]
async fn a_number_the_revision_leaves_out_still_finds_the_patient_by_another_record() {
    if !e2e_enabled() {
        return;
    }
    let harness = Harness::start(synthetic_seeds()).await;
    let given = bsn(70);
    let other = "1962-05-06";
    let numbers =
        |system: &str, value: &str| [number(system, value), number(BSN_SYSTEM, given.expose())];
    let plain = patient("1950-01-02", &[number(HOSPITAL_DOMAIN, "H-1")], None);
    fed(&harness, "H-1", &plain).await;
    let second = patient(other, &numbers(HOSPITAL_DOMAIN, "H-2"), None);
    fed(&harness, "H-2", &second).await;
    let laboratory = patient(other, &numbers(LABORATORY_DOMAIN, "L-1"), None);
    let answer = harness.feed(LABORATORY_DOMAIN, "L-1", &laboratory).await;
    assert_eq!(StatusCode::CREATED, answer.status, "{}", answer.body);
    let merge = patient(other, &numbers(HOSPITAL_DOMAIN, "H-2"), Some("H-1"));
    fed(&harness, "H-2", &merge).await;
    let survivor = owner(&harness, HOSPITAL_DOMAIN, "H-1").await;
    assert_eq!(survivor, owner(&harness, LABORATORY_DOMAIN, "L-1").await);
    let told = fed(&harness, "H-1", &plain).await;
    assert_eq!(
        vec![(String::new(), String::from("business-rule"))],
        told,
        "the hospital's record no longer holds it"
    );
    assert_eq!(
        survivor,
        owner(&harness, BSN_SYSTEM, given.expose()).await,
        "the laboratory's record does"
    );
}

/// The vendored ITI-93 message `name`, its Patients [`FIRST`] and [`SECOND`].
fn vendored(name: &str) -> Value {
    bundle(
        name,
        &[
            ("ex-patient-create1", FIRST),
            ("ex-patient-create2", SECOND),
            ("ex-patient-merged", FIRST),
            ("ex-patient-merge", SECOND),
            ("ex-patient-update", FIRST),
        ],
    )
}

/// Sends the vendored ITI-93 message `name`, its Patients [`FIRST`] and then
/// [`SECOND`], or the merge of the second into the first, with `identifiers`
/// on the Patient of each entry, where any are given.
async fn message(harness: &Harness, name: &str, identifiers: &[Value]) -> Answer {
    let mut message = vendored(name);
    let entries = message["entry"][1]["resource"]["entry"]
        .as_array_mut()
        .expect("entries");
    for (entry, listed) in entries.iter_mut().zip(identifiers) {
        if listed.as_array().is_some_and(|listed| !listed.is_empty()) {
            entry["resource"]["identifier"] = listed.clone();
        }
    }
    super::registry::feed(harness, &message, FHIR_JSON).await
}

/// The response code of an ITI-93 answer and its warnings.
pub(super) fn outcome(answer: &Answer) -> (String, Vec<(String, String)>) {
    let header = header_of(answer);
    let code = header["response"]["code"].as_str().unwrap_or_default();
    let details = &header["response"]["details"];
    if details.is_null() {
        return (code.to_owned(), Vec::new());
    }
    assert_eq!("#outcome", details["reference"]);
    (code.to_owned(), warned(&header["contained"][0]["issue"]))
}

/// A warning of `code` on what `path` names in the Patient of `entry`.
fn on(entry: usize, path: &str, code: &str) -> (String, String) {
    let entry = super::registry::entry(entry);
    (format!("{entry}.resource{path}"), code.to_owned())
}

/// The warning on the vendored create message, whose second Patient has a `seealso`
/// link to `RelatedPerson/ex-related-mom`.
///
/// PMIR 1.6.0 §2:3.93.4.1.3 has the Registry persist the master identity, and
/// Volume 1 §49 counts "a mother's identity linked to a newborn" among what it holds.
/// This Registry keeps no related person, so the link is lost and the Source is told.
// TODO(#1335): the Registry keeps the link, and this warning goes.
pub(super) fn mother() -> (String, String) {
    on(1, ".link[0]", "not-supported")
}

#[tokio::test]
async fn iti_93_names_each_identifier_it_does_not_store_and_applies_the_message() {
    if !e2e_enabled() {
        return;
    }
    let harness = Harness::start(with_master()).await;
    let mut over = number(BSN_SYSTEM, bsn(65).expose());
    over["use"] = json!("old");
    let answer = message(
        &harness,
        "Create",
        &[
            json!([number(BSN_SYSTEM, bsn(66).expose()), number(NOWHERE, "X-1")]),
            json!([over, {"value": "X-2"}, number(MASTER, SECOND)]),
        ],
    )
    .await;
    assert_eq!(
        (
            String::from("ok"),
            vec![
                on(0, ".identifier[1]", "code-invalid"),
                on(1, ".identifier[0]", "business-rule"),
                on(1, ".identifier[1]", "required"),
                mother(),
            ]
        ),
        outcome(&answer),
        "{}",
        answer.body
    );
    for value in ["X-1", "X-2", bsn(65).expose()] {
        assert!(!answer.body.contains(value), "no value is told");
    }
    let first = vec![format!("Patient/{FIRST}")];
    assert_eq!(
        first,
        owner(&harness, BSN_SYSTEM, bsn(66).expose()).await,
        "the change is applied"
    );
}

#[tokio::test]
async fn an_iti_93_patient_whose_every_identifier_is_unknown_is_applied() {
    if !e2e_enabled() {
        return;
    }
    let harness = Harness::start(with_master()).await;
    let unknown = ["X-1", "X-2"].map(|value| json!([number(NOWHERE, value)]));
    let answer = message(&harness, "Create", &unknown).await;
    let [first, second] = [0, 1].map(|entry| on(entry, ".identifier[0]", "code-invalid"));
    assert_eq!(
        (String::from("ok"), vec![first, second, mother()]),
        outcome(&answer),
        "{}",
        answer.body
    );
    let first = vec![format!("Patient/{FIRST}")];
    assert_eq!(first, owner(&harness, MASTER, FIRST).await);
}

#[tokio::test]
async fn iti_93_names_an_identifier_beside_a_change_it_refuses() {
    if !e2e_enabled() {
        return;
    }
    let harness = Harness::start(with_master()).await;
    let answer = message(
        &harness,
        "Create",
        &[
            json!([number(NOWHERE, "X-1")]),
            json!([number(BSN_SYSTEM, " - "), number(NOWHERE, "X-2")]),
        ],
    )
    .await;
    let (code, warnings) = outcome(&answer);
    assert_eq!("fatal-error", code, "{}", answer.body);
    assert_eq!(vec![on(0, ".identifier[0]", "code-invalid")], warnings);
    let header = header_of(&answer);
    let refused = &header["contained"][0]["issue"][0];
    assert_eq!("error", refused["severity"]);
    assert_eq!(super::registry::entry(1), refused["expression"][0]);
}

#[tokio::test]
async fn an_iti_93_merge_names_the_number_the_survivor_does_not_take() {
    if !e2e_enabled() {
        return;
    }
    let harness = Harness::start(with_master()).await;
    let numbers = [67, 68].map(|index| json!([number(BSN_SYSTEM, bsn(index).expose())]));
    let created = message(&harness, "Create", &numbers).await;
    assert_eq!((String::from("ok"), vec![mother()]), outcome(&created));
    let merged = message(&harness, "Merge", &[]).await;
    assert_eq!(
        (String::from("ok"), vec![on(0, "", "business-rule")]),
        outcome(&merged),
        "{}",
        merged.body
    );
}

#[tokio::test]
async fn an_iti_93_update_is_told_that_it_leaves_out_a_number_a_merge_gave() {
    if !e2e_enabled() {
        return;
    }
    let harness = Harness::start(with_master()).await;
    let numbers = [json!([]), json!([number(BSN_SYSTEM, bsn(69).expose())])];
    message(&harness, "Create", &numbers).await;
    let merged = message(&harness, "Merge", &[]).await;
    assert_eq!((String::from("ok"), Vec::new()), outcome(&merged));
    let first = vec![format!("Patient/{FIRST}")];
    assert_eq!(first, owner(&harness, BSN_SYSTEM, bsn(69).expose()).await);
    let updated = message(&harness, "Update", &[]).await;
    assert_eq!(
        (String::from("ok"), vec![on(0, "", "business-rule")]),
        outcome(&updated),
        "{}",
        updated.body
    );
    let again = message(&harness, "Update", &[]).await;
    assert_eq!((String::from("ok"), Vec::new()), outcome(&again));
}

#[tokio::test]
async fn an_iti_93_update_after_a_merge_in_one_message_is_told_at_its_own_entry() {
    if !e2e_enabled() {
        return;
    }
    let harness = Harness::start(with_master()).await;
    let numbers = [json!([]), json!([number(BSN_SYSTEM, bsn(71).expose())])];
    message(&harness, "Create", &numbers).await;
    let mut both = vendored("Merge");
    let update = vendored("Update")["entry"][1]["resource"]["entry"][0].clone();
    both["entry"][1]["resource"]["entry"]
        .as_array_mut()
        .expect("entries")
        .push(update);
    let answer = super::registry::feed(&harness, &both, FHIR_JSON).await;
    assert_eq!(
        (String::from("ok"), vec![on(1, "", "business-rule")]),
        outcome(&answer),
        "{}",
        answer.body
    );
}

/// A `Patient.link` of `code` to `other`.
fn link(code: &str, other: &Value) -> Value {
    json!({"type": code, "other": other})
}

// NOTE: PIXm 3.1.0 §2:3.104.4.2.2, "a link of type 'replaced-by' shall be added": no other type
// resolves a duplicate.
#[tokio::test]
async fn iti_104_names_each_link_that_merges_nothing_and_never_what_it_points_at() {
    if !e2e_enabled() {
        return;
    }
    let harness = Harness::start(synthetic_seeds()).await;
    let plain = patient("1950-01-02", &[number(HOSPITAL_DOMAIN, "H-1")], None);
    fed(&harness, "H-1", &plain).await;
    let second = patient("1962-05-06", &[number(HOSPITAL_DOMAIN, "H-400417")], None);
    fed(&harness, "H-400417", &second).await;
    let owners = async || {
        [
            owner(&harness, HOSPITAL_DOMAIN, "H-1").await,
            owner(&harness, HOSPITAL_DOMAIN, "H-400417").await,
        ]
    };
    let before = owners().await;
    assert_ne!(before[0], before[1]);
    let other = json!({"identifier": number(HOSPITAL_DOMAIN, "H-400417")});
    let mut linked = serde_json::to_value(&plain).expect("a patient");
    linked["link"] = json!(["replaces", "refer", "seealso"].map(|code| link(code, &other)));
    let linked: Document = serde_json::from_value(linked).expect("a patient");
    let answer = harness.feed(HOSPITAL_DOMAIN, "H-1", &linked).await;
    assert_eq!(StatusCode::OK, answer.status, "{}", answer.body);
    let told = [0, 1, 2].map(|place| {
        (
            format!("Patient.link[{place}]"),
            String::from("not-supported"),
        )
    });
    assert_eq!(told.to_vec(), warned(&answer.json()["issue"]));
    assert!(!answer.body.contains("H-400417"), "no reference is told");
    assert_eq!(before, owners().await, "nothing is merged");
}

#[tokio::test]
async fn an_iti_104_merge_names_only_the_link_that_does_not_merge() {
    if !e2e_enabled() {
        return;
    }
    let harness = Harness::start(synthetic_seeds()).await;
    for (value, birth) in [("H-1", "1950-01-02"), ("H-2", "1962-05-06")] {
        let plain = patient(birth, &[number(HOSPITAL_DOMAIN, value)], None);
        fed(&harness, value, &plain).await;
    }
    let merge = patient("1962-05-06", &[number(HOSPITAL_DOMAIN, "H-2")], Some("H-1"));
    let mut linked = serde_json::to_value(&merge).expect("a patient");
    let other = json!({"identifier": number(HOSPITAL_DOMAIN, "H-3")});
    linked["link"]
        .as_array_mut()
        .expect("links")
        .insert(0, link("seealso", &other));
    let linked: Document = serde_json::from_value(linked).expect("a patient");
    assert_eq!(
        vec![(
            String::from("Patient.link[0]"),
            String::from("not-supported")
        )],
        fed(&harness, "H-2", &linked).await
    );
    assert_eq!(
        owner(&harness, HOSPITAL_DOMAIN, "H-1").await,
        owner(&harness, HOSPITAL_DOMAIN, "H-2").await,
        "the other link merges"
    );
}

#[tokio::test]
async fn iti_93_names_a_link_that_merges_nothing_and_applies_the_change() {
    if !e2e_enabled() {
        return;
    }
    let harness = Harness::start(with_master()).await;
    let mut create = vendored("Create");
    let other = json!({"reference": format!("Patient/{SECOND}")});
    create["entry"][1]["resource"]["entry"][0]["resource"]["link"] =
        json!([link("replaces", &other)]);
    let answer = super::registry::feed(&harness, &create, FHIR_JSON).await;
    assert_eq!(
        (
            String::from("ok"),
            vec![on(0, ".link[0]", "not-supported"), mother()]
        ),
        outcome(&answer),
        "{}",
        answer.body
    );
    assert!(!answer.body.contains(SECOND), "no reference is told");
    for id in [FIRST, SECOND] {
        assert_eq!(
            vec![format!("Patient/{id}")],
            owner(&harness, MASTER, id).await,
            "nothing is merged"
        );
    }
}

// NOTE: FHIR R4 link-type `replaces`: it "points back to an inactive patient resource that has been
// merged into this resource", which the merge holds, and §8.1.4 has every type say "the same patient".
#[tokio::test]
async fn iti_104_tells_nothing_of_a_link_to_another_record_of_the_person() {
    if !e2e_enabled() {
        return;
    }
    let harness = Harness::start(synthetic_seeds()).await;
    let kept = patient("1950-01-02", &[number(HOSPITAL_DOMAIN, "H-1")], None);
    fed(&harness, "H-1", &kept).await;
    let second = patient("1962-05-06", &[number(HOSPITAL_DOMAIN, "H-2")], None);
    fed(&harness, "H-2", &second).await;
    let person = owner(&harness, HOSPITAL_DOMAIN, "H-2").await;
    let merge = patient("1962-05-06", &[number(HOSPITAL_DOMAIN, "H-2")], Some("H-1"));
    fed(&harness, "H-2", &merge).await;
    let subsumed = json!({"identifier": number(HOSPITAL_DOMAIN, "H-2")});
    let mut linked = serde_json::to_value(&kept).expect("a patient");
    linked["link"] = json!([
        link("replaces", &subsumed),
        link("refer", &subsumed),
        link("seealso", &subsumed),
        link("replaces", &json!({"reference": person[0]})),
    ]);
    let linked: Document = serde_json::from_value(linked).expect("a patient");
    assert_eq!(
        Vec::<(String, String)>::new(),
        fed(&harness, "H-1", &linked).await
    );
}

#[tokio::test]
async fn iti_93_tells_nothing_of_a_replaces_link_to_an_identity_merged_into_this_one() {
    if !e2e_enabled() {
        return;
    }
    let harness = Harness::start(with_master()).await;
    message(&harness, "Create", &[]).await;
    message(&harness, "Merge", &[]).await;
    let mut update = vendored("Update");
    let other = json!({"reference": format!("Patient/{SECOND}")});
    update["entry"][1]["resource"]["entry"][0]["resource"]["link"] =
        json!([link("replaces", &other)]);
    let answer = super::registry::feed(&harness, &update, FHIR_JSON).await;
    assert_eq!(
        (String::from("ok"), Vec::new()),
        outcome(&answer),
        "{}",
        answer.body
    );
}

#[tokio::test]
async fn an_iti_93_link_to_a_patient_of_another_server_is_told() {
    if !e2e_enabled() {
        return;
    }
    let harness = Harness::start(with_master()).await;
    message(&harness, "Create", &[]).await;
    let mut update = vendored("Update");
    let other = json!({"reference": format!("https://other.example.org/fhir/Patient/{FIRST}")});
    update["entry"][1]["resource"]["entry"][0]["resource"]["link"] = json!([link("refer", &other)]);
    let answer = super::registry::feed(&harness, &update, FHIR_JSON).await;
    assert_eq!(
        (String::from("ok"), vec![on(0, ".link[0]", "not-supported")]),
        outcome(&answer),
        "{}",
        answer.body
    );
}
