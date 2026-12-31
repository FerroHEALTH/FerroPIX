// SPDX-FileCopyrightText: Cadasto B.V.
// SPDX-License-Identifier: BUSL-1.1

//! What a steward keeps apart stays apart (#1255, #1278), over PostgreSQL 19.
//!
//! Behind `FERROPIX_E2E`: a record taken out of a person gets one of its own,
//! and no message joins the two again, nor two persons whose merge a steward
//! undid or that they called two patients, on a shared number and on a score;
//! only a steward's link does. Every name, date and identifier is synthetic.

use ferropix_operator_api::actions::Actions;
use ferropix_operator_api::person::{Person, Separated};
use ferropix_testkit::containers::e2e_enabled;
use ferropix_testkit::synthetic::{HOSPITAL_DOMAIN, LABORATORY_DOMAIN, PRACTICE_DOMAIN};
use fhir_types::codec::Value as Document;
use http::StatusCode;
use uuid::Uuid;

use super::decisions::{body, candidate, decide, fed, queue};
use super::merges::{merge, preview, revert, revert_preview};
use super::operator::{document, get, post};
use super::pixm::{Answer, Harness, synthetic_seeds};
use super::{BSN_SYSTEM, bsn};

/// Feeds `given` Wolderink, born in 1966, as `value` of `system`, carrying the
/// synthetic BSN at `number` when one is given.
pub(super) async fn feed(
    harness: &Harness,
    (system, value): (&str, &str),
    given: &str,
    number: Option<usize>,
) {
    let carried = number.map_or_default(|index| {
        format!(
            r#",{{"system":"{BSN_SYSTEM}","value":"{}"}}"#,
            bsn(index).expose()
        )
    });
    let patient: Document = serde_json::from_str(&format!(
        r#"{{"resourceType":"Patient","identifier":[{{"system":"{system}","value":"{value}"}}{carried}],"name":[{{"family":"Wolderink","given":["{given}"]}}],"gender":"female","birthDate":"1966-08-17"}}"#
    ))
    .expect("a patient");
    fed(harness, system, value, &patient).await;
}

/// The hospital's record.
pub(super) const HOSPITAL: (&str, &str) = (HOSPITAL_DOMAIN, "H-1");

/// The laboratory's record.
pub(super) const LABORATORY: (&str, &str) = (LABORATORY_DOMAIN, "L-1");

/// The person the open link of the record of `value` names.
pub(super) async fn person_of(harness: &Harness, value: &str) -> Uuid {
    sqlx::query_scalar(
        "SELECT l.person_id FROM pix.link l
         JOIN pix.source_record r ON r.id = l.record_id
         WHERE upper_inf(l.valid) AND r.identifier_value = $1",
    )
    .bind(value)
    .fetch_one(harness.store.pool())
    .await
    .expect("the record's person")
}

/// Whether the hospital's and the laboratory's records are in one person.
async fn joined(harness: &Harness) -> bool {
    person_of(harness, "H-1").await == person_of(harness, "L-1").await
}

/// The latest merge that stands.
pub(super) async fn latest_merge(harness: &Harness) -> String {
    sqlx::query_scalar("SELECT id::text FROM pix.merge WHERE reverted_at IS NULL ORDER BY made_at DESC, id DESC LIMIT 1")
        .fetch_one(harness.store.pool())
        .await
        .expect("a merge")
}

/// Undoes the latest merge.
pub(super) async fn undo_latest(harness: &Harness) {
    let merge = latest_merge(harness).await;
    let seen = revert_preview(harness, &merge).await;
    let undone = revert(harness, &merge, &seen).await;
    assert_eq!(StatusCode::OK, undone.status, "{}", undone.body);
}

/// Asserts that the one pair in the queue says a steward keeps it apart, and
/// returns its id.
async fn waits_as_kept_apart(harness: &Harness) -> String {
    let queued = queue(harness, "").await;
    assert_eq!(1, queued.total, "one pair");
    let id = queued.rows[0].id.clone();
    let read = candidate(harness, &id).await;
    assert_eq!(vec!["kept_apart"], read.evidence.conflicts);
    id
}

/// The person document of the record of `value`.
pub(super) async fn page(harness: &Harness, value: &str) -> Person {
    let person = person_of(harness, value).await;
    document(
        &get(harness, &format!("/operator/persons/{person}")).await,
        "the person",
    )
}

/// Takes the laboratory's record out of the person of `page`, read at `version`,
/// for `reason`.
pub(super) async fn separate(
    harness: &Harness,
    page: &Person,
    version: u32,
    reason: &str,
) -> Answer {
    let record = page
        .records
        .iter()
        .find(|record| record.domain.system == LABORATORY_DOMAIN)
        .expect("the laboratory's record");
    post(
        harness,
        &format!("/operator/persons/{}/separate", page.id),
        &format!(
            r#"{{"record":"{}","version":{version},"reason":"{reason}"}}"#,
            record.id
        ),
    )
    .await
}

#[tokio::test]
async fn a_record_taken_out_of_a_person_is_joined_again_only_by_a_steward() {
    if !e2e_enabled() {
        return;
    }
    let harness = Harness::start(synthetic_seeds()).await;
    feed(&harness, HOSPITAL, "Ada", Some(0)).await;
    feed(&harness, LABORATORY, "Ada", Some(0)).await;
    assert!(joined(&harness).await, "one number, name and birth date");
    let before = page(&harness, "H-1").await;
    let answer = separate(&harness, &before, 1, "two patients").await;
    let separated: Separated = document(&answer, "the separation");
    assert_eq!(
        separated.person,
        person_of(&harness, "L-1").await.to_string()
    );
    assert_eq!(before.id, person_of(&harness, "H-1").await.to_string());
    super::assert_blocks_mirror(harness.store.pool(), "a separation").await;
    for person in [&before.id, &separated.person] {
        let trail: Actions = document(
            &get(
                &harness,
                &format!("/operator/actions?kind=separate&person={person}"),
            )
            .await,
            "the trail",
        );
        assert_eq!(1, trail.total, "{person} names the decision");
        assert_eq!(Some("two patients"), trail.actions[0].reason.as_deref());
    }
    for record in [LABORATORY, HOSPITAL, LABORATORY] {
        feed(&harness, record, "Ada", Some(0)).await;
        assert!(!joined(&harness).await, "{record:?} joins nobody");
    }
    let pair = waits_as_kept_apart(&harness).await;
    let read = candidate(&harness, &pair).await;
    let linked = decide(&harness, &pair, &body("link", &read, "")).await;
    assert_eq!(StatusCode::OK, linked.status, "{}", linked.body);
    assert!(
        joined(&harness).await,
        "a steward joins what one kept apart"
    );
}

#[tokio::test]
async fn a_separation_is_refused_when_nothing_is_left_or_the_record_moved() {
    if !e2e_enabled() {
        return;
    }
    let harness = Harness::start(synthetic_seeds()).await;
    feed(&harness, LABORATORY, "Ada", Some(0)).await;
    let alone = page(&harness, "L-1").await;
    let refused = separate(&harness, &alone, 1, "two patients").await;
    assert_eq!(StatusCode::BAD_REQUEST, refused.status, "{}", refused.body);
    feed(&harness, HOSPITAL, "Ada", Some(0)).await;
    let both = page(&harness, "L-1").await;
    for (version, reason, status) in [
        (1, " ", StatusCode::BAD_REQUEST),
        (2, "two patients", StatusCode::CONFLICT),
    ] {
        let refused = separate(&harness, &both, version, reason).await;
        assert_eq!(status, refused.status, "{}", refused.body);
    }
    let elsewhere = Person {
        id: Uuid::nil().to_string(),
        ..both.clone()
    };
    let refused = separate(&harness, &elsewhere, 1, "two patients").await;
    assert_eq!(StatusCode::NOT_FOUND, refused.status, "{}", refused.body);
    let done = separate(&harness, &both, 1, "two patients").await;
    assert_eq!(StatusCode::OK, done.status, "{}", done.body);
    let again = separate(&harness, &both, 1, "two patients").await;
    assert_eq!(StatusCode::CONFLICT, again.status, "it left already");
}

#[tokio::test]
async fn persons_whose_merge_a_steward_undid_stay_apart_through_a_later_merge() {
    if !e2e_enabled() {
        return;
    }
    let harness = Harness::start(synthetic_seeds()).await;
    feed(&harness, HOSPITAL, "Ada", Some(0)).await;
    feed(&harness, LABORATORY, "Ada", None).await;
    assert!(!joined(&harness).await, "a likeness waits");
    feed(&harness, LABORATORY, "Ada", Some(0)).await;
    assert!(joined(&harness).await, "the number joins them");
    undo_latest(&harness).await;
    feed(&harness, LABORATORY, "Ada", Some(0)).await;
    assert!(!joined(&harness).await, "the undo stands");
    waits_as_kept_apart(&harness).await;
    feed(&harness, (PRACTICE_DOMAIN, "P-1"), "Quirine", None).await;
    let (practice, hospital) = (
        person_of(&harness, "P-1").await.to_string(),
        person_of(&harness, "H-1").await.to_string(),
    );
    let seen = preview(&harness, &practice, &hospital).await;
    let merged = merge(&harness, &seen).await;
    assert_eq!(StatusCode::OK, merged.status, "{}", merged.body);
    feed(&harness, LABORATORY, "Ada", Some(0)).await;
    assert!(
        !joined(&harness).await,
        "the undo stands for the person the hospital's was merged into"
    );
}

/// Feeds the hospital's and the laboratory's record, which a steward calls two
/// patients before both get one number.
pub(super) async fn called_two_patients(harness: &Harness) {
    feed(harness, HOSPITAL, "Ada", None).await;
    feed(harness, LABORATORY, "Ada", None).await;
    let queued = queue(harness, "").await;
    assert_eq!(1, queued.total);
    let read = candidate(harness, &queued.rows[0].id).await;
    let decided = decide(harness, &read.id, &body("not-a-match", &read, "")).await;
    assert_eq!(StatusCode::OK, decided.status, "{}", decided.body);
    feed(harness, HOSPITAL, "Ada", Some(0)).await;
    feed(harness, LABORATORY, "Ada", Some(0)).await;
    assert!(!joined(harness).await, "the decision stands");
}

#[tokio::test]
async fn a_pair_called_two_patients_is_not_joined_on_a_number_given_later() {
    if !e2e_enabled() {
        return;
    }
    let harness = Harness::start(synthetic_seeds()).await;
    called_two_patients(&harness).await;
    assert_eq!(
        0,
        queue(&harness, "").await.total,
        "and nobody is asked again while both state what they stated"
    );
}

#[tokio::test]
async fn a_score_joins_no_pair_a_steward_took_apart() {
    if !e2e_enabled() {
        return;
    }
    let harness = Harness::start_with(synthetic_seeds(), |settings| {
        settings.matching.auto_link = true;
    })
    .await;
    feed(&harness, HOSPITAL, "Ada", None).await;
    feed(&harness, LABORATORY, "Ada", None).await;
    assert!(joined(&harness).await, "the score joins them");
    undo_latest(&harness).await;
    feed(&harness, LABORATORY, "Ada", None).await;
    assert!(!joined(&harness).await, "the undo stands");
    waits_as_kept_apart(&harness).await;
}

#[tokio::test]
async fn an_undo_leaves_a_record_taken_out_since_where_it_is() {
    if !e2e_enabled() {
        return;
    }
    let harness = Harness::start(synthetic_seeds()).await;
    feed(&harness, HOSPITAL, "Ada", None).await;
    feed(&harness, LABORATORY, "Quirine", Some(0)).await;
    // The merge brings a record beside it, so that to take it out is not to undo the merge.
    feed(&harness, (PRACTICE_DOMAIN, "P-1"), "Quirine", Some(0)).await;
    let (hospital, laboratory) = (
        person_of(&harness, "H-1").await.to_string(),
        person_of(&harness, "L-1").await.to_string(),
    );
    assert_eq!(laboratory, person_of(&harness, "P-1").await.to_string());
    let seen = preview(&harness, &hospital, &laboratory).await;
    let merged = merge(&harness, &seen).await;
    assert_eq!(StatusCode::OK, merged.status, "{}", merged.body);
    let both = page(&harness, "H-1").await;
    let taken = separate(&harness, &both, 1, "a third patient").await;
    let own: Separated = document(&taken, "the separation");
    let merge = latest_merge(&harness).await;
    let seen = revert_preview(&harness, &merge).await;
    assert!(seen.stays.is_empty(), "{seen:?}");
    let back = seen
        .identifiers
        .iter()
        .map(|one| one.domain.system.as_str());
    assert!(
        !back.collect::<Vec<_>>().contains(&LABORATORY_DOMAIN),
        "the record is with neither person: {seen:?}"
    );
    let undone = revert(&harness, &merge, &seen).await;
    assert_eq!(StatusCode::OK, undone.status, "{}", undone.body);
    assert_eq!(own.person, person_of(&harness, "L-1").await.to_string());
    assert_eq!(laboratory, person_of(&harness, "P-1").await.to_string());
}

/// Feeds Ada's record `survivor` of `system`, and merges `subsumed` into it as its Source does
/// (PIXm 3.1.0 §2:3.104.4.2).
pub(super) async fn merged_by(harness: &Harness, system: &str, subsumed: &str, survivor: &str) {
    feed(harness, (system, survivor), "Ada", None).await;
    let message: Document = serde_json::from_str(&format!(
        r#"{{"resourceType":"Patient","active":false,"identifier":[{{"system":"{system}","value":"{subsumed}"}}],"name":[{{"family":"Wolderink","given":["Ada"]}}],"gender":"female","birthDate":"1966-08-17","link":[{{"type":"replaced-by","other":{{"identifier":{{"system":"{system}","value":"{survivor}"}}}}}}]}}"#
    ))
    .expect("a patient");
    fed(harness, system, subsumed, &message).await;
}

/// Asserts that no merge of the laboratory's record joins it to the hospital's,
/// which has its number, name and birth date, and that neither does the undo.
async fn assert_apart_through_merges(harness: &Harness) {
    for (subsumed, survivor) in [("L-1", "L-9"), ("L-9", "L-8")] {
        merged_by(harness, LABORATORY_DOMAIN, subsumed, survivor).await;
        let hospital = person_of(harness, "H-1").await;
        assert_ne!(hospital, person_of(harness, survivor).await, "{survivor}");
        feed(harness, HOSPITAL, "Ada", Some(0)).await;
        assert_ne!(hospital, person_of(harness, survivor).await, "{survivor}");
        assert_eq!(hospital, person_of(harness, "H-1").await);
    }
    undo_latest(harness).await;
    undo_latest(harness).await;
    for record in [HOSPITAL, LABORATORY] {
        feed(harness, record, "Ada", Some(0)).await;
        assert!(!joined(harness).await, "the decision stands after the undo");
    }
}

#[tokio::test]
async fn a_pair_called_two_patients_stays_apart_when_its_source_merges_one() {
    if !e2e_enabled() {
        return;
    }
    let harness = Harness::start(synthetic_seeds()).await;
    called_two_patients(&harness).await;
    assert_apart_through_merges(&harness).await;
}

#[tokio::test]
async fn a_record_taken_out_of_a_person_stays_apart_when_its_source_merges_it() {
    if !e2e_enabled() {
        return;
    }
    let harness = Harness::start(synthetic_seeds()).await;
    feed(&harness, HOSPITAL, "Ada", Some(0)).await;
    feed(&harness, LABORATORY, "Ada", Some(0)).await;
    let both = page(&harness, "H-1").await;
    let taken = separate(&harness, &both, 1, "two patients").await;
    assert_eq!(StatusCode::OK, taken.status, "{}", taken.body);
    assert_apart_through_merges(&harness).await;
}

#[tokio::test]
async fn a_pair_called_two_patients_stays_apart_when_both_sources_merge_theirs() {
    if !e2e_enabled() {
        return;
    }
    let harness = Harness::start(synthetic_seeds()).await;
    called_two_patients(&harness).await;
    merged_by(&harness, HOSPITAL_DOMAIN, "H-1", "H-9").await;
    merged_by(&harness, LABORATORY_DOMAIN, "L-1", "L-9").await;
    let survivors = [(HOSPITAL_DOMAIN, "H-9"), (LABORATORY_DOMAIN, "L-9")];
    for record in survivors {
        feed(&harness, record, "Ada", Some(0)).await;
        let (hospital, laboratory) = (
            person_of(&harness, "H-9").await,
            person_of(&harness, "L-9").await,
        );
        assert_ne!(hospital, laboratory, "the decision stands after {record:?}");
    }
    let again = [(HOSPITAL_DOMAIN, "H-7"), (LABORATORY_DOMAIN, "L-7")];
    for record in again.into_iter().chain(survivors) {
        feed(&harness, record, "Ada", Some(0)).await;
        let (hospital, laboratory) = (
            person_of(&harness, "H-9").await,
            person_of(&harness, "L-9").await,
        );
        assert_ne!(hospital, laboratory, "the decision stands after {record:?}");
    }
}

#[tokio::test]
async fn a_pair_called_two_patients_stays_apart_when_either_merge_of_the_two_is_undone() {
    if !e2e_enabled() {
        return;
    }
    let harness = Harness::start(synthetic_seeds()).await;
    called_two_patients(&harness).await;
    merged_by(&harness, HOSPITAL_DOMAIN, "H-1", "H-9").await;
    merged_by(&harness, LABORATORY_DOMAIN, "L-1", "L-9").await;
    undo_latest(&harness).await;
    for record in [LABORATORY, (HOSPITAL_DOMAIN, "H-9")] {
        feed(&harness, record, "Ada", Some(0)).await;
        let survivor = person_of(&harness, "H-9").await;
        assert_ne!(survivor, person_of(&harness, "L-1").await, "{record:?}");
    }
    undo_latest(&harness).await;
    for record in [HOSPITAL, LABORATORY] {
        feed(&harness, record, "Ada", Some(0)).await;
        assert!(!joined(&harness).await, "{record:?}");
    }
}
