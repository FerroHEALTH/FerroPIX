// SPDX-FileCopyrightText: Cadasto B.V.
// SPDX-License-Identifier: BUSL-1.1

//! The person list and the merge list over PostgreSQL 19 (#1132), behind
//! `FERROPIX_E2E`: the persons the latest change first with their state,
//! the text filter by name and by id prefix posted, the merges the newest
//! first with the one a revert may undo, one merge with what it changed,
//! and a `view` steward action per person each read shows.
//!
//! Every name, date and identifier is synthetic.

use ferropix_operator_api::merge::{MergeRecord, MergeState, Merges, Outcome};
use ferropix_operator_api::persons::{PersonState, Persons};
use ferropix_testkit::containers::e2e_enabled;
use ferropix_testkit::synthetic::{HOSPITAL_DOMAIN, LABORATORY_DOMAIN, PRACTICE_DOMAIN};
use http::StatusCode;

use super::decisions::{fed, patient};
use super::merges::{merge, person, preview, revert, revert_preview};
use super::operator::{STEWARD, document, get, post, viewers, views};
use super::pixm::{Harness, synthetic_seeds};

/// The ids of a page of persons, in its order.
fn ids(persons: &Persons) -> Vec<&str> {
    persons.rows.iter().map(|row| row.id.as_str()).collect()
}

#[tokio::test]
async fn the_persons_are_listed_the_latest_change_first_and_each_shown_is_viewed() {
    if !e2e_enabled() {
        return;
    }
    let harness = Harness::start(synthetic_seeds()).await;
    let first = person(
        &harness,
        HOSPITAL_DOMAIN,
        "H-31",
        "Oosterveld",
        "1961-03-04",
    )
    .await;
    let second = person(
        &harness,
        LABORATORY_DOMAIN,
        "L-31",
        "Zwanenburg",
        "1990-10-11",
    )
    .await;
    let listed: Persons = document(&get(&harness, "/operator/persons").await, "the persons");
    assert_eq!(2, listed.total);
    assert_eq!(vec![second.as_str(), first.as_str()], ids(&listed));
    let row = &listed.rows[1];
    assert_eq!(PersonState::Active, row.state);
    assert_eq!(Some("Mira Oosterveld"), row.summary.name.as_deref());
    assert_eq!(Some("1961-03-04"), row.summary.birth_date.as_deref());
    assert_eq!(1, row.records);
    assert_eq!(
        vec![HOSPITAL_DOMAIN],
        row.domains
            .iter()
            .map(|d| d.system.as_str())
            .collect::<Vec<_>>()
    );
    assert_eq!(
        Some(STEWARD),
        viewers(&harness, &first).await.last().map(String::as_str)
    );
    fed(
        &harness,
        HOSPITAL_DOMAIN,
        "H-31",
        &patient(HOSPITAL_DOMAIN, "H-31", "Oosterveld", "Mira", "1961-03-05"),
    )
    .await;
    let relisted: Persons = document(
        &get(&harness, "/operator/persons").await,
        "the persons again",
    );
    assert_eq!(
        vec![first.as_str(), second.as_str()],
        ids(&relisted),
        "a new version moves its person to the top"
    );
    let laboratory: Persons = document(
        &get(
            &harness,
            &format!("/operator/persons?domain={LABORATORY_DOMAIN}"),
        )
        .await,
        "the persons of the laboratory",
    );
    assert_eq!(vec![second.as_str()], ids(&laboratory));
    let paged: Persons = document(
        &get(&harness, "/operator/persons?limit=1").await,
        "the first page of one",
    );
    assert_eq!((2, Some(1), 1), (paged.total, paged.next, paged.rows.len()));
    let refused = get(&harness, "/operator/persons?name=Oosterveld").await;
    assert_eq!(
        StatusCode::BAD_REQUEST,
        refused.status,
        "a name never sits in the query"
    );
}

#[tokio::test]
async fn the_posted_text_finds_a_person_by_name_words_or_by_an_id_prefix() {
    if !e2e_enabled() {
        return;
    }
    let harness = Harness::start(synthetic_seeds()).await;
    let first = person(
        &harness,
        HOSPITAL_DOMAIN,
        "H-32",
        "Oosterveld",
        "1961-03-04",
    )
    .await;
    let second = person(
        &harness,
        LABORATORY_DOMAIN,
        "L-32",
        "Zwanenburg",
        "1990-10-11",
    )
    .await;
    let by_name: Persons = document(
        &post(
            &harness,
            "/operator/persons/filter",
            r#"{"text":"mira ooster"}"#,
        )
        .await,
        "the persons named",
    );
    assert_eq!(vec![first.as_str()], ids(&by_name));
    let prefix: String = second.chars().take(13).collect();
    let by_id: Persons = document(
        &post(
            &harness,
            "/operator/persons/filter",
            &format!(r#"{{"text":"{prefix}"}}"#),
        )
        .await,
        "the persons by id prefix",
    );
    assert!(
        ids(&by_id).contains(&second.as_str()),
        "the prefix finds its person"
    );
    let before = views(&harness).await;
    let none: Persons = document(
        &post(
            &harness,
            "/operator/persons/filter",
            r#"{"text":"Nobodyhere"}"#,
        )
        .await,
        "no person",
    );
    assert_eq!(0, none.total);
    assert_eq!(
        before,
        views(&harness).await,
        "a page that shows no one records no view"
    );
    let refused = post(
        &harness,
        "/operator/persons/filter",
        r#"{"text":"a","extra":1}"#,
    )
    .await;
    assert_eq!(StatusCode::BAD_REQUEST, refused.status);
}

#[tokio::test]
async fn a_merge_is_listed_with_its_parties_and_read_with_what_it_changed() {
    if !e2e_enabled() {
        return;
    }
    let harness = Harness::start(synthetic_seeds()).await;
    let survivor = person(&harness, HOSPITAL_DOMAIN, "H-33", "Lindeboom", "1975-05-06").await;
    let merged = person(&harness, PRACTICE_DOMAIN, "P-33", "Lindeboom", "1975-05-06").await;
    let seen = preview(&harness, &survivor, &merged).await;
    let made: Outcome = document(&merge(&harness, &seen).await, "the merge");
    let listed: Merges = document(&get(&harness, "/operator/merges").await, "the merges");
    assert_eq!(1, listed.total);
    let row = &listed.rows[0];
    assert_eq!(made.merge, row.id);
    let party = row.merged.as_ref().expect("the merge joined two persons");
    assert_eq!(
        (survivor.as_str(), merged.as_str()),
        (row.survivor.id.as_str(), party.id.as_str())
    );
    assert_eq!(
        Some("Mira Lindeboom"),
        party.summary.name.as_deref(),
        "the merged person shows its moved record"
    );
    assert_eq!((MergeState::Active, true), (row.state, row.latest));
    assert_eq!(STEWARD, row.made_by);
    let before = viewers(&harness, &merged).await.len();
    let record: MergeRecord = document(
        &get(&harness, &format!("/operator/merges/{}", made.merge)).await,
        "the merge read",
    );
    assert_eq!(Some("synthetic merge"), record.reason.as_deref());
    assert_eq!(1, record.moved.len(), "the practice record moved");
    assert_eq!(2, record.survivor_identifiers);
    assert!(record.first_undo.is_none());
    assert_eq!(
        before + 1,
        viewers(&harness, &merged).await.len(),
        "the read records a view"
    );
    let seen = revert_preview(&harness, &made.merge).await;
    let reverted = revert(&harness, &made.merge, &seen).await;
    assert_eq!(StatusCode::OK, reverted.status, "{}", reverted.body);
    let undone: Merges = document(
        &get(&harness, "/operator/merges?state=undone").await,
        "the undone merges",
    );
    assert_eq!(
        vec![MergeState::Undone],
        undone.rows.iter().map(|row| row.state).collect::<Vec<_>>()
    );
    let active: Merges = document(
        &get(&harness, "/operator/merges?state=active").await,
        "the standing merges",
    );
    assert_eq!(0, active.total);
    let named: Merges = document(
        &post(
            &harness,
            "/operator/merges/filter",
            r#"{"text":"Lindeboom"}"#,
        )
        .await,
        "the merges by name",
    );
    assert_eq!(1, named.total);
    let unknown = get(
        &harness,
        "/operator/merges/00000000-0000-7000-8000-000000000000",
    )
    .await;
    assert_eq!(StatusCode::NOT_FOUND, unknown.status);
    let refused = get(&harness, "/operator/merges?text=Lindeboom").await;
    assert_eq!(
        StatusCode::BAD_REQUEST,
        refused.status,
        "a name never sits in the query"
    );
}
