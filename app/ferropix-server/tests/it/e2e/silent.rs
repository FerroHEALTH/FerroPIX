// SPDX-FileCopyrightText: Cadasto B.V.
// SPDX-License-Identifier: BUSL-1.1

//! Two children of one birth of whom no record says so (#1370), behind `FERROPIX_E2E`:
//! two newborns without a name of their own, and a young child with two numbers of one
//! hospital, wait for a steward; a patient with a name, an adult registered twice and a
//! record that carries the hospital's own number become one as before. Every name, date
//! and identifier is synthetic.
#![expect(
    clippy::disallowed_types,
    reason = "the test seam: the bodies and answers are JSON values"
)]

use ferropix_server::store::unconfirmed::{Reason, unconfirmed};
use ferropix_testkit::containers::e2e_enabled;
use ferropix_testkit::synthetic::{HOSPITAL_DOMAIN, LABORATORY_DOMAIN, PRACTICE_DOMAIN};
use http::StatusCode;
use serde_json::{Value, json};

use super::decisions::{body, candidate, decide, queue};
use super::match_identifiers::{graded, grades, matched};
use super::pixm::{Harness, synthetic_seeds};
use super::undone::owner;
use super::unread::{child, fed, joined, yesterday};
use super::{BSN_SYSTEM, bsn};

/// The date `days` days ago, as FHIR writes one.
pub(super) fn ago(days: i64) -> String {
    let today = jiff::tz::Offset::UTC.to_datetime(jiff::Timestamp::now());
    let then = today
        .date()
        .checked_sub(jiff::Span::new().days(days))
        .expect("a day before");
    then.to_string()
}

/// `said` of a patient born `born`, called `given`.
pub(super) fn of(born: &str, given: &[&str], mut said: Value) -> Value {
    said["birthDate"] = json!(born);
    said["name"] = json!([{"family": "Wolderink", "given": given}]);
    said
}

/// Feeds the hospital's H-1 with `first` and the laboratory's L-1 with `second`, who share
/// one number, and asserts that they stay two and wait with the conflict `unnamed`.
async fn wait_unnamed(first: &Value, second: &Value) {
    let harness = Harness::start(synthetic_seeds()).await;
    fed(&harness, HOSPITAL_DOMAIN, "H-1", first).await;
    fed(&harness, LABORATORY_DOMAIN, "L-1", second).await;
    assert!(!joined(&harness).await, "{first} beside {second}");
    waiting(&harness, "unnamed", 1).await;
}

/// Asserts that `pairs` pairs wait, each with `conflict` alone.
pub(super) async fn waiting(harness: &Harness, conflict: &str, pairs: u64) {
    let queued = queue(harness, "").await;
    assert_eq!(pairs, queued.total, "the pairs wait for a person");
    for row in &queued.rows {
        let read = candidate(harness, &row.id).await;
        assert_eq!(vec![conflict], read.evidence.conflicts);
    }
}

/// Asserts that the hospital's H-1 with `first` and the laboratory's L-1 with `second`, who
/// share one number, are one patient.
async fn are_one(first: &Value, second: &Value) {
    let harness = Harness::start(synthetic_seeds()).await;
    fed(&harness, HOSPITAL_DOMAIN, "H-1", first).await;
    fed(&harness, LABORATORY_DOMAIN, "L-1", second).await;
    assert!(joined(&harness).await, "{first} beside {second}");
}

#[tokio::test]
async fn two_newborns_of_whom_nobody_says_a_word_of_the_birth_wait() {
    if !e2e_enabled() {
        return;
    }
    wait_unnamed(&json!({}), &json!({})).await;
}

#[tokio::test]
async fn two_newborns_of_whom_both_say_no_multiple_birth_by_default_wait() {
    if !e2e_enabled() {
        return;
    }
    let single = json!({"multipleBirthBoolean": false});
    wait_unnamed(&single, &single).await;
}

#[tokio::test]
async fn a_first_child_and_one_said_to_be_of_no_multiple_birth_wait() {
    if !e2e_enabled() {
        return;
    }
    let first = json!({"multipleBirthInteger": 1});
    wait_unnamed(&first, &json!({"multipleBirthBoolean": false})).await;
}

#[tokio::test]
async fn two_newborns_told_apart_by_a_second_given_name_alone_wait() {
    if !e2e_enabled() {
        return;
    }
    let called = |letter: &str| of(&yesterday(), &["Baby", letter], json!({}));
    wait_unnamed(&called("A"), &called("B")).await;
}

#[tokio::test]
async fn a_newborn_whose_older_name_is_the_stand_in_of_the_other_waits() {
    if !e2e_enabled() {
        return;
    }
    let renamed = |given: &str| {
        json!({"name": [
            {"use": "official", "family": "Wolderink", "given": [given]},
            {"use": "old", "family": "Wolderink", "given": ["Baby"]}
        ]})
    };
    wait_unnamed(&renamed("Ada"), &json!({})).await;
    wait_unnamed(&renamed("Ada"), &renamed("Eva")).await;
}

#[tokio::test]
async fn two_newborns_of_one_order_or_one_number_of_the_hospital_are_one() {
    if !e2e_enabled() {
        return;
    }
    let second = json!({"multipleBirthInteger": 2});
    are_one(&second, &second).await;
    are_one(&json!({}), &carrying("H-1")).await;
}

/// The laboratory's record of a newborn that carries the hospital's number `value`.
pub(super) fn carrying(value: &str) -> Value {
    json!({"identifier": [
        {"system": LABORATORY_DOMAIN, "value": "L-1"},
        {"system": BSN_SYSTEM, "value": bsn(0).expose()},
        {"system": HOSPITAL_DOMAIN, "value": value}
    ]})
}

#[tokio::test]
async fn a_patient_with_a_name_in_two_hospitals_is_one() {
    if !e2e_enabled() {
        return;
    }
    for born in [String::from("1961-04-12"), ago(6 * 366), ago(400)] {
        let ada = of(&born, &["Ada"], json!({}));
        are_one(&ada, &ada).await;
        let more = of(&born, &["Ada", "Maria"], json!({}));
        are_one(&ada, &more).await;
    }
}

#[tokio::test]
async fn a_newborn_registered_again_under_its_own_name_is_one() {
    if !e2e_enabled() {
        return;
    }
    let harness = Harness::start(synthetic_seeds()).await;
    let born = ago(200);
    let baby = of(&born, &["Baby"], json!({}));
    fed(&harness, HOSPITAL_DOMAIN, "H-1", &baby).await;
    sqlx::query("UPDATE pix.source_record SET created_at = created_at - interval '199 days'")
        .execute(harness.store.pool())
        .await
        .expect("the record began at the birth");
    let ada = of(&born, &["Ada"], json!({}));
    fed(&harness, HOSPITAL_DOMAIN, "H-1", &ada).await;
    fed(&harness, LABORATORY_DOMAIN, "L-1", &ada).await;
    assert!(joined(&harness).await);
}

#[tokio::test]
async fn a_mother_and_her_newborn_under_one_number_stay_two() {
    if !e2e_enabled() {
        return;
    }
    let harness = Harness::start(synthetic_seeds()).await;
    let mother = of("1994-02-03", &["Baby"], json!({}));
    fed(&harness, HOSPITAL_DOMAIN, "H-1", &mother).await;
    fed(&harness, LABORATORY_DOMAIN, "L-1", &json!({})).await;
    assert!(!joined(&harness).await);
}

/// The person of `value` of the hospital, as ITI-83 names it.
async fn of_hospital(harness: &Harness, value: &str) -> Vec<String> {
    owner(harness, HOSPITAL_DOMAIN, value).await
}

#[tokio::test]
async fn a_young_child_with_two_numbers_of_one_hospital_waits_whenever_it_was_loaded() {
    if !e2e_enabled() {
        return;
    }
    for days in [400, 4 * 365] {
        let harness = Harness::start(synthetic_seeds()).await;
        let baby = of(&ago(days), &["Baby girl"], json!({}));
        fed(&harness, HOSPITAL_DOMAIN, "H-1", &baby).await;
        fed(&harness, HOSPITAL_DOMAIN, "H-2", &baby).await;
        assert_ne!(
            of_hospital(&harness, "H-1").await,
            of_hospital(&harness, "H-2").await,
            "{days} days old"
        );
        waiting(&harness, "two_numbers", 1).await;
    }
}

#[tokio::test]
async fn a_patient_registered_twice_in_one_hospital_is_one_from_the_fifth_birthday() {
    if !e2e_enabled() {
        return;
    }
    for born in [String::from("1961-04-12"), ago(6 * 366)] {
        let harness = Harness::start(synthetic_seeds()).await;
        let ada = of(&born, &["Ada"], json!({}));
        fed(&harness, HOSPITAL_DOMAIN, "H-1", &ada).await;
        fed(&harness, HOSPITAL_DOMAIN, "H-2", &ada).await;
        assert_eq!(
            of_hospital(&harness, "H-1").await,
            of_hospital(&harness, "H-2").await,
            "born {born}"
        );
    }
}

#[tokio::test]
async fn a_third_record_does_not_join_two_numbers_of_one_hospital_through_itself() {
    if !e2e_enabled() {
        return;
    }
    let harness = Harness::start(synthetic_seeds()).await;
    let baby = |said| of(&ago(400), &["Baby girl"], said);
    for value in ["H-1", "H-2"] {
        fed(&harness, HOSPITAL_DOMAIN, value, &baby(json!({}))).await;
    }
    fed(&harness, PRACTICE_DOMAIN, "P-1", &baby(json!({}))).await;
    let practice = owner(&harness, PRACTICE_DOMAIN, "P-1").await;
    let (one, two) = (
        of_hospital(&harness, "H-1").await,
        of_hospital(&harness, "H-2").await,
    );
    assert!(
        one != two && practice != one && practice != two,
        "it fits both and joins neither: {one:?} {two:?} {practice:?}"
    );
    waiting(&harness, "two_numbers", 3).await;
    fed(&harness, LABORATORY_DOMAIN, "L-1", &baby(carrying("H-2"))).await;
    let laboratory = owner(&harness, LABORATORY_DOMAIN, "L-1").await;
    assert_eq!(two, laboratory, "it carries the number of the second");
    assert_eq!(one, of_hospital(&harness, "H-1").await);
    assert_eq!(practice, owner(&harness, PRACTICE_DOMAIN, "P-1").await);
}

#[tokio::test]
async fn a_score_does_not_choose_between_two_numbers_of_one_hospital() {
    if !e2e_enabled() {
        return;
    }
    let harness = Harness::start_with(synthetic_seeds(), |settings| {
        settings.matching.auto_link = true;
    })
    .await;
    let baby = |system: &str, value: &str| {
        of(
            &ago(400),
            &["Baby girl"],
            json!({
                "identifier": [{"system": system, "value": value}],
                "gender": "female",
                "address": [{"line": ["Kade 1"], "city": "Voorbeeld", "postalCode": "1234 AB"}]
            }),
        )
    };
    let records = [
        (HOSPITAL_DOMAIN, "H-1"),
        (HOSPITAL_DOMAIN, "H-2"),
        (PRACTICE_DOMAIN, "P-1"),
    ];
    let mut persons = Vec::new();
    for (system, value) in records {
        fed(&harness, system, value, &baby(system, value)).await;
    }
    for (system, value) in records {
        persons.push(owner(&harness, system, value).await);
    }
    persons.sort();
    persons.dedup();
    assert_eq!(3, persons.len(), "{persons:?}");
}

#[tokio::test]
async fn a_match_on_a_child_no_name_or_number_tells_is_not_certain() {
    if !e2e_enabled() {
        return;
    }
    let harness = Harness::start(synthetic_seeds()).await;
    fed(&harness, HOSPITAL_DOMAIN, "H-1", &json!({})).await;
    let found = graded(&matched(&harness, &child(None, &json!({})), false).await);
    assert_eq!(vec!["probable"], grades(&found), "two newborns");
    let harness = Harness::start(synthetic_seeds()).await;
    let ada = of(&ago(400), &["Ada"], json!({}));
    fed(&harness, HOSPITAL_DOMAIN, "H-1", &ada).await;
    for (value, grade) in [(None, "certain"), (Some("H-2"), "probable")] {
        let own = value.map(|value| (HOSPITAL_DOMAIN, value));
        let found = graded(&matched(&harness, &child(own, &ada), false).await);
        assert_eq!(vec![grade], grades(&found), "{value:?}");
    }
}

/// What the record `own` of the hospital states of a child of 400 days that is called
/// `Baby girl`: its number, the hospital's numbers `others` and one national number.
fn of_ward(own: &str, others: &[&str]) -> Value {
    let hospital = std::iter::once(&own).chain(others);
    let numbers: Vec<Value> = hospital
        .map(|value| json!({"system": HOSPITAL_DOMAIN, "value": value}))
        .chain([json!({"system": BSN_SYSTEM, "value": bsn(0).expose()})])
        .collect();
    of(&ago(400), &["Baby girl"], json!({"identifier": numbers}))
}

#[tokio::test]
async fn two_children_with_the_number_of_their_mother_beside_their_own_stay_two() {
    if !e2e_enabled() {
        return;
    }
    let harness = Harness::start(synthetic_seeds()).await;
    for value in ["H-1", "H-2"] {
        fed(&harness, HOSPITAL_DOMAIN, value, &of_ward(value, &["H-9"])).await;
    }
    let (one, two) = (
        of_hospital(&harness, "H-1").await,
        of_hospital(&harness, "H-2").await,
    );
    assert_ne!(one, two, "the number of the mother is no number of a child");
    waiting(&harness, "two_numbers", 1).await;
}

#[tokio::test]
async fn a_record_with_the_number_of_the_mother_joins_neither_of_her_children() {
    if !e2e_enabled() {
        return;
    }
    let harness = Harness::start(synthetic_seeds()).await;
    for value in ["H-1", "H-2"] {
        fed(&harness, HOSPITAL_DOMAIN, value, &of_ward(value, &["H-9"])).await;
    }
    let baby = of(&ago(400), &["Baby girl"], carrying("H-9"));
    fed(&harness, LABORATORY_DOMAIN, "L-1", &baby).await;
    let laboratory = owner(&harness, LABORATORY_DOMAIN, "L-1").await;
    for value in ["H-1", "H-2"] {
        assert_ne!(laboratory, of_hospital(&harness, value).await, "{value}");
    }
}

#[tokio::test]
async fn the_old_number_of_a_child_beside_its_new_one_makes_the_two_one() {
    if !e2e_enabled() {
        return;
    }
    let harness = Harness::start(synthetic_seeds()).await;
    fed(&harness, HOSPITAL_DOMAIN, "H-1", &of_ward("H-1", &["H-9"])).await;
    fed(&harness, HOSPITAL_DOMAIN, "H-2", &of_ward("H-2", &["H-1"])).await;
    assert_eq!(
        of_hospital(&harness, "H-1").await,
        of_hospital(&harness, "H-2").await
    );
}

#[tokio::test]
async fn two_children_joined_beside_the_number_of_their_mother_are_listed() {
    if !e2e_enabled() {
        return;
    }
    let harness = Harness::start(synthetic_seeds()).await;
    for born in [String::from("1961-04-12"), ago(400)] {
        for value in ["H-1", "H-2"] {
            let mut record = of_ward(value, &["H-9"]);
            record["birthDate"] = json!(born);
            fed(&harness, HOSPITAL_DOMAIN, value, &record).await;
        }
    }
    let listed = unconfirmed(&harness.store).await.expect("the list reads");
    let reasons: Vec<_> = listed.iter().flat_map(|one| &one.reasons).collect();
    assert_eq!(vec![&Reason::TwoNumbers], reasons);
}

/// Two records joined as an older release did are listed with why. An adult's two become one
/// here, and are then said to be of a child, which takes nothing apart.
#[tokio::test]
async fn a_pair_of_the_past_the_rules_would_hold_is_listed_with_the_reason() {
    if !e2e_enabled() {
        return;
    }
    let adult = of("1961-04-12", &["Baby"], json!({}));
    for (second, born, reason) in [
        ((LABORATORY_DOMAIN, "L-1"), yesterday(), Reason::Unnamed),
        ((HOSPITAL_DOMAIN, "H-2"), ago(400), Reason::TwoNumbers),
    ] {
        let harness = Harness::start(synthetic_seeds()).await;
        let records = [(HOSPITAL_DOMAIN, "H-1"), second];
        for (system, value) in records {
            fed(&harness, system, value, &adult).await;
        }
        let listed = unconfirmed(&harness.store).await.expect("the list reads");
        assert_eq!(0, listed.len(), "an adult is one: {reason:?}");
        for (system, value) in records {
            let baby = of(&born, &["Baby"], json!({}));
            fed(&harness, system, value, &baby).await;
        }
        let listed = unconfirmed(&harness.store).await.expect("the list reads");
        assert_eq!(1, listed.len(), "{reason:?}");
        assert_eq!(vec![reason], Vec::from_iter(listed[0].reasons.clone()));
    }
}

#[tokio::test]
async fn a_child_joined_on_a_stand_in_one_source_replaced_since_is_listed() {
    if !e2e_enabled() {
        return;
    }
    let baby = of(&ago(400), &["Baby"], json!({}));
    let harness = Harness::start(synthetic_seeds()).await;
    fed(&harness, HOSPITAL_DOMAIN, "H-1", &baby).await;
    fed(&harness, LABORATORY_DOMAIN, "L-1", &baby).await;
    assert!(joined(&harness).await, "both began late");
    let listed = unconfirmed(&harness.store).await.expect("the list reads");
    assert_eq!(0, listed.len(), "nothing speaks against it yet");
    let emma = of(&ago(400), &["Emma"], json!({}));
    fed(&harness, HOSPITAL_DOMAIN, "H-1", &emma).await;
    let listed = unconfirmed(&harness.store).await.expect("the list reads");
    let reasons: Vec<_> = listed.iter().flat_map(|one| &one.reasons).collect();
    assert_eq!(vec![&Reason::NumberAlone], reasons);
}

#[tokio::test]
async fn the_number_two_waiting_newborns_share_answers_that_it_names_two() {
    if !e2e_enabled() {
        return;
    }
    let harness = Harness::start(synthetic_seeds()).await;
    fed(&harness, HOSPITAL_DOMAIN, "H-1", &json!({})).await;
    fed(&harness, LABORATORY_DOMAIN, "L-1", &json!({})).await;
    let shared = harness.pix_get(BSN_SYSTEM, bsn(0).expose(), &[]).await;
    assert_eq!(StatusCode::CONFLICT, shared.status);
    assert_eq!("multiple-matches", shared.issue().0);
    assert_eq!(1, owner(&harness, HOSPITAL_DOMAIN, "H-1").await.len());
}

#[tokio::test]
async fn the_merge_a_hospital_sends_makes_a_young_child_with_two_numbers_one() {
    if !e2e_enabled() {
        return;
    }
    let harness = Harness::start(synthetic_seeds()).await;
    for value in ["H-1", "H-2"] {
        fed(&harness, HOSPITAL_DOMAIN, value, &of_ward(value, &["H-9"])).await;
    }
    waiting(&harness, "two_numbers", 1).await;
    let mut old = of_ward("H-1", &[]);
    old["active"] = json!(false);
    old["link"] = json!([{"type": "replaced-by", "other": {
        "identifier": {"system": HOSPITAL_DOMAIN, "value": "H-2"}
    }}]);
    fed(&harness, HOSPITAL_DOMAIN, "H-1", &old).await;
    assert_eq!(
        of_hospital(&harness, "H-1").await,
        of_hospital(&harness, "H-2").await,
        "the hospital said it"
    );
}

/// Moves the beginning of every record `days` days back.
pub(super) async fn aged(harness: &Harness, days: i32) {
    sqlx::query("UPDATE pix.source_record SET created_at = created_at - make_interval(days => $1)")
        .bind(days)
        .execute(harness.store.pool())
        .await
        .expect("the records began earlier");
}

/// Two children of 200 days without a name of their own, the hospital's H-1 and the
/// laboratory's L-1, whose records began at the birth.
pub(super) async fn from_birth(harness: &Harness) {
    let records = [(HOSPITAL_DOMAIN, "H-1"), (LABORATORY_DOMAIN, "L-1")];
    for (system, value) in records {
        fed(harness, system, value, &json!({})).await;
    }
    aged(harness, 199).await;
    for (system, value) in records {
        fed(harness, system, value, &of(&ago(200), &["Baby"], json!({}))).await;
    }
}

/// A limit: nothing says that the name a Source first gives a child of 200 days is a
/// stand-in, so it counts as the child's own (#1384).
#[tokio::test]
async fn a_stand_in_that_first_came_after_180_days_counts_as_a_name() {
    if !e2e_enabled() {
        return;
    }
    let harness = Harness::start(synthetic_seeds()).await;
    let baby = of(&ago(200), &["Baby"], json!({}));
    fed(&harness, HOSPITAL_DOMAIN, "H-1", &json!({})).await;
    aged(&harness, 199).await;
    fed(&harness, HOSPITAL_DOMAIN, "H-1", &baby).await;
    fed(&harness, LABORATORY_DOMAIN, "L-1", &baby).await;
    assert!(joined(&harness).await, "one record from birth and one late");
}

/// A limit: the hospital registered the first child under the number of the mother, so a
/// laboratory that sends it for both names the first (#1384).
#[tokio::test]
async fn a_number_of_the_mother_that_is_a_child_s_own_names_that_child() {
    if !e2e_enabled() {
        return;
    }
    let harness = Harness::start(synthetic_seeds()).await;
    for value in ["H-9", "H-2"] {
        fed(&harness, HOSPITAL_DOMAIN, value, &of_ward(value, &[])).await;
    }
    waiting(&harness, "two_numbers", 1).await;
    let first = of_hospital(&harness, "H-9").await;
    for value in ["L-1", "L-2"] {
        let mut said = carrying("H-9");
        said["identifier"][0]["value"] = json!(value);
        let sample = of(&ago(400), &["Baby girl"], said);
        fed(&harness, LABORATORY_DOMAIN, value, &sample).await;
        assert_eq!(first, owner(&harness, LABORATORY_DOMAIN, value).await);
    }
    assert_ne!(first, of_hospital(&harness, "H-2").await);
}

#[tokio::test]
async fn a_newborn_at_three_sources_is_one_after_two_links() {
    if !e2e_enabled() {
        return;
    }
    let harness = Harness::start(synthetic_seeds()).await;
    for (system, value) in [
        (HOSPITAL_DOMAIN, "H-1"),
        (LABORATORY_DOMAIN, "L-1"),
        (PRACTICE_DOMAIN, "P-1"),
    ] {
        fed(&harness, system, value, &json!({})).await;
    }
    for left in [3, 2, 0] {
        waiting(&harness, "unnamed", left).await;
        if let Some(row) = queue(&harness, "").await.rows.first() {
            let read = candidate(&harness, &row.id).await;
            let answer = decide(&harness, &row.id, &body("link", &read, "")).await;
            assert_eq!(StatusCode::OK, answer.status, "{}", answer.body);
        }
    }
    let practice = owner(&harness, PRACTICE_DOMAIN, "P-1").await;
    assert!(joined(&harness).await);
    assert_eq!(practice, of_hospital(&harness, "H-1").await);
}

/// The cost of the rule: the name came in when the child was new, and nothing says since
/// that it is no stand-in.
#[tokio::test]
async fn a_newborn_with_a_name_still_waits_when_both_sources_send_it_at_age_one() {
    if !e2e_enabled() {
        return;
    }
    let harness = Harness::start(synthetic_seeds()).await;
    let records = [(HOSPITAL_DOMAIN, "H-1"), (LABORATORY_DOMAIN, "L-1")];
    for (system, value) in records {
        let newborn = of(&yesterday(), &["Emma"], json!({}));
        fed(&harness, system, value, &newborn).await;
    }
    waiting(&harness, "unnamed", 1).await;
    aged(&harness, 365).await;
    for (system, value) in records {
        let grown = of(&ago(366), &["Emma"], json!({}));
        fed(&harness, system, value, &grown).await;
    }
    assert!(!joined(&harness).await);
    waiting(&harness, "unnamed", 1).await;
}

#[tokio::test]
async fn a_late_record_under_the_stand_in_leaves_two_children_who_wait_apart() {
    if !e2e_enabled() {
        return;
    }
    let harness = Harness::start(synthetic_seeds()).await;
    from_birth(&harness).await;
    assert!(!joined(&harness).await, "the two wait");
    let late = of(&ago(200), &["Baby"], json!({}));
    fed(&harness, PRACTICE_DOMAIN, "P-1", &late).await;
    assert!(
        !joined(&harness).await,
        "nobody said that the two are one child"
    );
    waiting(&harness, "unnamed", 3).await;
    let row = &queue(&harness, "").await.rows[0];
    let read = candidate(&harness, &row.id).await;
    let answer = decide(&harness, &row.id, &body("link", &read, "")).await;
    assert_eq!(StatusCode::OK, answer.status, "{}", answer.body);
    waiting(&harness, "unnamed", 2).await;
}

#[tokio::test]
async fn two_young_children_whose_second_names_differ_wait() {
    if !e2e_enabled() {
        return;
    }
    let maria = |second: &str| of(&ago(400), &["Maria", second], json!({}));
    let harness = Harness::start(synthetic_seeds()).await;
    fed(&harness, HOSPITAL_DOMAIN, "H-1", &maria("Ada")).await;
    fed(&harness, LABORATORY_DOMAIN, "L-1", &maria("Eva")).await;
    assert!(
        !joined(&harness).await,
        "two children of one birth can share a first name"
    );
    assert_eq!(1, queue(&harness, "").await.total);
}

#[tokio::test]
async fn a_late_record_that_carries_the_number_of_one_child_joins_that_child_alone() {
    if !e2e_enabled() {
        return;
    }
    let harness = Harness::start(synthetic_seeds()).await;
    from_birth(&harness).await;
    let mut said = carrying("H-1");
    said["identifier"][0] = json!({"system": PRACTICE_DOMAIN, "value": "P-1"});
    let late = of(&ago(200), &["Baby"], said);
    fed(&harness, PRACTICE_DOMAIN, "P-1", &late).await;
    let hospital = of_hospital(&harness, "H-1").await;
    assert_eq!(hospital, owner(&harness, PRACTICE_DOMAIN, "P-1").await);
    assert!(!joined(&harness).await, "the other child waits");
}

#[tokio::test]
async fn second_names_that_differ_hold_nobody_from_the_fifth_birthday() {
    if !e2e_enabled() {
        return;
    }
    let maria = |second: &str| of("1990-05-06", &["Maria", second], json!({}));
    are_one(&maria("Ada"), &maria("Eva")).await;
}
