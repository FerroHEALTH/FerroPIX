// SPDX-FileCopyrightText: Cadasto B.V.
// SPDX-License-Identifier: BUSL-1.1

//! Children of one birth whom a name or a number of somebody else would join: the stand-in
//! a Source keeps as an `old` name, the number of their mother, and how many patients a number
//! names when several of them are children of one birth (#1384), behind `FERROPIX_E2E`. Every
//! name, date and identifier is synthetic.
#![expect(
    clippy::disallowed_types,
    reason = "the test seam: the bodies and answers are JSON values"
)]

use ferropix_server::hl7v2::cursor::Cursors;
use ferropix_server::store::unconfirmed::{Reason, unconfirmed};
use ferropix_testkit::containers::e2e_enabled;
use ferropix_testkit::synthetic::{
    FAMILY_NAMES, GIVEN_NAMES, HOSPITAL_DOMAIN, LABORATORY_DOMAIN, PRACTICE_DOMAIN,
};
use serde_json::{Value, json};

use super::hl7v2::{V2, adt, bsn_cx, code};
use super::identifier_conflicts::{self, ABROAD};
use super::pixm::{Harness, synthetic_seeds};
use super::silent::{ago, of, waiting};
use super::undone::owner;
use super::unread::{fed, joined};
use super::{BSN_SYSTEM, bsn};

/// A number typed for want of a real one.
const FILLER: (&str, &str) = (BSN_SYSTEM, "000000000");

/// What a Source states of a child born `born` that is called Emma and was "Baby girl" before,
/// the older name first.
fn emma(born: &str) -> Value {
    json!({"birthDate": born, "name": [
        {"use": "old", "family": "Wolderink", "given": ["Baby girl"]},
        {"family": "Wolderink", "given": ["Emma"]}
    ]})
}

#[tokio::test]
async fn a_late_record_under_the_old_name_of_a_named_child_waits() {
    if !e2e_enabled() {
        return;
    }
    let born = ago(400);
    let (named, baby) = (emma(&born), of(&born, &["Baby girl"], json!({})));
    for (hospital, laboratory) in [(&named, &baby), (&baby, &named)] {
        let harness = Harness::start(synthetic_seeds()).await;
        fed(&harness, HOSPITAL_DOMAIN, "H-1", hospital).await;
        fed(&harness, LABORATORY_DOMAIN, "L-1", laboratory).await;
        assert!(!joined(&harness).await, "it may be the twin of Emma");
        waiting(&harness, "unnamed", 1).await;
    }
}

/// PID-5.7 `NOUSE` and `BAD` are read as `HumanName.use` `old`.
#[tokio::test]
async fn in_iti_8_a_late_record_under_the_old_name_of_a_named_child_waits() {
    if !e2e_enabled() {
        return;
    }
    let born = ago(400);
    for kind in ["NOUSE", "BAD"] {
        let v2 = Box::pin(V2::start(Cursors::default())).await;
        let pid3 = format!("H-1^^^HOSP~{}", bsn_cx(0));
        let message = adt("A08", "T-1", &pid3, 0, &born.replace('-', ""));
        let name = format!("{}^{}^^^^^L", FAMILY_NAMES[0], GIVEN_NAMES[0]);
        let names = format!("Wolderink^Emma^^^^^L~Wolderink^Baby girl^^^^^{kind}");
        let message = message.replacen(&name, &names, 1);
        assert!(message.contains(&names), "{message}");
        let answer = v2.send(&message).await;
        assert_eq!("AA", code(&answer), "{answer}");
        let baby = of(&born, &["Baby girl"], json!({}));
        fed(&v2.pix, LABORATORY_DOMAIN, "L-1", &baby).await;
        assert!(!joined(&v2.pix).await, "{kind}: it may be the twin of Emma");
        waiting(&v2.pix, "unnamed", 1).await;
    }
}

#[tokio::test]
async fn an_old_name_holds_nobody_who_shares_the_name_of_today_or_is_older() {
    if !e2e_enabled() {
        return;
    }
    let (child, grown) = (ago(400), ago(6 * 366));
    for (first, second) in [
        (emma(&child), emma(&child)),
        (emma(&child), of(&child, &["Emma"], json!({}))),
        (emma(&grown), of(&grown, &["Baby girl"], json!({}))),
    ] {
        let harness = Harness::start(synthetic_seeds()).await;
        fed(&harness, HOSPITAL_DOMAIN, "H-1", &first).await;
        fed(&harness, LABORATORY_DOMAIN, "L-1", &second).await;
        assert!(joined(&harness).await, "{first} beside {second}");
    }
}

#[tokio::test]
async fn a_child_joined_on_a_name_its_source_calls_old_since_is_listed_and_stays_whole() {
    if !e2e_enabled() {
        return;
    }
    let born = ago(400);
    let baby = of(&born, &["Baby girl"], json!({}));
    let harness = Harness::start(synthetic_seeds()).await;
    fed(&harness, HOSPITAL_DOMAIN, "H-1", &baby).await;
    fed(&harness, LABORATORY_DOMAIN, "L-1", &baby).await;
    fed(&harness, HOSPITAL_DOMAIN, "H-1", &emma(&born)).await;
    assert!(joined(&harness).await, "nothing is taken apart");
    let listed = unconfirmed(&harness.store).await.expect("the list reads");
    let reasons: Vec<_> = listed.iter().flat_map(|one| &one.reasons).collect();
    assert_eq!(vec![&Reason::Unnamed], reasons);
}

#[tokio::test]
async fn a_score_does_not_take_the_number_of_the_mother_for_that_of_a_child() {
    if !e2e_enabled() {
        return;
    }
    let harness = Harness::start_with(synthetic_seeds(), |settings| {
        settings.matching.auto_link = true;
    })
    .await;
    let born = ago(400);
    let records = [
        (HOSPITAL_DOMAIN, "H-1"),
        (HOSPITAL_DOMAIN, "H-2"),
        (PRACTICE_DOMAIN, "P-1"),
    ];
    for (system, value) in records {
        let said = json!({
            "identifier": [
                {"system": system, "value": value},
                {"system": HOSPITAL_DOMAIN, "value": "H-9"}
            ],
            "gender": "female",
            "address": [{"line": ["Kade 1"], "city": "Voorbeeld", "postalCode": "1234 AB"}]
        });
        fed(&harness, system, value, &of(&born, &["Baby girl"], said)).await;
    }
    let mut persons = Vec::new();
    for (system, value) in records {
        persons.push(owner(&harness, system, value).await);
    }
    persons.sort();
    persons.dedup();
    assert_eq!(3, persons.len(), "{persons:?}");
}

/// Feeds `first` and `other` to two Sources with no number in common, and returns whether their
/// score alone made them one patient, with `auto_link` on.
async fn one_by_score(first: &Value, other: &Value) -> bool {
    let harness = Harness::start_with(synthetic_seeds(), |settings| {
        settings.matching.auto_link = true;
    })
    .await;
    for (system, value, said) in [
        (HOSPITAL_DOMAIN, "H-1", first),
        (LABORATORY_DOMAIN, "L-1", other),
    ] {
        let mut said = said.clone();
        said["identifier"] = json!([{"system": system, "value": value}]);
        said["gender"] = json!("female");
        said["address"] =
            json!([{"line": ["Kade 1"], "city": "Voorbeeld", "postalCode": "1234 AB"}]);
        fed(&harness, system, value, &said).await;
    }
    joined(&harness).await
}

#[tokio::test]
async fn a_score_joins_no_child_with_a_record_under_the_old_name() {
    if !e2e_enabled() {
        return;
    }
    let born = ago(400);
    let baby = of(&born, &["Baby girl"], json!({}));
    assert!(!one_by_score(&emma(&born), &baby).await, "it may be a twin");
    assert!(one_by_score(&emma(&born), &emma(&born)).await, "one child");
}

#[tokio::test]
async fn a_score_joins_no_two_young_children_whose_second_names_differ() {
    if !e2e_enabled() {
        return;
    }
    let maria = |second: &str| of(&ago(400), &["Maria", second], json!({}));
    assert!(!one_by_score(&maria("Ada"), &maria("Eva")).await);
}

/// Feeds a child of 400 days called `family`, as `value` of `system`, with `numbers` beside it.
pub(super) async fn filled(
    harness: &Harness,
    system: &str,
    value: &str,
    family: &str,
    numbers: &[(&str, &str)],
) {
    let stated: Vec<Value> = [(system, value)]
        .iter()
        .chain(numbers)
        .map(|(system, value)| json!({"system": system, "value": value}))
        .collect();
    let mut child = of(&ago(400), &["Baby girl"], json!({"identifier": stated}));
    child["name"][0]["family"] = json!(family);
    fed(harness, system, value, &child).await;
}

/// How many numbers the store holds as shared by too many.
async fn shared(harness: &Harness) -> i64 {
    sqlx::query_scalar("SELECT count(*) FROM pix.shared_number")
        .fetch_one(harness.store.pool())
        .await
        .expect("the shared numbers")
}

#[tokio::test]
async fn triplets_who_wait_count_once_beside_the_other_families_under_a_number() {
    if !e2e_enabled() {
        return;
    }
    let harness = Harness::start(synthetic_seeds()).await;
    for (system, value, family) in [
        (HOSPITAL_DOMAIN, "H-1", "Wolderink"),
        (HOSPITAL_DOMAIN, "H-2", "Wolderink"),
        (HOSPITAL_DOMAIN, "H-3", "Wolderink"),
        (LABORATORY_DOMAIN, "L-1", "Wolderink"),
        (HOSPITAL_DOMAIN, "H-4", "Proefsma"),
        (HOSPITAL_DOMAIN, "H-5", "Voorbeeld"),
        (HOSPITAL_DOMAIN, "H-6", "Testman"),
        (HOSPITAL_DOMAIN, "H-7", "Fictief"),
    ] {
        filled(&harness, system, value, family, &[FILLER]).await;
        assert_eq!(0, shared(&harness).await, "{value}: at most five families");
    }
    filled(&harness, HOSPITAL_DOMAIN, "H-8", "Verzonnen", &[FILLER]).await;
    assert_eq!(1, shared(&harness).await, "the sixth family");
}

/// Two family names count as two, so the number says nothing one patient sooner: nobody is
/// joined by it, which errs to the side of two patients.
#[tokio::test]
async fn twins_under_two_family_names_count_twice() {
    if !e2e_enabled() {
        return;
    }
    let harness = Harness::start(synthetic_seeds()).await;
    for (value, family) in [
        ("H-1", "Wolderink"),
        ("H-2", "Proefsma"),
        ("H-3", "Voorbeeld"),
        ("H-4", "Testman"),
        ("H-5", "Fictief"),
    ] {
        filled(&harness, HOSPITAL_DOMAIN, value, family, &[FILLER]).await;
    }
    assert_eq!(0, shared(&harness).await, "five may hold one number");
    filled(&harness, LABORATORY_DOMAIN, "L-1", "Verzonnen", &[FILLER]).await;
    assert_eq!(1, shared(&harness).await, "the twins are two of the six");
}

/// A child's own number, which six records that wait for a steward hold, keeps its meaning when
/// one of them also carries the number a ward types for every child.
#[tokio::test]
async fn a_childs_own_number_is_counted_apart_from_the_dummy_of_a_ward() {
    if !e2e_enabled() {
        return;
    }
    let harness = Harness::start(identifier_conflicts::seeds()).await;
    let own = bsn(1);
    let (own, dummy) = ((BSN_SYSTEM, own.expose()), (ABROAD, "000000000"));
    for value in ["H-1", "H-2", "H-3", "H-4", "H-5", "H-6"] {
        filled(&harness, HOSPITAL_DOMAIN, value, "Wolderink", &[own]).await;
    }
    for (value, family) in [
        ("H-11", "Proefsma"),
        ("H-12", "Voorbeeld"),
        ("H-13", "Testman"),
        ("H-14", "Fictief"),
        ("H-15", "Verzonnen"),
    ] {
        filled(&harness, HOSPITAL_DOMAIN, value, family, &[dummy]).await;
    }
    assert_eq!(0, shared(&harness).await, "one child, and five families");
    let both = [own, dummy];
    filled(&harness, LABORATORY_DOMAIN, "L-1", "Wolderink", &both).await;
    let noted: Vec<String> = sqlx::query_scalar(
        "SELECT d.system FROM pix.shared_number s JOIN pix.identifier_domain d ON d.id = s.domain_id",
    )
    .fetch_all(harness.store.pool())
    .await
    .expect("the shared numbers");
    assert_eq!(vec![ABROAD], noted, "the dummy alone says nothing");
}
