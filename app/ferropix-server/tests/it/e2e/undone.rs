// SPDX-FileCopyrightText: Cadasto B.V.
// SPDX-License-Identifier: BUSL-1.1

//! The undo of a merge a Source sent, over PostgreSQL 19 (#1267).
//!
//! Behind `FERROPIX_E2E`: after the undo each number answers its own person, with the
//! name, the identifiers and the pseudonym from before the merge, the Source
//! revises the patient again, merges that follow one another unwind, what
//! joined the survivor meanwhile is named as staying, and an undo made
//! before the repair is completed. PMIR 1.6.0 §2:3.93.4.1.3 leaves the undo
//! to local policy: our own design.
//!
//! Every name, date and identifier is synthetic.

use ferropix_operator_api::merge::Outcome;
use ferropix_server::feed::undone;
use ferropix_server::hl7v2::cursor::Cursors;
use ferropix_server::store::schema;
use ferropix_testkit::containers::e2e_enabled;
use ferropix_testkit::synthetic::{FAMILY_NAMES, HOSPITAL_DOMAIN, LABORATORY_DOMAIN};
use fhir_types::codec::Value as Document;
use http::{Method, StatusCode};

use super::decisions::{fed, patient};
use super::hl7v2::{V2, adt, bsn_cx, code};
use super::merges::{person, revert, revert_preview};
use super::operator::document;
use super::pixm::{Harness, carrying, synthetic_seeds};
use super::pseudonyms::{EHR, NAMESPACE, ask, pseudonyms, started};
use super::{BSN_SYSTEM, admin, assert_blocks_mirror, bsn};

/// Sends the hospital's Resolve Duplicate message (PIXm 3.1.0
/// §2:3.104.4.2.2): `subsumed`, a patient of `family` born on `birth`, is
/// replaced by `survivor`.
async fn resolved(harness: &Harness, subsumed: &str, survivor: &str, family: &str, birth: &str) {
    let body: Document = serde_json::from_str(&format!(
        r#"{{"resourceType":"Patient","active":false,"identifier":[{{"system":"{HOSPITAL_DOMAIN}","value":"{subsumed}"}}],"name":[{{"family":"{family}","given":["Mira"]}}],"gender":"female","birthDate":"{birth}","link":[{{"type":"replaced-by","other":{{"identifier":{{"system":"{HOSPITAL_DOMAIN}","value":"{survivor}"}}}}}}]}}"#
    ))
    .expect("a patient");
    fed(harness, HOSPITAL_DOMAIN, subsumed, &body).await;
}

/// The person ITI-83 answers for `value` in `system`.
async fn owner(harness: &Harness, system: &str, value: &str) -> Vec<String> {
    let answer = harness.pix_get(system, value, &[]).await;
    assert_eq!(StatusCode::OK, answer.status, "{value}: {}", answer.body);
    answer.target_ids()
}

/// Holds that ITI-83 answers `value` of the hospital with `person`.
async fn assert_owner(harness: &Harness, value: &str, person: &str) {
    assert_eq!(
        vec![format!("Patient/{person}")],
        owner(harness, HOSPITAL_DOMAIN, value).await,
        "the person of {value}"
    );
}

/// The latest merge that took `person`.
async fn merge_of(harness: &Harness, person: &str) -> String {
    sqlx::query_scalar(
        "SELECT id::text FROM pix.merge WHERE merged_id = $1::uuid ORDER BY made_at DESC LIMIT 1",
    )
    .bind(person)
    .fetch_one(harness.store.pool())
    .await
    .expect("the person was merged")
}

/// Undoes `merge` and returns how many numbers moved back.
async fn undo(harness: &Harness, merge: &str) -> u64 {
    let seen = revert_preview(harness, merge).await;
    assert_eq!(None, seen.first_revert, "no later merge stands in the way");
    let outcome: Outcome = document(&revert(harness, merge, &seen).await, "the undo");
    assert_eq!(
        seen.identifiers.len(),
        usize::try_from(outcome.moved).expect("a count"),
        "the undo moves what its preview named"
    );
    assert_blocks_mirror(harness.store.pool(), "an undo").await;
    outcome.moved
}

/// The person page the PDQm Supplier serves for `id`, as JSON text.
async fn served(harness: &Harness, id: &str) -> String {
    let answer = harness
        .send(
            Method::GET,
            &format!("/fhir/Patient/{id}"),
            Some(&harness.consumer()),
            &[],
            None,
        )
        .await;
    assert_eq!(StatusCode::OK, answer.status, "{}", answer.body);
    answer.body
}

#[tokio::test]
async fn the_undo_of_an_iti_104_merge_gives_the_number_back_and_the_source_revises_it() {
    if !e2e_enabled() {
        return;
    }
    let harness = started().await;
    let a = person(&harness, HOSPITAL_DOMAIN, "H-1", "Ostendorp", "1950-01-02").await;
    let b = person(&harness, HOSPITAL_DOMAIN, "H-2", "Quaadvliet", "1962-05-06").await;
    let own = pseudonyms(&ask(&harness, EHR, "H-2", &[NAMESPACE]).await);
    resolved(&harness, "H-2", "H-1", "Quaadvliet", "1962-05-06").await;
    assert_owner(&harness, "H-2", &a).await;

    let again = patient(
        HOSPITAL_DOMAIN,
        "H-2",
        "Quaadvliet",
        "Mirabel",
        "1962-05-06",
    );
    let refused = harness.feed(HOSPITAL_DOMAIN, "H-2", &again).await;
    assert_eq!(
        StatusCode::UNPROCESSABLE_ENTITY,
        refused.status,
        "the Source cannot undo through the feed: {}",
        refused.body
    );
    assert_owner(&harness, "H-2", &a).await;

    let merge = merge_of(&harness, &b).await;
    let told = refused.issue().1;
    assert!(told.contains(&merge), "the refusal names the merge: {told}");
    assert!(told.contains("steward"), "and who can undo it: {told}");
    let seen = revert_preview(&harness, &merge).await;
    assert_eq!(Some("Mira Quaadvliet"), seen.merged.summary.name.as_deref());
    assert_eq!(1, undo(&harness, &merge).await);
    assert_owner(&harness, "H-1", &a).await;
    assert_owner(&harness, "H-2", &b).await;
    assert_eq!(
        own,
        pseudonyms(&ask(&harness, EHR, "H-2", &[NAMESPACE]).await),
        "its own pseudonym again"
    );
    fed(&harness, HOSPITAL_DOMAIN, "H-2", &again).await;
    assert_owner(&harness, "H-2", &b).await;
    assert!(served(&harness, &b).await.contains("Mirabel"));

    let twice = revert(&harness, &merge, &seen).await;
    assert_eq!(StatusCode::CONFLICT, twice.status, "{}", twice.body);
    let unknown = revert(&harness, "0192a1b2-c3d4-7e5f-8a9b-0c1d2e3f4a5b", &seen).await;
    assert_eq!(StatusCode::NOT_FOUND, unknown.status, "{}", unknown.body);
    assert_owner(&harness, "H-2", &b).await;
}

#[tokio::test]
async fn the_undo_of_an_a40_restores_the_name_and_the_identifiers_from_before_it() {
    if !e2e_enabled() {
        return;
    }
    let v2 = Box::pin(V2::start(Cursors::default())).await;
    let survivor = format!("H-1^^^HOSP~{}", bsn_cx(50));
    let subsumed = format!("H-2^^^HOSP~{}", bsn_cx(51));
    for message in [
        adt("A01", "U-1", &survivor, 0, "19800229"),
        adt("A01", "U-2", &subsumed, 3, "19700101"),
    ] {
        assert_eq!(code(&v2.send(&message).await), "AA");
    }
    let a = owner(&v2.pix, HOSPITAL_DOMAIN, "H-1").await;
    let b = owner(&v2.pix, HOSPITAL_DOMAIN, "H-2").await;
    assert_ne!(a, b);
    let merge = adt("A40", "U-3", &survivor, 0, "19800229")
        .replace("PV1|1|O\r", "MRG|H-2^^^HOSP\rPV1|1|O\r");
    assert_eq!(code(&v2.send(&merge).await), "AA");
    assert_eq!(a, owner(&v2.pix, HOSPITAL_DOMAIN, "H-2").await);
    let refused = v2.send(&adt("A08", "U-4", &subsumed, 3, "19700101")).await;
    assert_eq!(code(&refused), "AE", "{refused}");

    let id = b[0].trim_start_matches("Patient/");
    let merge = merge_of(&v2.pix, id).await;
    assert!(
        refused.contains(&merge),
        "the ERR names the merge: {refused}"
    );
    assert_eq!(1, undo(&v2.pix, &merge).await);
    assert_eq!(a, owner(&v2.pix, HOSPITAL_DOMAIN, "H-1").await);
    assert_eq!(b, owner(&v2.pix, HOSPITAL_DOMAIN, "H-2").await);
    let carried = v2.pix.pix_get(HOSPITAL_DOMAIN, "H-2", &[]).await;
    let identifiers = carried.identifiers();
    let number = |index| format!("{BSN_SYSTEM}|{}", bsn(index).expose());
    assert!(identifiers.contains(&number(51)), "its own number");
    assert!(!identifiers.contains(&number(50)), "not the survivor's");
    let shown = served(&v2.pix, id).await;
    assert!(shown.contains(FAMILY_NAMES[3]), "its own name");
    assert!(!shown.contains(FAMILY_NAMES[0]), "not the survivor's");
}

#[tokio::test]
async fn merges_that_follow_one_another_unwind_from_the_last() {
    if !e2e_enabled() {
        return;
    }
    let harness = Harness::start(synthetic_seeds()).await;
    let number = bsn(52).expose().to_owned();
    let of = |system, value| {
        carrying(
            &patient(system, value, "Quaadvliet", "Mira", "1962-05-06"),
            BSN_SYSTEM,
            &number,
        )
    };
    fed(
        &harness,
        HOSPITAL_DOMAIN,
        "H-2",
        &of(HOSPITAL_DOMAIN, "H-2"),
    )
    .await;
    let laboratory = of(LABORATORY_DOMAIN, "L-2");
    fed(&harness, LABORATORY_DOMAIN, "L-2", &laboratory).await;
    let b = owner(&harness, HOSPITAL_DOMAIN, "H-2").await;
    assert_eq!(b, owner(&harness, LABORATORY_DOMAIN, "L-2").await);
    let b = b[0].trim_start_matches("Patient/").to_owned();
    let a = person(&harness, HOSPITAL_DOMAIN, "H-1", "Ostendorp", "1950-01-02").await;
    let c = person(&harness, HOSPITAL_DOMAIN, "H-3", "Ruwhorst", "1977-09-10").await;
    resolved(&harness, "H-2", "H-1", "Quaadvliet", "1962-05-06").await;
    resolved(&harness, "H-1", "H-3", "Ostendorp", "1950-01-02").await;
    let (first, second) = (merge_of(&harness, &b).await, merge_of(&harness, &a).await);
    assert_owner(&harness, "H-2", &c).await;

    let seen = revert_preview(&harness, &first).await;
    assert_eq!(Some(&second), seen.first_revert.as_ref());
    let refused = revert(&harness, &first, &seen).await;
    assert_eq!(StatusCode::CONFLICT, refused.status, "{}", refused.body);
    assert!(refused.body.contains("reverted first"), "{}", refused.body);
    assert_owner(&harness, "H-2", &c).await;

    assert_eq!(2, undo(&harness, &second).await, "H-1 and L-2");
    assert_owner(&harness, "H-3", &c).await;
    assert_owner(&harness, "H-1", &a).await;
    assert_owner(&harness, "H-2", &a).await;
    assert_eq!(2, undo(&harness, &first).await, "H-2 and L-2");
    assert_owner(&harness, "H-1", &a).await;
    assert_owner(&harness, "H-2", &b).await;
    assert_eq!(
        vec![format!("Patient/{b}")],
        owner(&harness, LABORATORY_DOMAIN, "L-2").await
    );
}

#[tokio::test]
async fn a_number_that_joined_the_survivor_since_is_named_and_stays() {
    if !e2e_enabled() {
        return;
    }
    let harness = Harness::start(synthetic_seeds()).await;
    let number = bsn(53).expose().to_owned();
    let of = |system, value| {
        carrying(
            &patient(system, value, "Ostendorp", "Mira", "1950-01-02"),
            BSN_SYSTEM,
            &number,
        )
    };
    fed(
        &harness,
        HOSPITAL_DOMAIN,
        "H-1",
        &of(HOSPITAL_DOMAIN, "H-1"),
    )
    .await;
    let a = owner(&harness, HOSPITAL_DOMAIN, "H-1").await;
    let b = person(&harness, HOSPITAL_DOMAIN, "H-2", "Quaadvliet", "1962-05-06").await;
    resolved(&harness, "H-2", "H-1", "Quaadvliet", "1962-05-06").await;
    let laboratory = of(LABORATORY_DOMAIN, "L-9");
    fed(&harness, LABORATORY_DOMAIN, "L-9", &laboratory).await;
    assert_eq!(a, owner(&harness, LABORATORY_DOMAIN, "L-9").await);

    let merge = merge_of(&harness, &b).await;
    let seen = revert_preview(&harness, &merge).await;
    let systems = |rows: &[ferropix_operator_api::candidate::PersonIdentifier]| {
        rows.iter()
            .map(|row| row.domain.system.clone())
            .collect::<Vec<_>>()
    };
    assert_eq!(vec![HOSPITAL_DOMAIN.to_owned()], systems(&seen.identifiers));
    assert_eq!(vec![LABORATORY_DOMAIN.to_owned()], systems(&seen.stays));
    assert_eq!(1, undo(&harness, &merge).await);
    assert_eq!(a, owner(&harness, LABORATORY_DOMAIN, "L-9").await);
    assert_owner(&harness, "H-2", &b).await;
}

/// Sets the store back to where 0072 left it, `merge` undone as it was then:
/// the person active again and the number still replaced.
async fn undone_before(harness: &Harness, merge: &str) {
    let owner = admin(harness.postgres()).await;
    for statement in [
        "ALTER TABLE pix.merge_effect DISABLE TRIGGER merge_effect_write_once",
        "DELETE FROM pix.merge_effect WHERE link_opened IS NULL",
        "ALTER TABLE pix.merge_effect ENABLE TRIGGER merge_effect_write_once",
        "DROP INDEX pix.merge_effect_record_idx",
        "ALTER TABLE pix.merge_effect DROP COLUMN replaced_by, DROP COLUMN version_before",
        "DELETE FROM pix._sqlx_migrations WHERE version IN (73, 74)",
    ] {
        sqlx::query(statement)
            .execute(&owner)
            .await
            .expect("the store is set back to where 0072 left it");
    }
    for statement in [
        "UPDATE pix.person SET status = 'active', merged_into = NULL
         WHERE id = (SELECT merged_id FROM pix.merge WHERE id = $1::uuid)",
        "UPDATE pix.merge SET reverted_at = now(), reverted_by = 'synthetic-steward'
         WHERE id = $1::uuid",
    ] {
        sqlx::query(statement)
            .bind(merge)
            .execute(harness.store.pool())
            .await
            .expect("the merge is undone as it was");
    }
}

#[tokio::test]
async fn an_undo_made_before_the_repair_is_completed_once() {
    if !e2e_enabled() {
        return;
    }
    let harness = Harness::start(synthetic_seeds()).await;
    let a = person(&harness, HOSPITAL_DOMAIN, "H-1", "Ostendorp", "1950-01-02").await;
    let b = person(&harness, HOSPITAL_DOMAIN, "H-2", "Quaadvliet", "1962-05-06").await;
    let c = person(&harness, HOSPITAL_DOMAIN, "H-3", "Ruwhorst", "1977-09-10").await;
    resolved(&harness, "H-2", "H-1", "Quaadvliet", "1962-05-06").await;
    resolved(&harness, "H-3", "H-1", "Ruwhorst", "1977-09-10").await;
    let (stands, broken) = (merge_of(&harness, &b).await, merge_of(&harness, &c).await);
    undone_before(&harness, &broken).await;
    assert_owner(&harness, "H-3", &a).await;

    schema::apply(&harness.store)
        .await
        .expect("the rest of the set applies");
    let completed = undone::complete(&harness.store).await;
    assert_eq!(1, completed.expect("the undone merges read"));
    assert_blocks_mirror(harness.store.pool(), "a completed undo").await;
    assert_owner(&harness, "H-3", &c).await;
    assert_owner(&harness, "H-2", &a).await;
    let completed = undone::complete(&harness.store).await;
    assert_eq!(0, completed.expect("the undone merges read"));

    assert_eq!(1, undo(&harness, &stands).await, "a merge made before 0073");
    assert_owner(&harness, "H-2", &b).await;
    let completed = undone::complete(&harness.store).await;
    assert_eq!(0, completed.expect("the undone merges read"));
}
