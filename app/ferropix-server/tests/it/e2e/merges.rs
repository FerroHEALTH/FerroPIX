// SPDX-FileCopyrightText: Cadasto B.V.
// SPDX-License-Identifier: BUSL-1.1

//! A steward's merge and its revert over PostgreSQL 19 (#108), behind
//! `FERROPIX_E2E`: merges and reverts unwind in order with the ITI-83
//! answers checked after each step, the preview names what the merge then
//! does, and a feed between the preview and the merge makes it `409`.
//!
//! Every name, date and identifier is synthetic.

use ferropix_operator_api::merge::{Outcome, Party, Preview};
use ferropix_operator_api::search::Results;
use ferropix_testkit::containers::e2e_enabled;
use ferropix_testkit::synthetic::{HOSPITAL_DOMAIN, LABORATORY_DOMAIN, PRACTICE_DOMAIN};
use http::StatusCode;
use sqlx::{PgConnection, Postgres, Transaction};
use uuid::Uuid;

use super::decisions::{fed, patient, queue};
use super::operator::{STEWARD, document, get, post, viewers, views};
use super::pixm::{Answer, Harness, synthetic_seeds};

/// Feeds `value` in `system` as a patient of its own and returns its person.
pub(super) async fn person(
    harness: &Harness,
    system: &str,
    value: &str,
    family: &str,
    birth: &str,
) -> String {
    fed(
        harness,
        system,
        value,
        &patient(system, value, family, "Mira", birth),
    )
    .await;
    let found: Results = document(
        &post(
            harness,
            "/operator/search/identifier",
            &format!(r#"{{"system":"{system}","value":"{value}"}}"#),
        )
        .await,
        "the search",
    );
    found.persons[0].id.clone()
}

/// Reads the preview of merging `merged` into `survivor`.
pub(super) async fn preview(harness: &Harness, survivor: &str, merged: &str) -> Preview {
    document(
        &get(
            harness,
            &format!("/operator/merges/preview?survivor={survivor}&merged={merged}"),
        )
        .await,
        "the merge preview",
    )
}

/// Reads the preview of reverting `merge`.
pub(super) async fn revert_preview(harness: &Harness, merge: &str) -> Preview {
    document(
        &get(harness, &format!("/operator/merges/preview?revert={merge}")).await,
        "the revert preview",
    )
}

/// The person merged, or restored, in `seen`.
pub(super) fn merged_of(seen: &Preview) -> &Party {
    seen.merged.as_ref().expect("the merge joined two persons")
}

/// Merges as `seen` previewed it.
pub(super) async fn merge(harness: &Harness, seen: &Preview) -> Answer {
    post(
        harness,
        "/operator/merges",
        &format!(
            r#"{{"survivor":"{}","survivor_version":"{}","merged":"{}","merged_version":"{}","reason":"synthetic merge"}}"#,
            seen.survivor.id,
            seen.survivor.version,
            merged_of(seen).id,
            merged_of(seen).version
        ),
    )
    .await
}

/// Reverts `merge` as `seen` previewed it.
pub(super) async fn revert(harness: &Harness, merge: &str, seen: &Preview) -> Answer {
    post(
        harness,
        &format!("/operator/merges/{merge}/revert"),
        &format!(
            r#"{{"survivor_version":"{}","reason":"synthetic revert"}}"#,
            seen.survivor.version
        ),
    )
    .await
}

/// The `system|value` identifiers ITI-83 answers for the hospital's `H-1`.
async fn cross_referenced(harness: &Harness) -> Vec<String> {
    let answer = harness
        .pix_get(
            HOSPITAL_DOMAIN,
            "H-1",
            &[LABORATORY_DOMAIN, PRACTICE_DOMAIN],
        )
        .await;
    answer.identifiers().into_iter().collect()
}

#[tokio::test]
async fn merges_and_reverts_unwind_in_order_and_iti_83_follows_each_step() {
    if !e2e_enabled() {
        return;
    }
    let harness = Harness::start(synthetic_seeds()).await;
    let a = person(&harness, HOSPITAL_DOMAIN, "H-1", "Ostendorp", "1950-01-02").await;
    let b = person(
        &harness,
        LABORATORY_DOMAIN,
        "L-1",
        "Quaadvliet",
        "1962-05-06",
    )
    .await;
    let c = person(&harness, PRACTICE_DOMAIN, "P-1", "Ruwhorst", "1977-09-10").await;
    assert!(cross_referenced(&harness).await.is_empty(), "three persons");
    let seen = preview(&harness, &a, &b).await;
    assert_eq!(
        1,
        seen.identifiers.len(),
        "the laboratory's identifier moves"
    );
    let before = harness.records().await;
    let first: Outcome = document(&merge(&harness, &seen).await, "the first merge");
    super::assert_blocks_mirror(harness.store.pool(), "a steward's merge").await;
    assert_eq!(
        before + 1,
        harness.records().await,
        "one BALP record per merge"
    );
    assert_eq!(1, first.moved);
    assert_eq!(
        vec![format!("{LABORATORY_DOMAIN}|L-1")],
        cross_referenced(&harness).await
    );

    let seen = preview(&harness, &a, &c).await;
    let second: Outcome = document(&merge(&harness, &seen).await, "the second merge");
    assert_eq!(
        vec![
            format!("{LABORATORY_DOMAIN}|L-1"),
            format!("{PRACTICE_DOMAIN}|P-1")
        ],
        cross_referenced(&harness).await
    );

    let out_of_order = revert_preview(&harness, &first.merge).await;
    assert_eq!(Some(second.merge.clone()), out_of_order.first_revert);
    let refused = revert(&harness, &first.merge, &out_of_order).await;
    assert_eq!(StatusCode::CONFLICT, refused.status, "{}", refused.body);
    assert!(refused.body.contains("reverted first"), "{}", refused.body);

    let seen = revert_preview(&harness, &second.merge).await;
    assert_eq!(None, seen.first_revert);
    assert_eq!(
        1,
        seen.identifiers.len(),
        "the practice's identifier moves back"
    );
    let undone: Outcome = document(&revert(&harness, &second.merge, &seen).await, "a revert");
    super::assert_blocks_mirror(harness.store.pool(), "a revert").await;
    assert_eq!(Some(c), undone.merged, "the practice's person stands again");
    assert_eq!(
        vec![format!("{LABORATORY_DOMAIN}|L-1")],
        cross_referenced(&harness).await
    );
    let again = revert(&harness, &second.merge, &seen).await;
    assert_eq!(StatusCode::CONFLICT, again.status, "a merge reverts once");

    let seen = revert_preview(&harness, &first.merge).await;
    document::<Outcome>(
        &revert(&harness, &first.merge, &seen).await,
        "the first revert",
    );
    assert!(
        cross_referenced(&harness).await.is_empty(),
        "three persons again"
    );
    let counted: (i64, i64) = sqlx::query_as(
        "SELECT count(*) FILTER (WHERE kind = 'merge'), count(*) FILTER (WHERE kind = 'unmerge')
         FROM pix.steward_action WHERE reason IS NOT NULL",
    )
    .fetch_one(harness.store.pool())
    .await
    .expect("the actions count");
    assert_eq!((2, 2), counted);
}

#[tokio::test]
async fn the_preview_names_what_the_merge_then_does() {
    if !e2e_enabled() {
        return;
    }
    let harness = Harness::start(synthetic_seeds()).await;
    let a = person(
        &harness,
        HOSPITAL_DOMAIN,
        "H-1",
        "Steenwijkel",
        "1981-02-03",
    )
    .await;
    let b = person(
        &harness,
        LABORATORY_DOMAIN,
        "L-1",
        "Steenwijkel",
        "1981-02-03",
    )
    .await;
    let queued = queue(&harness, "").await;
    assert_eq!(1, queued.total, "the two records are a candidate");
    let seen = preview(&harness, &a, &b).await;
    assert_eq!(vec![queued.rows[0].id.clone()], seen.candidates);
    let moved: Vec<String> = seen
        .identifiers
        .iter()
        .map(|row| row.domain.system.clone())
        .collect();
    let made: Outcome = document(&merge(&harness, &seen).await, "the merge");
    assert_eq!(seen.identifiers.len(), usize::try_from(made.moved).unwrap());
    assert_eq!(vec![LABORATORY_DOMAIN.to_owned()], moved);
    assert_eq!(0, queue(&harness, "").await.total, "the candidate closed");
    let status: String = sqlx::query_scalar("SELECT status FROM pix.candidate WHERE id = $1::uuid")
        .bind(&seen.candidates[0])
        .fetch_one(harness.store.pool())
        .await
        .expect("the candidate reads");
    assert_eq!("linked", status);
}

#[tokio::test]
async fn a_feed_between_the_preview_and_the_merge_makes_it_409() {
    if !e2e_enabled() {
        return;
    }
    let harness = Harness::start(synthetic_seeds()).await;
    let a = person(&harness, HOSPITAL_DOMAIN, "H-1", "Grevelink", "1944-11-12").await;
    let b = person(
        &harness,
        LABORATORY_DOMAIN,
        "L-1",
        "Haarbrink",
        "1958-07-08",
    )
    .await;
    let seen = preview(&harness, &a, &b).await;
    fed(
        &harness,
        LABORATORY_DOMAIN,
        "L-1",
        &patient(
            LABORATORY_DOMAIN,
            "L-1",
            "Haarbrink",
            "Mirabel",
            "1958-07-08",
        ),
    )
    .await;
    let refused = merge(&harness, &seen).await;
    assert_eq!(StatusCode::CONFLICT, refused.status, "{}", refused.body);
    for body in [
        format!(
            r#"{{"survivor":"{a}","survivor_version":"x","merged":"{a}","merged_version":"x","reason":"r"}}"#
        ),
        format!(
            r#"{{"survivor":"{a}","survivor_version":"x","merged":"{b}","merged_version":"x","reason":" "}}"#
        ),
    ] {
        let answer = post(&harness, "/operator/merges", &body).await;
        assert_eq!(StatusCode::BAD_REQUEST, answer.status, "{body}");
    }
    let unknown = get(
        &harness,
        &format!(
            "/operator/merges/preview?survivor={a}&merged=0192a1b2-c3d4-7e5f-8a9b-0c1d2e3f4a5b"
        ),
    )
    .await;
    assert_eq!(StatusCode::NOT_FOUND, unknown.status);
    let malformed = get(&harness, &format!("/operator/merges/preview?survivor={a}")).await;
    assert_eq!(StatusCode::BAD_REQUEST, malformed.status);
}

#[tokio::test]
async fn a_preview_records_a_view_of_each_of_its_two_persons() {
    if !e2e_enabled() {
        return;
    }
    let harness = Harness::start(synthetic_seeds()).await;
    let a = person(&harness, HOSPITAL_DOMAIN, "H-5", "Rietmolen", "1984-06-07").await;
    let b = person(
        &harness,
        LABORATORY_DOMAIN,
        "L-5",
        "Rietmolen",
        "1984-06-07",
    )
    .await;
    let (a_before, b_before) = (
        viewers(&harness, &a).await.len(),
        viewers(&harness, &b).await.len(),
    );
    let all = views(&harness).await;
    preview(&harness, &a, &b).await;
    assert_eq!(all + 2, views(&harness).await, "one view per person shown");
    for (person, before) in [(&a, a_before), (&b, b_before)] {
        let after = viewers(&harness, person).await;
        assert_eq!(before + 1, after.len(), "one view of the person");
        assert_eq!(Some(STEWARD), after.last().map(String::as_str));
    }
    let refused = get(
        &harness,
        &format!("/operator/merges/preview?survivor={a}&merged={a}"),
    )
    .await;
    assert_eq!(StatusCode::BAD_REQUEST, refused.status);
    assert_eq!(
        all + 2,
        views(&harness).await,
        "a refused preview records no view"
    );
}

/// Opens a transaction that gives `person`'s latest record its next version,
/// as a feed does, and leaves it uncommitted.
pub(super) async fn revising(harness: &Harness, person: &str) -> Transaction<'static, Postgres> {
    let mut transaction = harness.store.pool().begin().await.expect("a transaction");
    revise(&mut transaction, person).await;
    transaction
}

/// Gives `person`'s latest record its next version on `connection`.
async fn revise(connection: &mut PgConnection, person: &str) {
    let record: Uuid = sqlx::query_scalar(
        "SELECT r.id FROM pix.link l JOIN pix.source_record r ON r.id = l.record_id
         WHERE l.person_id = $1::uuid AND upper_inf(l.valid)
         ORDER BY r.id DESC LIMIT 1 FOR UPDATE OF r",
    )
    .bind(person)
    .fetch_one(&mut *connection)
    .await
    .expect("the person has a record");
    sqlx::query(
        r#"INSERT INTO pix.source_record_version (record_id, version, demographics, channel)
           SELECT v.record_id, v.version + 1, v.demographics || '{"birthDate": "1901-02-03"}', v.channel
           FROM pix.source_record_version v
           JOIN pix.source_record r ON r.id = v.record_id AND r.head_version = v.version
           WHERE r.id = $1"#,
    )
    .bind(record)
    .execute(&mut *connection)
    .await
    .expect("the version is written");
    sqlx::query("UPDATE pix.source_record SET head_version = head_version + 1 WHERE id = $1")
        .bind(record)
        .execute(&mut *connection)
        .await
        .expect("the head moves");
}

/// Returns once a session of the store waits for a lock.
async fn a_session_waits(harness: &Harness) {
    loop {
        let waits: bool = sqlx::query_scalar(
            "SELECT EXISTS (SELECT 1 FROM pg_stat_activity
                            WHERE datname = current_database() AND wait_event_type = 'Lock')",
        )
        .fetch_one(harness.store.pool())
        .await
        .expect("the sessions read");
        if waits {
            return;
        }
        tokio::task::yield_now().await;
    }
}

/// Commits `revision` once `decision` waits for it and returns the answer of
/// `decision`, which must not come before the commit.
pub(super) async fn overtaken(
    harness: &Harness,
    revision: Transaction<'static, Postgres>,
    decision: impl Future<Output = Answer>,
) -> Answer {
    let mut decision = std::pin::pin!(decision);
    tokio::select! {
        answer = &mut decision => {
            panic!("the decision did not wait for the revision: {}", answer.status)
        }
        () = a_session_waits(harness) => {}
    }
    revision.commit().await.expect("the revision commits");
    decision.await
}

/// Counts the merges made.
async fn merges(harness: &Harness) -> i64 {
    sqlx::query_scalar("SELECT count(*) FROM pix.merge")
        .fetch_one(harness.store.pool())
        .await
        .expect("the merges count")
}

#[tokio::test]
async fn a_revision_that_commits_while_the_merge_runs_makes_it_409() {
    if !e2e_enabled() {
        return;
    }
    let harness = Harness::start(synthetic_seeds()).await;
    let a = person(
        &harness,
        HOSPITAL_DOMAIN,
        "H-1",
        "Wolfswinkel",
        "1939-04-05",
    )
    .await;
    let b = person(&harness, LABORATORY_DOMAIN, "L-1", "Zandstra", "1966-02-03").await;
    for revised in [&a, &b] {
        let seen = preview(&harness, &a, &b).await;
        let revision = revising(&harness, revised).await;
        let refused = overtaken(&harness, revision, merge(&harness, &seen)).await;
        assert_eq!(StatusCode::CONFLICT, refused.status, "{}", refused.body);
    }
    assert_eq!(0, merges(&harness).await, "no merge is made");
}

#[tokio::test]
async fn a_revision_begun_before_a_later_change_still_makes_the_merge_409() {
    if !e2e_enabled() {
        return;
    }
    let harness = Harness::start(synthetic_seeds()).await;
    let a = person(&harness, HOSPITAL_DOMAIN, "H-1", "Terpstra", "1951-06-07").await;
    let b = person(&harness, LABORATORY_DOMAIN, "L-1", "Uitslag", "1973-08-09").await;
    let c = person(&harness, PRACTICE_DOMAIN, "P-1", "Vuursteen", "1988-10-11").await;
    // A transaction's time is the one it began at, so the version this one writes last is older
    // than the link made meanwhile, and the time of the person's latest change does not move.
    let mut slower = harness.store.pool().begin().await.expect("a transaction");
    sqlx::query("SELECT now()")
        .execute(&mut *slower)
        .await
        .expect("the transaction begins");
    let mut link = harness.store.pool().begin().await.expect("a transaction");
    sqlx::query(
        "UPDATE pix.link SET valid = tstzrange(lower(valid), clock_timestamp())
         WHERE person_id = $1::uuid AND upper_inf(valid)",
    )
    .bind(&c)
    .execute(&mut *link)
    .await
    .expect("the link closes");
    sqlx::query(
        "INSERT INTO pix.link (record_id, person_id, kind, valid, made_by)
         SELECT record_id, $2::uuid, 'steward', tstzrange(clock_timestamp(), NULL), 'synthetic'
         FROM pix.link WHERE person_id = $1::uuid",
    )
    .bind(&c)
    .bind(&b)
    .execute(&mut *link)
    .await
    .expect("the record joins the person");
    link.commit().await.expect("the change commits");
    let seen = preview(&harness, &a, &b).await;
    revise(&mut slower, &b).await;
    slower.commit().await.expect("the slower revision commits");
    let refused = merge(&harness, &seen).await;
    assert_eq!(StatusCode::CONFLICT, refused.status, "{}", refused.body);
    assert_eq!(0, merges(&harness).await, "no merge is made");
}

#[tokio::test]
async fn a_merge_of_another_person_than_the_previewed_one_is_409() {
    if !e2e_enabled() {
        return;
    }
    let harness = Harness::start(synthetic_seeds()).await;
    let a = person(
        &harness,
        HOSPITAL_DOMAIN,
        "H-1",
        "Kloosterman",
        "1947-12-01",
    )
    .await;
    // Two persons one transaction made share the time of their latest change.
    let made: Vec<Uuid> = sqlx::query_scalar(
        "INSERT INTO pix.person (status) SELECT 'active' FROM generate_series(1, 2) RETURNING id",
    )
    .fetch_all(harness.store.pool())
    .await
    .expect("two persons are made");
    let previewed = preview(&harness, &a, &made[0].to_string()).await;
    let other = preview(&harness, &a, &made[1].to_string()).await;
    assert_eq!(
        merged_of(&previewed).created_at,
        merged_of(&other).created_at
    );
    assert_ne!(merged_of(&previewed).version, merged_of(&other).version);
    let mut swapped = previewed.clone();
    swapped.merged.as_mut().expect("two persons").id = made[1].to_string();
    let refused = merge(&harness, &swapped).await;
    assert_eq!(StatusCode::CONFLICT, refused.status, "{}", refused.body);
    assert_eq!(0, merges(&harness).await, "no merge is made");
    document::<Outcome>(&merge(&harness, &previewed).await, "the previewed merge");
}
