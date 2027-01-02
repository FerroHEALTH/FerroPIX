// SPDX-FileCopyrightText: Cadasto B.V.
// SPDX-License-Identifier: BUSL-1.1

//! What a steward is shown of a pair that no name tells apart: the name a child had before, that
//! a child died, and a third child no pair leads to (#1520), behind `FERROPIX_E2E`. No
//! specification governs this: our own design. Every name, date and identifier is synthetic.

#![expect(
    clippy::disallowed_types,
    reason = "the test seam: the bodies and answers are JSON values"
)]

use ferropix_operator_api::candidate::{AnotherChild, Candidate, CandidateRecord};
use ferropix_testkit::containers::e2e_enabled;
use ferropix_testkit::synthetic::{HOSPITAL_DOMAIN, LABORATORY_DOMAIN};
use http::{Method, StatusCode};
use serde_json::json;

use super::decisions::{body, candidate, decide, queue};
use super::feeds::condition;
use super::pixm::{Harness, synthetic_seeds};
use super::renamed_twin::{called, twins};
use super::renamed_twin_asked::{DAYS, answered, late, numbered, since};
use super::silent::ago;
use super::undone::owner;
use super::unread::fed;

/// The stand-in both children had, as a page writes it.
const BEFORE: &str = "Baby girl Wolderink";

/// The pair of the laboratory's late record that waits with `conflict`.
pub(super) async fn waits(harness: &Harness, conflict: &str) -> Candidate {
    for query in ["", "?deferred=true"] {
        for row in queue(harness, query).await.rows {
            let read = candidate(harness, &row.id).await;
            let late = [&read.a, &read.b]
                .iter()
                .any(|record| record.domain.system == LABORATORY_DOMAIN);
            if late && read.evidence.conflicts == [conflict] {
                return read;
            }
        }
    }
    panic!("no pair of the late record waits with {conflict}");
}

/// The hospital's record of `pair`, then the laboratory's.
fn sides(pair: &Candidate) -> [&CandidateRecord; 2] {
    if pair.a.domain.system == HOSPITAL_DOMAIN {
        [&pair.a, &pair.b]
    } else {
        [&pair.b, &pair.a]
    }
}

/// The names `record` had before.
fn before(record: &CandidateRecord) -> Vec<&str> {
    record.before.iter().map(|one| one.name.as_str()).collect()
}

/// How often a steward was noted to see the person `person`, an id or a `Patient/` reference.
async fn views(harness: &Harness, person: &str) -> i64 {
    sqlx::query_scalar(
        "SELECT count(*) FROM pix.steward_action WHERE kind = 'view' AND person_id::text = $1",
    )
    .bind(person.trim_start_matches("Patient/"))
    .fetch_one(harness.store.pool())
    .await
    .expect("the views read")
}

#[tokio::test]
async fn a_renamed_twin_is_shown_with_the_name_she_had_before_and_no_other() {
    if !e2e_enabled() {
        return;
    }
    let harness = twins(DAYS, &json!({}), false).await;
    for given in ["Sanne", "Emma"] {
        fed(&harness, HOSPITAL_DOMAIN, "H-1", &called(given, DAYS)).await;
    }
    late(&harness).await;
    let pair = waits(&harness, "number_alone").await;
    let [emma, other] = sides(&pair);
    assert_eq!(vec![BEFORE], before(emma), "the name the late record has");
    let name = emma.before.first().expect("a name");
    assert!(
        name.first <= name.last && name.first >= emma.began_at,
        "its days"
    );
    assert!(before(other).is_empty(), "the late record has one name");
    assert_eq!(None, pair.another_child, "the pair itself leads to her");
    let beside = waits(&harness, "unnamed").await;
    let [twin, _] = sides(&beside);
    assert!(before(twin).is_empty(), "she has that name now");
    let others = beside.others.iter().filter(|one| one.person == emma.person);
    let named: Vec<Vec<&str>> = others
        .map(|one| one.before.iter().map(|name| name.name.as_str()).collect())
        .collect();
    assert!(!named.is_empty(), "she is another candidate");
    assert!(
        named.iter().all(|names| names == &[BEFORE]),
        "each pair she is in says it, once: {named:?}"
    );
    for read in [&pair, &beside] {
        let text = serde_json::to_string(read).expect("a document");
        assert!(!text.contains("Sanne"), "no question rests on that name");
    }
    for record in harness.audit_texts().await {
        assert!(!record.contains("Baby girl") && !record.contains("Emma"));
    }
}

#[tokio::test]
async fn a_name_the_source_itself_calls_old_is_shown_as_one_from_before() {
    if !e2e_enabled() {
        return;
    }
    let mut said = called("Emma", DAYS);
    said["name"] = json!([
        {"family": "Wolderink", "given": ["Emma"]},
        {"use": "old", "family": "Wolderink", "given": ["Baby girl"]}
    ]);
    let harness = since(&said).await;
    late(&harness).await;
    let mut found = 0;
    for row in queue(&harness, "").await.rows {
        let pair = candidate(&harness, &row.id).await;
        let named = |one: &CandidateRecord| {
            let names = &one.demographics.names;
            names.iter().any(|name| name.given == ["Emma"])
        };
        for record in [&pair.a, &pair.b].into_iter().filter(|one| named(one)) {
            assert_eq!(vec![BEFORE], before(record));
            found += 1;
        }
    }
    assert!(found > 0, "Emma waits beside a child of that name");
}

#[tokio::test]
async fn the_death_of_a_child_stands_on_the_pair_the_queue_and_the_other_candidates() {
    if !e2e_enabled() {
        return;
    }
    let day = ago(3);
    let harness = twins(DAYS, &json!({"deceasedDateTime": day}), false).await;
    late(&harness).await;
    let pair = waits(&harness, "unnamed").await;
    let [twin, other] = sides(&pair);
    let death = twin.death.as_ref().expect("the twin died");
    assert_eq!(Some(day.as_str()), death.date.as_deref());
    assert!(other.death.is_none(), "the late record says nothing of it");
    let rows = queue(&harness, "").await.rows;
    let row = rows.iter().find(|row| row.id == pair.id).expect("its row");
    let died: Vec<&str> = [&row.a, &row.b]
        .into_iter()
        .filter(|side| side.death.is_some())
        .map(|side| side.domain.system.as_str())
        .collect();
    assert_eq!(vec![HOSPITAL_DOMAIN], died, "the queue says which");
    let emma = waits(&harness, "number_alone").await;
    assert!(
        emma.a.death.is_none() && emma.b.death.is_none(),
        "Emma lives"
    );
    let beside = emma.others.iter().find(|one| one.person == twin.person);
    let beside = beside.expect("the twin is another candidate");
    assert_eq!(
        Some(day.as_str()),
        beside.death.as_ref().and_then(|one| one.date.as_deref())
    );
}

#[tokio::test]
async fn a_deferred_pair_stays_among_the_other_candidates() {
    if !e2e_enabled() {
        return;
    }
    let harness = twins(DAYS, &json!({}), false).await;
    late(&harness).await;
    let pair = waits(&harness, "number_alone").await;
    let until = format!(r#","until":"{}""#, ago(-7));
    let answer = decide(&harness, &pair.id, &body("defer", &pair, &until)).await;
    assert_eq!(StatusCode::OK, answer.status, "{}", answer.body);
    let beside = waits(&harness, "unnamed").await;
    let deferred = beside.others.iter().find(|one| one.id == pair.id);
    let deferred = deferred.expect("the deferred pair is listed");
    assert!(deferred.deferred_until.is_some(), "with its day");
    assert_eq!(1, deferred.before.len(), "and the name from before");
}

#[tokio::test]
async fn the_name_of_a_merged_record_is_shown_and_its_earlier_patient_is_noted_as_seen() {
    if !e2e_enabled() {
        return;
    }
    let harness = Harness::start(synthetic_seeds()).await;
    for value in ["H-2", "H-9"] {
        fed(&harness, HOSPITAL_DOMAIN, value, &called("Baby girl", DAYS)).await;
    }
    fed(&harness, HOSPITAL_DOMAIN, "H-1", &called("Emma", DAYS)).await;
    let first = owner(&harness, HOSPITAL_DOMAIN, "H-9").await;
    let mut merged = called("Baby girl", DAYS);
    merged["active"] = json!(false);
    merged["link"] = json!([{"type": "replaced-by", "other": {
        "identifier": {"system": HOSPITAL_DOMAIN, "value": "H-1"}
    }}]);
    fed(&harness, HOSPITAL_DOMAIN, "H-9", &merged).await;
    late(&harness).await;
    let pair = waits(&harness, "number_alone").await;
    assert_eq!(vec![BEFORE], before(sides(&pair)[0]));
    let [first] = first.as_slice() else {
        panic!("one patient had it: {first:?}");
    };
    assert!(views(&harness, first).await > 0, "the trail notes it");
}

#[tokio::test]
async fn a_third_child_no_pair_leads_to_is_told_of_without_a_name_and_noted_as_seen() {
    if !e2e_enabled() {
        return;
    }
    for died in [false, true] {
        let harness = twins(DAYS, &json!({}), false).await;
        late(&harness).await;
        let emma = owner(&harness, HOSPITAL_DOMAIN, "H-1").await;
        if died {
            let mut said = called("Emma", DAYS);
            said["deceasedBoolean"] = json!(true);
            fed(&harness, HOSPITAL_DOMAIN, "H-1", &said).await;
        }
        let uri = format!("/fhir/Patient?{}", condition(HOSPITAL_DOMAIN, "H-1"));
        let answer = harness
            .send(Method::DELETE, &uri, Some(&harness.source()), &[], None)
            .await;
        assert!(answer.status.is_success(), "{}", answer.body);
        let [emma] = emma.as_slice() else {
            panic!("one patient had it: {emma:?}");
        };
        let seen = views(&harness, emma).await;
        let pair = waits(&harness, "unnamed").await;
        assert_eq!(Some(AnotherChild { died }), pair.another_child);
        let text = serde_json::to_string(&pair).expect("a document");
        assert!(!text.contains("Emma"), "not who it is");
        assert!(!text.contains(emma.trim_start_matches("Patient/")));
        assert!(views(&harness, emma).await > seen, "the trail notes it");
        let noted = harness.audit_texts().await;
        assert!(noted.iter().any(|one| one.contains(emma.as_str())));
    }
}

#[tokio::test]
async fn a_third_child_under_another_number_now_is_told_of_too() {
    if !e2e_enabled() {
        return;
    }
    let harness = twins(DAYS, &json!({}), false).await;
    late(&harness).await;
    fed(
        &harness,
        HOSPITAL_DOMAIN,
        "H-1",
        &numbered("Emma", "H-1", 3),
    )
    .await;
    let emma = owner(&harness, HOSPITAL_DOMAIN, "H-1").await;
    let pair = waits(&harness, "unnamed").await;
    let listed = pair
        .others
        .iter()
        .any(|one| emma.contains(&format!("Patient/{}", one.person)));
    assert_ne!(
        listed,
        pair.another_child.is_some(),
        "she is a candidate beside it or the line tells of her, once"
    );
}

#[tokio::test]
async fn nobody_is_told_of_a_third_child_whom_the_steward_ruled_out_or_who_is_not_there() {
    if !e2e_enabled() {
        return;
    }
    let harness = twins(DAYS, &json!({}), false).await;
    late(&harness).await;
    answered(&harness, "H-1", "not-a-match").await;
    let pair = waits(&harness, "unnamed").await;
    assert_eq!(None, pair.another_child, "the late record is not Emma's");

    let harness = Harness::start(synthetic_seeds()).await;
    for (system, value) in [(HOSPITAL_DOMAIN, "H-2"), (LABORATORY_DOMAIN, "L-1")] {
        fed(&harness, system, value, &json!({})).await;
    }
    let pair = waits(&harness, "unnamed").await;
    assert_eq!(None, pair.another_child, "two newborns, and no third");
}
