// SPDX-FileCopyrightText: Cadasto B.V.
// SPDX-License-Identifier: BUSL-1.1

//! A late record under the name a renamed twin had, when that twin no longer carries the number
//! they shared or her record was removed (#1521), behind `FERROPIX_E2E`. No specification
//! governs this: our own design. Every name, date and identifier is synthetic.
#![expect(
    clippy::disallowed_types,
    reason = "the test seam: the bodies and answers are JSON values"
)]

use ferropix_operator_api::candidate::AnotherChild;
use ferropix_server::feed::pair::{ONCE_BESIDE, ONCE_NUMBERED};
use ferropix_testkit::containers::e2e_enabled;
use ferropix_testkit::synthetic::{HOSPITAL_DOMAIN, LABORATORY_DOMAIN, PRACTICE_DOMAIN};
use http::Method;
use serde_json::json;
use uuid::Uuid;

use super::decisions::queue;
use super::feeds::condition;
use super::identifier_conflicts::{self, ABROAD};
use super::pixm::{Harness, synthetic_seeds};
use super::renamed_twin::{called, unnamed};
use super::renamed_twin_asked::{DAYS, joins_neither, late, numbered, since};
use super::renamed_twin_shown::waits;
use super::silent::ago;
use super::stand_in_kept::filled;
use super::undone::owner;
use super::unread::fed;
use super::{BSN_SYSTEM, bsn};

/// Removes the record `value` of `system` over ITI-104.
pub(super) async fn removed(harness: &Harness, system: &str, value: &str) {
    let uri = format!("/fhir/Patient?{}", condition(system, value));
    let answer = harness
        .send(Method::DELETE, &uri, Some(&harness.source()), &[], None)
        .await;
    assert!(answer.status.is_success(), "{}", answer.body);
}

/// Feeds the late record and asserts that it joins the hospital's H-2, that `more` more
/// pairs wait than before, and that none of those is there for want of a name.
async fn joins_the_other(harness: &Harness, more: u64, why: &str) {
    let (asked, open) = (queue(harness, "").await.total, unnamed(harness).await);
    late(harness).await;
    assert_eq!(
        owner(harness, HOSPITAL_DOMAIN, "H-2").await,
        owner(harness, LABORATORY_DOMAIN, "L-1").await,
        "{why}"
    );
    assert_eq!(
        open,
        unnamed(harness).await,
        "{why}: no name is in question"
    );
    assert_eq!(
        asked + more,
        queue(harness, "").await.total,
        "{why}: who waits"
    );
}

#[tokio::test]
async fn a_late_record_joins_neither_twin_when_the_renamed_one_has_her_own_number() {
    if !e2e_enabled() {
        return;
    }
    let harness = since(&called("Emma", DAYS)).await;
    let own = numbered("Emma", "H-1", 3);
    fed(&harness, HOSPITAL_DOMAIN, "H-1", &own).await;
    joins_neither(&harness, "renumbered").await;
}

#[tokio::test]
async fn a_late_record_does_not_join_the_twin_of_a_renamed_child_who_was_removed() {
    if !e2e_enabled() {
        return;
    }
    let harness = since(&called("Emma", DAYS)).await;
    removed(&harness, HOSPITAL_DOMAIN, "H-1").await;
    for _ in 0..2 {
        late(&harness).await;
        assert_ne!(
            owner(&harness, HOSPITAL_DOMAIN, "H-2").await,
            owner(&harness, LABORATORY_DOMAIN, "L-1").await,
            "it may be of the child who was removed"
        );
    }
    assert!(unnamed(&harness).await > 0, "a steward is asked");
}

#[tokio::test]
async fn a_twin_whose_merged_record_alone_had_the_number_is_found_through_it() {
    if !e2e_enabled() {
        return;
    }
    let harness = Harness::start(synthetic_seeds()).await;
    for value in ["H-2", "H-9"] {
        fed(&harness, HOSPITAL_DOMAIN, value, &called("Baby girl", DAYS)).await;
    }
    let own = numbered("Emma", "H-1", 3);
    fed(&harness, HOSPITAL_DOMAIN, "H-1", &own).await;
    let mut merged = called("Baby girl", DAYS);
    merged["active"] = json!(false);
    merged["link"] = json!([{"type": "replaced-by", "other": {
        "identifier": {"system": HOSPITAL_DOMAIN, "value": "H-1"}
    }}]);
    fed(&harness, HOSPITAL_DOMAIN, "H-9", &merged).await;
    joins_neither(&harness, "merged into a record with her own number").await;
}

#[tokio::test]
async fn a_child_beside_one_who_never_had_its_name_keeps_the_late_record() {
    if !e2e_enabled() {
        return;
    }
    let harness = Harness::start(synthetic_seeds()).await;
    fed(&harness, HOSPITAL_DOMAIN, "H-1", &called("Anna", DAYS)).await;
    fed(&harness, HOSPITAL_DOMAIN, "H-2", &called("Baby girl", DAYS)).await;
    fed(&harness, HOSPITAL_DOMAIN, "H-1", &called("Emma", DAYS)).await;
    let own = numbered("Emma", "H-1", 3);
    fed(&harness, HOSPITAL_DOMAIN, "H-1", &own).await;
    // Two national numbers: the late record waits beside Emma, as her sister does.
    joins_the_other(&harness, 1, "no other child had the name").await;
}

#[tokio::test]
async fn a_removed_record_of_the_child_itself_is_no_other_child() {
    if !e2e_enabled() {
        return;
    }
    let harness = Harness::start(synthetic_seeds()).await;
    fed(&harness, HOSPITAL_DOMAIN, "H-2", &called("Baby girl", DAYS)).await;
    fed(&harness, PRACTICE_DOMAIN, "P-1", &called("Baby girl", DAYS)).await;
    assert_eq!(
        owner(&harness, HOSPITAL_DOMAIN, "H-2").await,
        owner(&harness, PRACTICE_DOMAIN, "P-1").await,
        "one child"
    );
    fed(&harness, PRACTICE_DOMAIN, "P-1", &called("Emma", DAYS)).await;
    removed(&harness, PRACTICE_DOMAIN, "P-1").await;
    joins_the_other(&harness, 0, "the removed record was hers").await;
}

#[tokio::test]
async fn a_sibling_of_another_birth_date_is_no_twin() {
    if !e2e_enabled() {
        return;
    }
    let harness = Harness::start(synthetic_seeds()).await;
    let older = DAYS + 700;
    fed(
        &harness,
        HOSPITAL_DOMAIN,
        "H-1",
        &called("Baby girl", older),
    )
    .await;
    fed(&harness, HOSPITAL_DOMAIN, "H-2", &called("Baby girl", DAYS)).await;
    fed(&harness, HOSPITAL_DOMAIN, "H-1", &called("Emma", older)).await;
    let mut own = numbered("Emma", "H-1", 3);
    own["birthDate"] = json!(ago(older));
    fed(&harness, HOSPITAL_DOMAIN, "H-1", &own).await;
    joins_the_other(&harness, 0, "a sister of another year").await;
}

#[tokio::test]
async fn a_number_many_persons_hold_leads_to_no_twin() {
    if !e2e_enabled() {
        return;
    }
    let harness = Harness::start(identifier_conflicts::seeds()).await;
    let own = bsn(1);
    let (own, dummy) = ((BSN_SYSTEM, own.expose()), (ABROAD, "000000000"));
    for (value, family) in [
        ("H-11", "Proefsma"),
        ("H-12", "Voorbeeld"),
        ("H-13", "Testman"),
        ("H-14", "Fictief"),
        ("H-15", "Verzonnen"),
        ("H-16", "Bedacht"),
        ("H-1", "Wolderink"),
    ] {
        filled(&harness, HOSPITAL_DOMAIN, value, family, &[dummy]).await;
    }
    let held: i64 = sqlx::query_scalar("SELECT count(*) FROM pix.shared_number")
        .fetch_one(harness.store.pool())
        .await
        .expect("the shared numbers");
    assert_eq!(1, held, "the dummy says nothing of who a patient is");
    let mut emma = numbered("Emma", "H-1", 3);
    emma["identifier"][1] = json!({"system": dummy.0, "value": dummy.1});
    fed(&harness, HOSPITAL_DOMAIN, "H-1", &emma).await;
    fed(
        &harness,
        HOSPITAL_DOMAIN,
        "H-1",
        &numbered("Emma", "H-1", 3),
    )
    .await;
    for (system, value) in [(HOSPITAL_DOMAIN, "H-2"), (LABORATORY_DOMAIN, "L-1")] {
        filled(&harness, system, value, "Wolderink", &[own, dummy]).await;
    }
    assert_eq!(
        owner(&harness, HOSPITAL_DOMAIN, "H-2").await,
        owner(&harness, LABORATORY_DOMAIN, "L-1").await,
        "the other child had the dummy once, as many have"
    );
}

#[tokio::test]
async fn the_page_tells_of_a_twin_who_is_gone_without_her_name_or_number() {
    if !e2e_enabled() {
        return;
    }
    for gone in ["renumbered", "removed"] {
        let harness = since(&called("Emma", DAYS)).await;
        let emma = owner(&harness, HOSPITAL_DOMAIN, "H-1").await;
        let [emma] = emma.as_slice() else {
            panic!("one patient has it");
        };
        if gone == "removed" {
            removed(&harness, HOSPITAL_DOMAIN, "H-1").await;
        } else {
            // With another family name as well, no score makes a pair of her and the late record.
            let mut named = called("Emma", DAYS);
            named["name"][0]["family"] = json!("Proefsma");
            fed(&harness, HOSPITAL_DOMAIN, "H-1", &named).await;
            let mut own = numbered("Emma", "H-1", 3);
            own["name"] = named["name"].clone();
            fed(&harness, HOSPITAL_DOMAIN, "H-1", &own).await;
        }
        late(&harness).await;
        let pair = waits(&harness, "unnamed").await;
        let told = Some(AnotherChild { died: false });
        assert_eq!(told, pair.another_child, "{gone}");
        let text = serde_json::to_string(&pair).expect("a document");
        let number = bsn(3);
        let person = emma.trim_start_matches("Patient/");
        for hers in ["Emma", "Proefsma", "H-1", number.expose(), person] {
            assert!(!text.contains(hers), "{gone}: nothing says who she is");
        }
    }
}

#[tokio::test]
async fn a_renumbered_twin_of_one_family_name_is_listed_beside_the_pair() {
    if !e2e_enabled() {
        return;
    }
    let harness = since(&called("Emma", DAYS)).await;
    let own = numbered("Emma", "H-1", 3);
    fed(&harness, HOSPITAL_DOMAIN, "H-1", &own).await;
    late(&harness).await;
    let emma = owner(&harness, HOSPITAL_DOMAIN, "H-1").await;
    let pair = waits(&harness, "unnamed").await;
    let mut others = pair.others.iter();
    assert!(
        others.any(|one| emma.contains(&format!("Patient/{}", one.person))),
        "the late record waits beside her too"
    );
    assert_eq!(None, pair.another_child, "she is told of once");
}

#[tokio::test]
async fn a_mother_s_number_of_two_hundred_versions_is_read_by_its_index() {
    if !e2e_enabled() {
        return;
    }
    let harness = since(&called("Emma", DAYS)).await;
    for version in 0..200 {
        let mut mother = called("Testina", 11_000);
        mother["telecom"] = json!([{"system": "phone", "value": format!("0100000{version:03}")}]);
        fed(&harness, HOSPITAL_DOMAIN, "M-1", &mother).await;
    }
    let own = numbered("Emma", "H-1", 3);
    fed(&harness, HOSPITAL_DOMAIN, "H-1", &own).await;
    late(&harness).await;
    let pool = harness.store.pool();
    let (record, version): (Uuid, i32) = sqlx::query_as(
        "SELECT r.id, r.head_version FROM pix.source_record r
         JOIN pix.identifier_domain d ON d.id = r.domain_id WHERE d.system = $1",
    )
    .bind(LABORATORY_DOMAIN)
    .fetch_one(pool)
    .await
    .expect("the late record");
    let other = owner(&harness, HOSPITAL_DOMAIN, "H-2").await;
    let persons: Vec<&str> = other
        .iter()
        .map(|person| person.trim_start_matches("Patient/"))
        .collect();
    // The numbers of a hundred others for each version, so the number is one of many.
    sqlx::query(
        "INSERT INTO pix.carried_identifier
             (record_id, version, domain_id, identifier_hmac, identifier_sealed, key_id)
         SELECT c.record_id, c.version, c.domain_id, sha256(uuidv7()::text::bytea),
                c.identifier_hmac, c.key_id
         FROM pix.carried_identifier c, generate_series(1, 100)
         WHERE c.record_id <> $1",
    )
    .bind(record)
    .execute(pool)
    .await
    .expect("other numbers");
    sqlx::query("ANALYZE")
        .execute(pool)
        .await
        .expect("statistics");
    let all: Vec<Uuid> = sqlx::query_scalar("SELECT id FROM pix.source_record")
        .fetch_all(pool)
        .await
        .expect("the records");
    for statement in [ONCE_NUMBERED, ONCE_BESIDE] {
        let plan = format!("EXPLAIN (ANALYZE, BUFFERS, COSTS OFF, TIMING OFF) {statement}");
        let mut plan = sqlx::query_scalar(sqlx::AssertSqlSafe(plan))
            .bind(record)
            .bind(version)
            .bind(record)
            .bind(version)
            .bind(persons.as_slice());
        if statement == ONCE_BESIDE {
            plan = plan.bind(all.as_slice());
        }
        let plan: Vec<String> = plan.fetch_all(pool).await.expect("the plan reads");
        let plan = plan.join("\n");
        assert!(
            plan.contains("carried_identifier_lookup_idx")
                && !plan.contains("Seq Scan on carried_identifier"),
            "the number is looked up:\n{plan}"
        );
    }
}
