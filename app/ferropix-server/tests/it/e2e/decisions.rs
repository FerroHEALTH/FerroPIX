// SPDX-FileCopyrightText: Cadasto B.V.
// SPDX-License-Identifier: BUSL-1.1

//! The review queue and the steward's decisions over PostgreSQL 19 (#107),
//! behind `FERROPIX_E2E`: a link merges the two persons, a decision on a
//! stale read is `409`, a not-a-match pair stays out of the queue until a
//! record's demographics change, a deferral comes back on its day, and the
//! queue lists in its order under its filters, and the queue and a pair
//! record a view of each person they show, as the overview does for its
//! oldest pairs.
//!
//! Every name, date and identifier is synthetic.

use ferropix_operator_api::candidate::{Candidate, Candidates, Decided, Status};
use ferropix_operator_api::configuration::Origin;
use ferropix_operator_api::matching::Matching;
use ferropix_operator_api::overview::Overview;
use ferropix_testkit::containers::e2e_enabled;
use ferropix_testkit::synthetic::{HOSPITAL_DOMAIN, LABORATORY_DOMAIN, PRACTICE_DOMAIN};
use fhir_types::codec::Value as Document;
use http::{Method, StatusCode, header};

use super::merges::{overtaken, revising};
use super::operator::{STEWARD, document, get, post, viewers};
use super::pixm::{Answer, Harness, synthetic_seeds};

/// The `Patient` body of `value` in `system` with the given demographics,
/// at a postal code of its birth date's day, so two pairs never share a
/// blocking key.
pub(super) fn patient(
    system: &str,
    value: &str,
    family: &str,
    given: &str,
    birth: &str,
) -> Document {
    let day = birth.rsplit('-').next().unwrap_or("00");
    serde_json::from_str(&format!(
        r#"{{"resourceType":"Patient","identifier":[{{"system":"{system}","value":"{value}"}}],"name":[{{"family":"{family}","given":["{given}"]}}],"gender":"female","birthDate":"{birth}","address":[{{"postalCode":"99{day}ZZ"}}]}}"#
    ))
    .expect("a patient")
}

/// Feeds `body` as `value` in `system` and asserts it was taken.
pub(super) async fn fed(harness: &Harness, system: &str, value: &str, body: &Document) {
    let answer = harness.feed(system, value, body).await;
    assert!(
        answer.status == StatusCode::CREATED || answer.status == StatusCode::OK,
        "{}",
        answer.body
    );
}

/// Feeds one pair, the hospital's `H-{n}` and the laboratory's `L-{n}`,
/// alike enough to be a candidate.
pub(super) async fn pair(harness: &Harness, n: usize, family: &str) {
    let birth = format!("1971-03-{:02}", n + 1);
    fed(
        harness,
        HOSPITAL_DOMAIN,
        &format!("H-{n}"),
        &patient(HOSPITAL_DOMAIN, &format!("H-{n}"), family, "Ada", &birth),
    )
    .await;
    fed(
        harness,
        LABORATORY_DOMAIN,
        &format!("L-{n}"),
        &patient(LABORATORY_DOMAIN, &format!("L-{n}"), family, "Ada", &birth),
    )
    .await;
}

/// Reads the queue at `query`.
pub(super) async fn queue(harness: &Harness, query: &str) -> Candidates {
    document(
        &get(harness, &format!("/operator/candidates{query}")).await,
        "the queue",
    )
}

/// Reads the candidate `id`.
pub(super) async fn candidate(harness: &Harness, id: &str) -> Candidate {
    document(
        &get(harness, &format!("/operator/candidates/{id}")).await,
        "the candidate",
    )
}

/// Posts the decision `body` on the candidate `id`.
pub(super) async fn decide(harness: &Harness, id: &str, body: &str) -> Answer {
    post(harness, &format!("/operator/candidates/{id}/decide"), body).await
}

/// The decision body of `verdict` on the versions of `read`, with `extra`
/// members.
pub(super) fn body(verdict: &str, read: &Candidate, extra: &str) -> String {
    format!(
        r#"{{"verdict":"{verdict}","a_version":{},"b_version":{},"reason":"synthetic review"{extra}}}"#,
        read.a.version, read.b.version
    )
}

/// Counts the rows of `statement`.
async fn count(harness: &Harness, statement: &str) -> i64 {
    sqlx::query_scalar(sqlx::AssertSqlSafe(statement.to_owned()))
        .fetch_one(harness.store.pool())
        .await
        .expect("the count reads")
}

#[tokio::test]
async fn a_link_merges_the_two_persons_with_one_action_and_one_record() {
    if !e2e_enabled() {
        return;
    }
    let harness = Harness::start(synthetic_seeds()).await;
    pair(&harness, 1, "Vosterdijk").await;
    let listed = queue(&harness, "").await;
    assert_eq!(1, listed.total, "one candidate");
    let id = listed.rows[0].id.clone();
    let read = candidate(&harness, &id).await;
    assert!(read.merges, "the two records sit in two persons");
    assert_eq!(Status::Open, read.status);
    assert!(!read.evidence.fields.is_empty(), "the evidence is drawn");
    let before = harness.records().await;
    let decided: Decided = document(
        &decide(&harness, &id, &body("link", &read, "")).await,
        "link",
    );
    assert_eq!(Status::Linked, decided.status);
    assert!(decided.merge.is_some(), "the persons merged");
    super::assert_blocks_mirror(harness.store.pool(), "a steward's link").await;
    assert_eq!(before + 1, harness.records().await, "one BALP record");
    let answered = harness
        .pix_get(HOSPITAL_DOMAIN, "H-1", &[LABORATORY_DOMAIN])
        .await;
    assert!(
        answered
            .identifiers()
            .contains(&format!("{LABORATORY_DOMAIN}|L-1")),
        "the PIX query answers the laboratory's identifier: {}",
        answered.body
    );
    assert_eq!(
        1,
        count(
            &harness,
            &format!(
                "SELECT count(*) FROM pix.steward_action WHERE kind = 'link' AND candidate_id = '{id}' AND reason = 'synthetic review'"
            )
        )
        .await
    );
    assert_eq!(0, queue(&harness, "").await.total, "the queue is empty");
    let again = decide(&harness, &id, &body("link", &read, "")).await;
    assert_eq!(
        StatusCode::CONFLICT,
        again.status,
        "a decided candidate is stale"
    );
}

#[tokio::test]
async fn of_two_concurrent_decisions_one_commits_and_the_other_is_409() {
    if !e2e_enabled() {
        return;
    }
    let harness = Harness::start(synthetic_seeds()).await;
    pair(&harness, 2, "Hollemink").await;
    let id = queue(&harness, "").await.rows[0].id.clone();
    let read = candidate(&harness, &id).await;
    let (link, apart) = (body("link", &read, ""), body("not-a-match", &read, ""));
    let (first, second) = tokio::join!(decide(&harness, &id, &link), decide(&harness, &id, &apart));
    let mut statuses = [first.status, second.status];
    statuses.sort();
    assert_eq!([StatusCode::OK, StatusCode::CONFLICT], statuses);
}

#[tokio::test]
async fn a_feed_between_the_read_and_the_decision_makes_it_409() {
    if !e2e_enabled() {
        return;
    }
    let harness = Harness::start(synthetic_seeds()).await;
    pair(&harness, 3, "Terwolde").await;
    let id = queue(&harness, "").await.rows[0].id.clone();
    let read = candidate(&harness, &id).await;
    fed(
        &harness,
        HOSPITAL_DOMAIN,
        "H-3",
        &patient(HOSPITAL_DOMAIN, "H-3", "Terwolde", "Adah", "1971-03-04"),
    )
    .await;
    let answer = decide(&harness, &id, &body("link", &read, "")).await;
    assert_eq!(StatusCode::CONFLICT, answer.status, "{}", answer.body);
    assert!(answer.body.contains("reload"), "{}", answer.body);
}

#[tokio::test]
async fn a_not_a_match_stays_out_of_the_queue_until_a_record_s_demographics_change() {
    if !e2e_enabled() {
        return;
    }
    let harness = Harness::start(synthetic_seeds()).await;
    pair(&harness, 4, "Brakelinga").await;
    let id = queue(&harness, "").await.rows[0].id.clone();
    let read = candidate(&harness, &id).await;
    let decided: Decided = document(
        &decide(&harness, &id, &body("not-a-match", &read, "")).await,
        "not a match",
    );
    assert_eq!(Status::NotAMatch, decided.status);
    let carrying: Document = serde_json::from_str(&format!(
        r#"{{"resourceType":"Patient","identifier":[{{"system":"{LABORATORY_DOMAIN}","value":"L-4"}},{{"system":"{PRACTICE_DOMAIN}","value":"P-4"}}],"name":[{{"family":"Brakelinga","given":["Ada"]}}],"gender":"female","birthDate":"1971-03-05","address":[{{"postalCode":"9905ZZ"}}]}}"#
    ))
    .expect("a patient");
    fed(&harness, LABORATORY_DOMAIN, "L-4", &carrying).await;
    assert_eq!(
        0,
        queue(&harness, "").await.total,
        "a feed that changes no demographics leaves the decision standing"
    );
    fed(
        &harness,
        LABORATORY_DOMAIN,
        "L-4",
        &patient(
            LABORATORY_DOMAIN,
            "L-4",
            "Brakelinga",
            "Adaline",
            "1971-03-08",
        ),
    )
    .await;
    assert_eq!(
        1,
        queue(&harness, "").await.total,
        "a change of the demographics queues the pair again"
    );
}

/// The steward actions of `kind` that name the candidate `id`.
async fn actions(harness: &Harness, kind: &str, id: &str) -> i64 {
    count(
        harness,
        &format!(
            "SELECT count(*) FROM pix.steward_action WHERE kind = '{kind}' AND candidate_id = '{id}'"
        ),
    )
    .await
}

/// The steward actions of `kind`.
async fn all_actions(harness: &Harness, kind: &str) -> i64 {
    count(
        harness,
        &format!("SELECT count(*) FROM pix.steward_action WHERE kind = '{kind}'"),
    )
    .await
}

#[tokio::test]
async fn a_revision_with_the_same_scored_fields_leaves_its_open_candidate_as_it_is() {
    if !e2e_enabled() {
        return;
    }
    let harness = Harness::start(synthetic_seeds()).await;
    pair(&harness, 7, "Ommerdinga").await;
    let id = queue(&harness, "").await.rows[0].id.clone();
    let read = candidate(&harness, &id).await;
    let recorded = actions(&harness, "candidate", &id).await;
    let feeds = all_actions(&harness, "feed").await;
    fed(
        &harness,
        LABORATORY_DOMAIN,
        "L-7",
        &patient(LABORATORY_DOMAIN, "L-7", "Ommerdinga", "Ada", "1971-03-08"),
    )
    .await;
    let again = candidate(&harness, &id).await;
    assert_eq!(
        (read.a.version, read.b.version),
        (again.a.version, again.b.version),
        "the candidate keeps the versions it was scored on"
    );
    assert_eq!(Status::Open, again.status);
    assert!(
        (read.score - again.score).abs() < f64::EPSILON,
        "the same score"
    );
    assert_eq!(
        recorded,
        actions(&harness, "candidate", &id).await,
        "no steward action records the same evaluation again"
    );
    assert_eq!(
        feeds + 1,
        all_actions(&harness, "feed").await,
        "the feed is recorded"
    );
    assert_eq!(1, queue(&harness, "").await.total, "one candidate");
    let answer = decide(&harness, &id, &body("link", &read, "")).await;
    assert_eq!(
        StatusCode::OK,
        answer.status,
        "a decision on the scored versions stands: {}",
        answer.body
    );
}

#[tokio::test]
async fn a_revision_that_changes_a_scored_field_rescores_and_records_its_candidate() {
    if !e2e_enabled() {
        return;
    }
    let harness = Harness::start(synthetic_seeds()).await;
    pair(&harness, 8, "Wildervanck").await;
    let id = queue(&harness, "").await.rows[0].id.clone();
    let read = candidate(&harness, &id).await;
    let recorded = actions(&harness, "candidate", &id).await;
    fed(
        &harness,
        LABORATORY_DOMAIN,
        "L-8",
        &patient(
            LABORATORY_DOMAIN,
            "L-8",
            "Wildervanck",
            "Adah",
            "1971-03-09",
        ),
    )
    .await;
    let again = candidate(&harness, &id).await;
    assert_eq!(
        read.a.version.max(read.b.version) + 1,
        again.a.version.max(again.b.version),
        "the candidate names the new version"
    );
    assert_eq!(
        recorded + 1,
        actions(&harness, "candidate", &id).await,
        "the new evaluation is recorded"
    );
    assert_ne!(
        read.evidence, again.evidence,
        "the evidence compares the new given name"
    );
}

#[tokio::test]
async fn a_deferral_leaves_the_queue_until_its_day_and_a_malformed_decision_is_400() {
    if !e2e_enabled() {
        return;
    }
    let harness = Harness::start(synthetic_seeds()).await;
    pair(&harness, 5, "Oldenzijl").await;
    let id = queue(&harness, "").await.rows[0].id.clone();
    let read = candidate(&harness, &id).await;
    for (verdict, extra) in [
        ("defer", ""),
        ("defer", r#","until":"2001-01-01""#),
        ("link", r#","until":"2999-01-01""#),
    ] {
        let refused = decide(&harness, &id, &body(verdict, &read, extra)).await;
        assert_eq!(StatusCode::BAD_REQUEST, refused.status, "{verdict}{extra}");
    }
    let blank = decide(
        &harness,
        &id,
        &format!(
            r#"{{"verdict":"link","a_version":{},"b_version":{},"reason":"  "}}"#,
            read.a.version, read.b.version
        ),
    )
    .await;
    assert_eq!(StatusCode::BAD_REQUEST, blank.status, "a blank reason");
    let deferred: Decided = document(
        &decide(
            &harness,
            &id,
            &body("defer", &read, r#","until":"2999-01-01""#),
        )
        .await,
        "defer",
    );
    assert_eq!(Status::Deferred, deferred.status);
    assert_eq!(0, queue(&harness, "").await.total, "out of the queue");
    assert_eq!(
        1,
        queue(&harness, "?deferred=true").await.total,
        "listed as deferred"
    );
    sqlx::query(
        "UPDATE pix.candidate SET deferred_until = now() - interval '1 day' WHERE id = $1::uuid",
    )
    .bind(&id)
    .execute(harness.store.pool())
    .await
    .expect("the day comes");
    let back = queue(&harness, "").await;
    assert_eq!(1, back.total, "back on its day");
    assert_eq!(Status::Deferred, back.rows[0].status);
    let decided: Decided = document(
        &decide(&harness, &id, &body("not-a-match", &read, "")).await,
        "a deferred candidate is decided",
    );
    assert_eq!(Status::NotAMatch, decided.status);
}

#[tokio::test]
async fn the_queue_lists_by_grade_score_and_age_under_its_filters() {
    if !e2e_enabled() {
        return;
    }
    let harness = Harness::start(synthetic_seeds()).await;
    for (n, family) in [(6, "Zandvoorde"), (7, "Kerkhoving"), (8, "Middelbeek")] {
        pair(&harness, n, family).await;
    }
    let listed = queue(&harness, "").await;
    assert_eq!(3, listed.total);
    let ids: Vec<String> = listed.rows.iter().map(|row| row.id.clone()).collect();
    for (id, grade, score) in [
        (&ids[0], "possible", 0.65),
        (&ids[1], "certain", 0.99),
        (&ids[2], "probable", 0.85),
    ] {
        sqlx::query("UPDATE pix.candidate SET grade = $2, score = $3 WHERE id = $1::uuid")
            .bind(id)
            .bind(grade)
            .bind(score)
            .execute(harness.store.pool())
            .await
            .expect("the grade is set");
    }
    let ordered: Vec<String> = queue(&harness, "")
        .await
        .rows
        .iter()
        .map(|row| row.id.clone())
        .collect();
    assert_eq!(
        vec![ids[1].clone(), ids[2].clone(), ids[0].clone()],
        ordered,
        "certain, probable, possible"
    );
    let probable = queue(&harness, "?grade=probable").await;
    assert_eq!(vec![ids[2].clone()], vec![probable.rows[0].id.clone()]);
    assert_eq!(1, probable.total);
    let encoded: String =
        url::form_urlencoded::byte_serialize(LABORATORY_DOMAIN.as_bytes()).collect();
    assert_eq!(
        3,
        queue(&harness, &format!("?domain={encoded}")).await.total
    );
    let practice: String =
        url::form_urlencoded::byte_serialize(PRACTICE_DOMAIN.as_bytes()).collect();
    assert_eq!(
        0,
        queue(&harness, &format!("?domain={practice}")).await.total
    );
    assert_eq!(0, queue(&harness, "?older_than_days=1").await.total);
    sqlx::query(
        "UPDATE pix.candidate SET created_at = now() - interval '2 days' WHERE id = $1::uuid",
    )
    .bind(&ids[0])
    .execute(harness.store.pool())
    .await
    .expect("the candidate ages");
    assert_eq!(1, queue(&harness, "?older_than_days=1").await.total);
    let first = queue(&harness, "?limit=2").await;
    assert_eq!((3, 2, Some(2)), (first.total, first.rows.len(), first.next));
    let last = queue(&harness, "?limit=2&offset=2").await;
    assert_eq!((3, 1, None), (last.total, last.rows.len(), last.next));
    let refused = get(&harness, "/operator/candidates?colour=red").await;
    assert_eq!(StatusCode::BAD_REQUEST, refused.status);
    let read = candidate(&harness, &ordered[1]).await;
    assert_eq!(Some(ordered[0].clone()), read.previous);
    assert_eq!(Some(ordered[2].clone()), read.next);
    let unknown = get(
        &harness,
        "/operator/candidates/0192a1b2-c3d4-7e5f-8a9b-0c1d2e3f4a5b",
    )
    .await;
    assert_eq!(StatusCode::NOT_FOUND, unknown.status);
}

#[tokio::test]
async fn a_queue_read_records_a_view_of_each_person_it_shows_and_an_empty_page_none() {
    if !e2e_enabled() {
        return;
    }
    let harness = Harness::start(synthetic_seeds()).await;
    for (n, family) in [(10, "Oosterwolde"), (11, "Haarbrinke")] {
        pair(&harness, n, family).await;
    }
    let listed = queue(&harness, "").await;
    assert_eq!(2, listed.total);
    let shown: Vec<String> = sqlx::query_scalar(
        "SELECT DISTINCT l.person_id::text
         FROM pix.candidate c
         JOIN pix.link l ON l.record_id IN (c.record_a, c.record_b) AND upper_inf(l.valid)
         ORDER BY 1",
    )
    .fetch_all(harness.store.pool())
    .await
    .expect("the persons shown read");
    assert_eq!(
        4,
        shown.len(),
        "each record of the two pairs sits in its own person"
    );
    let viewed: Vec<(String, String)> = sqlx::query_as(
        "SELECT person_id::text, actor FROM pix.steward_action
         WHERE kind = 'view' ORDER BY person_id",
    )
    .fetch_all(harness.store.pool())
    .await
    .expect("the views read");
    assert_eq!(
        shown,
        viewed
            .iter()
            .map(|(person, _actor)| person.clone())
            .collect::<Vec<_>>(),
        "one view per person the page shows"
    );
    assert!(
        viewed.iter().all(|(_person, actor)| actor == STEWARD),
        "the steward is the actor of every view"
    );
    let before = harness.records().await;
    let empty = queue(&harness, "?older_than_days=1").await;
    assert!(empty.rows.is_empty(), "no candidate is a day old");
    assert_eq!(
        4,
        all_actions(&harness, "view").await,
        "a page that shows no one records no view"
    );
    assert_eq!(
        before + 1,
        harness.records().await,
        "one BALP Query with no patient"
    );
}

#[tokio::test]
async fn the_overview_names_its_oldest_pairs_and_records_each_person_they_show() {
    if !e2e_enabled() {
        return;
    }
    let harness = Harness::start(synthetic_seeds()).await;
    for (n, family) in [(13, "Zuidhorn"), (14, "Noordlaren")] {
        pair(&harness, n, family).await;
    }
    let before = harness.records().await;
    let overview: Overview = document(&get(&harness, "/operator/overview").await, "the overview");
    let shown: Vec<(&str, &str, Option<&str>, Option<&str>)> = overview
        .oldest
        .iter()
        .map(|row| {
            (
                row.a.domain.system.as_str(),
                row.b.domain.system.as_str(),
                row.a.summary.birth_date.as_deref(),
                row.b.summary.gender.as_deref(),
            )
        })
        .collect();
    assert_eq!(
        vec![
            (
                HOSPITAL_DOMAIN,
                LABORATORY_DOMAIN,
                Some("1971-03-14"),
                Some("female")
            ),
            (
                HOSPITAL_DOMAIN,
                LABORATORY_DOMAIN,
                Some("1971-03-15"),
                Some("female")
            ),
        ],
        shown,
        "the oldest pairs first, each with its sources and its persons"
    );
    assert!(
        overview
            .oldest
            .iter()
            .all(|row| row.a.summary.name.is_some() && row.b.summary.name.is_some()),
        "each side names its person"
    );
    assert_eq!(
        4,
        all_actions(&harness, "view").await,
        "one view per person the two pairs show"
    );
    assert_eq!(
        before + 4,
        harness.records().await,
        "one BALP Patient Query record per person shown"
    );
}

#[tokio::test]
async fn a_pair_read_records_a_view_of_each_of_its_two_persons() {
    if !e2e_enabled() {
        return;
    }
    let harness = Harness::start(synthetic_seeds()).await;
    pair(&harness, 12, "Westerbroek").await;
    let id = queue(&harness, "").await.rows[0].id.clone();
    let before = all_actions(&harness, "view").await;
    let read = candidate(&harness, &id).await;
    assert_ne!(
        read.a.person, read.b.person,
        "the records sit in two persons"
    );
    assert_eq!(
        before + 2,
        all_actions(&harness, "view").await,
        "one view per person the pair shows"
    );
    for person in [&read.a.person, &read.b.person] {
        assert_eq!(
            Some(STEWARD),
            viewers(&harness, person).await.last().map(String::as_str),
            "the steward viewed the person"
        );
    }
    let unknown = get(
        &harness,
        "/operator/candidates/0192a1b2-c3d4-7e5f-8a9b-0c1d2e3f4a5b",
    )
    .await;
    assert_eq!(StatusCode::NOT_FOUND, unknown.status);
    assert_eq!(
        before + 2,
        all_actions(&harness, "view").await,
        "an unknown candidate records no view"
    );
}

#[tokio::test]
async fn a_pair_names_the_other_pairs_of_its_records_and_what_a_link_moves() {
    if !e2e_enabled() {
        return;
    }
    let harness = Harness::start(synthetic_seeds()).await;
    pair(&harness, 14, "Hazelaar").await;
    fed(
        &harness,
        PRACTICE_DOMAIN,
        "P-14",
        &patient(PRACTICE_DOMAIN, "P-14", "Hazelaar", "Ada", "1971-03-15"),
    )
    .await;
    let rows = queue(&harness, "").await.rows;
    assert!(rows.len() >= 2, "the hospital record pairs twice");
    assert_eq!(Some("female"), rows[0].a.summary.gender.as_deref());
    let read = candidate(&harness, &rows[0].id).await;
    assert!(
        !read.others.is_empty(),
        "the other pair of a shared record is named"
    );
    let other = &read.others[0];
    assert_ne!(read.id, other.id);
    assert_ne!(
        read.a.person, other.person,
        "its other record is a third person"
    );
    assert_ne!(
        read.b.person, other.person,
        "its other record is a third person"
    );
    assert_eq!(Some("Ada Hazelaar"), other.summary.name.as_deref());
    let older = read.a.person.clone().min(read.b.person.clone());
    assert_eq!(
        older, read.link.survivor,
        "the older person survives a link"
    );
    assert_eq!(1, read.link.moves.len(), "the newer person's record moves");
    assert!(read.link.shared.is_empty(), "no domain holds both persons");
    assert_eq!(1, read.a.records);
}

#[tokio::test]
async fn the_matching_document_names_the_thresholds_keys_and_every_field_and_is_never_cached() {
    if !e2e_enabled() {
        return;
    }
    let harness = Harness::start(synthetic_seeds()).await;
    pair(&harness, 1, "Vosterdijk").await;
    let listed = queue(&harness, "").await;
    assert_eq!(1, listed.total, "one candidate");
    let found = candidate(&harness, &listed.rows[0].id)
        .await
        .evidence
        .blocking_key
        .expect("the pair came from a blocking key");
    for token in [harness.steward(), harness.admin()] {
        let answer = harness
            .send(Method::GET, "/operator/matching", Some(&token), &[], None)
            .await;
        assert_eq!(
            Some("no-store"),
            answer
                .headers
                .get(header::CACHE_CONTROL)
                .and_then(|value| value.to_str().ok())
        );
        let read: Matching = document(&answer, "the matching document");
        assert!((read.link_at - harness.matching.link_at).abs() < f64::EPSILON);
        assert_eq!(
            harness.matching.blocking_keys.len(),
            read.blocking_keys.len()
        );
        assert_eq!(10, read.fields.len());
        assert!(
            read.fields
                .iter()
                .all(|field| field.origin == Origin::Default)
        );
        for key in &read.blocking_keys {
            let expected = u64::from(key.key == found);
            assert_eq!(expected, key.pairs, "{}", key.key);
        }
    }
}

#[tokio::test]
async fn a_revision_that_commits_while_the_link_is_decided_makes_it_409() {
    if !e2e_enabled() {
        return;
    }
    let harness = Harness::start(synthetic_seeds()).await;
    pair(&harness, 6, "Ypelaar").await;
    let id = queue(&harness, "").await.rows[0].id.clone();
    let read = candidate(&harness, &id).await;
    let person: String = sqlx::query_scalar(
        "SELECT person_id::text FROM pix.link WHERE upper_inf(valid) ORDER BY id LIMIT 1",
    )
    .fetch_one(harness.store.pool())
    .await
    .expect("a person is linked");
    let revision = revising(&harness, &person).await;
    let link = body("link", &read, "");
    let refused = overtaken(&harness, revision, decide(&harness, &id, &link)).await;
    assert_eq!(StatusCode::CONFLICT, refused.status, "{}", refused.body);
}
