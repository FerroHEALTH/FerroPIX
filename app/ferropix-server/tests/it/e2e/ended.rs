// SPDX-FileCopyrightText: Cadasto B.V.
// SPDX-License-Identifier: BUSL-1.1

//! The pass that takes an identifier out of its record when its period ended
//! and adds the one that begins (#1346), behind `FERROPIX_E2E`. The cases set the noted moment back in place of
//! waiting for it. What the answers say is in `periods`.
#![expect(
    clippy::disallowed_types,
    reason = "the test seam: the periods are JSON values"
)]

use std::collections::BTreeMap;
use std::time::Duration;

use ferropix_server::feed::ended;
use ferropix_server::hl7v2::cursor::Cursors;
use ferropix_server::pdqm::patient;
use ferropix_server::store::outbox::Wake;
use ferropix_server::store::xref;
use ferropix_testkit::containers::e2e_enabled;
use ferropix_testkit::synthetic::{HOSPITAL_DOMAIN, LABORATORY_DOMAIN};
use http::{Method, StatusCode};
use serde_json::json;

use super::feed_sender::{feeding, rows, subscribe};
use super::hl7v2::{V2, adt, bsn_cx, code};
use super::own_number::{named, number_of, reference, under};
use super::periods::{fed, valid};
use super::pixm::{Harness, synthetic_seeds};
use super::undone::{merge_of, owner, undo};
use super::{BSN_SYSTEM, assert_blocks_mirror, bsn};

/// Feeds the hospital's `H-1` with the BSN at `0`, valid until a day no case
/// reaches.
async fn limited(harness: &Harness) {
    let period = json!({"end": "2999-01-01"});
    let number = [valid(BSN_SYSTEM, bsn(0).expose(), &period)];
    let own = (HOSPITAL_DOMAIN, "H-1", "Mira");
    let told = fed(harness, own, &number).await;
    assert!(told.is_empty(), "{told:?}");
}

/// Sets every noted end to yesterday.
pub(super) async fn over(harness: &Harness) {
    let set = sqlx::query(
        "UPDATE pix.identifier_period
         SET over_at = now() - interval '1 day', due_at = now() - interval '1 day'
         WHERE over_at IS NOT NULL",
    )
    .execute(harness.store.pool())
    .await
    .expect("the ends are set back");
    assert_eq!(1, set.rows_affected(), "one number has an end");
}

/// The head version of the hospital's record, when it was received, and how many
/// identifiers it carries.
async fn head(harness: &Harness) -> (i32, String, i64) {
    sqlx::query_as(
        "SELECT r.head_version, v.received_at::text,
                (SELECT count(*) FROM pix.carried_identifier c
                 WHERE c.record_id = r.id AND c.version = r.head_version)
         FROM pix.source_record r
         JOIN pix.source_record_version v ON v.record_id = r.id AND v.version = r.head_version
         JOIN pix.identifier_domain d ON d.id = r.domain_id
         WHERE d.system = $1",
    )
    .bind(HOSPITAL_DOMAIN)
    .fetch_one(harness.store.pool())
    .await
    .expect("the head reads")
}

#[tokio::test]
async fn an_ended_number_leaves_its_record_and_the_version_before_keeps_it() {
    if !e2e_enabled() {
        return;
    }
    let harness = Harness::start(synthetic_seeds()).await;
    limited(&harness).await;
    let number = bsn(0);
    let same = [json!({"system": BSN_SYSTEM, "value": number.expose()})];
    fed(&harness, (LABORATORY_DOMAIN, "L-1", "Mira"), &same).await;
    let person = owner(&harness, HOSPITAL_DOMAIN, "H-1").await;
    assert_eq!(person, owner(&harness, LABORATORY_DOMAIN, "L-1").await);
    let waiting = ended::step(&harness.store).await.expect("a step");
    assert!(waiting.is_some_and(|wait| !wait.is_zero()), "it waits");
    let (version, received, carried) = head(&harness).await;
    assert_eq!((1, 2), (version, carried));

    over(&harness).await;
    let done = ended::step(&harness.store).await.expect("a step");
    assert_eq!(Some(Duration::ZERO), done, "it took one out");
    assert_eq!((2, received, 1), head(&harness).await);
    assert_blocks_mirror(harness.store.pool(), "an end").await;
    let kept: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM pix.identifier_period p
         JOIN pix.carried_identifier c ON c.id = p.carried_id WHERE p.version = 1",
    )
    .fetch_one(harness.store.pool())
    .await
    .expect("the history reads");
    assert_eq!(1, kept, "the version before says it was valid until then");
    assert_eq!(None, ended::step(&harness.store).await.expect("a step"));

    for (system, value) in [
        (HOSPITAL_DOMAIN, "H-1"),
        (LABORATORY_DOMAIN, "L-1"),
        (BSN_SYSTEM, number.expose()),
    ] {
        assert_eq!(
            person,
            owner(&harness, system, value).await,
            "the patients stay one, and the laboratory states the number still"
        );
    }
}

#[tokio::test]
async fn an_ended_number_is_told_to_a_subscriber_once() {
    if !e2e_enabled() {
        return;
    }
    let harness = Harness::start(synthetic_seeds()).await;
    limited(&harness).await;
    let store = feeding(&harness, 3, &Wake::default());
    let person = owner(&harness, HOSPITAL_DOMAIN, "H-1").await;
    let id = person[0].trim_start_matches("Patient/");
    subscribe(
        &store,
        &format!("Patient?_id={id}"),
        "http://127.0.0.1:9/fhir",
    )
    .await;
    over(&harness).await;
    assert_eq!(0, rows(&store).await.len());
    ended::step(&store).await.expect("a step");
    ended::step(&store).await.expect("a step");
    assert_eq!(1, rows(&store).await.len(), "one message, for one change");
}

/// Sets the start of every number that waits for one to yesterday, and returns how
/// many there are.
pub(super) async fn begun(harness: &Harness) -> u64 {
    sqlx::query(
        "UPDATE pix.identifier_ahead
         SET from_at = now() - interval '1 day', due_at = now() - interval '1 day'",
    )
    .execute(harness.store.pool())
    .await
    .expect("the starts are set back")
    .rows_affected()
}

/// Feeds the hospital's `H-1` with the BSN at `0` until a far day and the one at `1`
/// from the day after it.
async fn renumbered(harness: &Harness) {
    let numbers = [
        valid(BSN_SYSTEM, bsn(0).expose(), &json!({"end": "2999-01-01"})),
        valid(BSN_SYSTEM, bsn(1).expose(), &json!({"start": "2999-01-02"})),
    ];
    let told = fed(harness, (HOSPITAL_DOMAIN, "H-1", "Mira"), &numbers).await;
    assert!(told.is_empty(), "both are kept: {told:?}");
}

/// The status of the ITI-83 query for the BSN at `index`.
async fn asked(harness: &Harness, index: usize) -> StatusCode {
    let answer = harness.pix_get(BSN_SYSTEM, bsn(index).expose(), &[]).await;
    answer.status
}

#[tokio::test]
async fn one_message_finds_the_patient_by_the_old_number_and_then_by_the_new_one() {
    if !e2e_enabled() {
        return;
    }
    let harness = Harness::start(synthetic_seeds()).await;
    renumbered(&harness).await;
    assert_eq!(StatusCode::OK, asked(&harness, 0).await);
    assert_eq!(StatusCode::NOT_FOUND, asked(&harness, 1).await);
    over(&harness).await;
    assert_eq!(1, begun(&harness).await);
    ended::step(&harness.store).await.expect("a step");
    assert_eq!(StatusCode::NOT_FOUND, asked(&harness, 0).await);
    assert_eq!(
        owner(&harness, HOSPITAL_DOMAIN, "H-1").await,
        owner(&harness, BSN_SYSTEM, bsn(1).expose()).await
    );
    assert_eq!(2, head(&harness).await.0, "one version for both");
    assert_blocks_mirror(harness.store.pool(), "a start").await;
    assert_eq!(None, ended::step(&harness.store).await.expect("a step"));
}

#[tokio::test]
async fn a_number_that_begins_joins_nobody() {
    if !e2e_enabled() {
        return;
    }
    let harness = Harness::start(synthetic_seeds()).await;
    renumbered(&harness).await;
    let number = [json!({"system": BSN_SYSTEM, "value": bsn(1).expose()})];
    fed(&harness, (LABORATORY_DOMAIN, "L-1", "Ilse"), &number).await;
    assert_eq!(StatusCode::OK, asked(&harness, 1).await, "its holder now");
    begun(&harness).await;
    ended::step(&harness.store).await.expect("a step");
    assert_ne!(
        owner(&harness, HOSPITAL_DOMAIN, "H-1").await,
        owner(&harness, LABORATORY_DOMAIN, "L-1").await
    );
    assert_eq!(StatusCode::CONFLICT, asked(&harness, 1).await);
}

#[tokio::test]
async fn a_number_a_later_message_leaves_out_never_begins() {
    if !e2e_enabled() {
        return;
    }
    let harness = Harness::start(synthetic_seeds()).await;
    renumbered(&harness).await;
    fed(&harness, (HOSPITAL_DOMAIN, "H-1", "Mira"), &[]).await;
    begun(&harness).await;
    ended::step(&harness.store).await.expect("a step");
    assert_eq!(StatusCode::NOT_FOUND, asked(&harness, 1).await);
    assert_eq!(2, head(&harness).await.0, "the two messages alone");
}

#[tokio::test]
async fn records_that_keep_failing_hold_up_no_other() {
    if !e2e_enabled() {
        return;
    }
    let harness = Harness::start(synthetic_seeds()).await;
    limited(&harness).await;
    over(&harness).await;
    // Seventy more rows fall due before it, each of a record whose next version fails.
    for index in 0..70 {
        let value = format!("L-{index}");
        fed(&harness, (LABORATORY_DOMAIN, &value, "Ilse"), &[]).await;
    }
    for statement in [
        "INSERT INTO pix.identifier_period (carried_id, record_id, version, period, over_at, due_at)
         SELECT c.id, c.record_id, c.version, '/2001', now() - interval '9 days',
                now() - interval '9 days'
         FROM pix.carried_identifier c JOIN pix.identifier_domain d ON d.id = c.domain_id
         WHERE d.system = 'LAB'",
        "UPDATE pix.source_record r SET identifier_hmac = sha256(r.identifier_hmac)
         FROM pix.identifier_domain d WHERE d.id = r.domain_id AND d.system = 'LAB'",
        "CREATE FUNCTION pix.refuse() RETURNS trigger LANGUAGE plpgsql
         AS $$ BEGIN RAISE EXCEPTION 'refused by the case'; END $$",
        "CREATE TRIGGER refused BEFORE INSERT ON pix.source_record_version FOR EACH ROW
         WHEN (NEW.version > 1 AND NEW.demographics::text LIKE '%Ilse%')
         EXECUTE FUNCTION pix.refuse()",
    ] {
        let statement = statement.replace("LAB", LABORATORY_DOMAIN);
        sqlx::query(sqlx::AssertSqlSafe(statement))
            .execute(harness.store.pool())
            .await
            .expect("the case is set up");
    }
    for _step in 0..3 {
        ended::step(&harness.store).await.expect("a step");
    }
    assert_eq!(2, head(&harness).await.0, "the one behind them is done");
}

/// Merges the hospital's `subsumed` into its `survivor` by an ITI-104 change.
async fn merge(harness: &Harness, subsumed: &str, survivor: &str) {
    let body = json!({
        "resourceType": "Patient",
        "active": false,
        "identifier": [{"system": HOSPITAL_DOMAIN, "value": subsumed}],
        "link": [{
            "type": "replaced-by",
            "other": {"identifier": {"system": HOSPITAL_DOMAIN, "value": survivor}}
        }]
    });
    let body = serde_json::from_value(body).expect("a patient");
    let answer = harness.feed(HOSPITAL_DOMAIN, subsumed, &body).await;
    assert_eq!(StatusCode::OK, answer.status, "{}", answer.body);
}

#[tokio::test]
async fn the_undo_of_a_merge_gives_a_waiting_number_back_also_when_its_day_came_meanwhile() {
    if !e2e_enabled() {
        return;
    }
    for came in [false, true] {
        let harness = Harness::start(synthetic_seeds()).await;
        renumbered(&harness).await;
        fed(&harness, (HOSPITAL_DOMAIN, "H-2", "Ilse"), &[]).await;
        let subsumed = owner(&harness, HOSPITAL_DOMAIN, "H-1").await;
        merge(&harness, "H-1", "H-2").await;
        if came {
            assert_eq!(1, begun(&harness).await);
            ended::step(&harness.store).await.expect("a step");
            assert_eq!(
                StatusCode::NOT_FOUND,
                asked(&harness, 1).await,
                "a merge gives it to nobody"
            );
        }
        let person = subsumed[0].trim_start_matches("Patient/");
        undo(&harness, &merge_of(&harness, person).await).await;
        begun(&harness).await;
        ended::step(&harness.store).await.expect("a step");
        assert_eq!(
            owner(&harness, HOSPITAL_DOMAIN, "H-1").await,
            owner(&harness, BSN_SYSTEM, bsn(1).expose()).await,
            "its day came during the merge: {came}"
        );
        assert_blocks_mirror(harness.store.pool(), "an undo and a start").await;
    }
}

#[tokio::test]
async fn a_number_that_waits_beside_the_survivor_outlasts_a_merge_and_its_undo() {
    if !e2e_enabled() {
        return;
    }
    let harness = Harness::start(synthetic_seeds()).await;
    renumbered(&harness).await;
    let other = [json!({"system": BSN_SYSTEM, "value": bsn(0).expose()})];
    fed(&harness, (HOSPITAL_DOMAIN, "H-2", "Ilse"), &other).await;
    let subsumed = owner(&harness, HOSPITAL_DOMAIN, "H-2").await;
    merge(&harness, "H-2", "H-1").await;
    let person = subsumed[0].trim_start_matches("Patient/");
    undo(&harness, &merge_of(&harness, person).await).await;
    assert_eq!(1, begun(&harness).await);
    ended::step(&harness.store).await.expect("a step");
    assert_eq!(
        owner(&harness, HOSPITAL_DOMAIN, "H-1").await,
        owner(&harness, BSN_SYSTEM, bsn(1).expose()).await
    );
}

/// An ITI-8 message `control` of the hospital's `H-1`, its event at `recorded`, with
/// `pid3` beside its own number.
fn changed(control: &str, recorded: &str, pid3: &str) -> String {
    let own = format!("H-1^^^HOSP{pid3}");
    adt("A08", control, &own, 0, "19800229").replacen(
        "EVN||20261025100000",
        &format!("EVN||{recorded}"),
        1,
    )
}

#[tokio::test]
async fn a_late_iti_8_message_changes_no_number_a_newer_one_dated() {
    if !e2e_enabled() {
        return;
    }
    let v2 = Box::pin(V2::start(Cursors::default())).await;
    let dated = format!("~{}^^^^29990101~{}^^^29990102", bsn_cx(0), bsn_cx(1));
    let answer = v2.send(&changed("V-1", "20261020100000", &dated)).await;
    assert_eq!("AA", code(&answer), "{answer}");
    let open = format!("~{}", bsn_cx(0));
    let answer = v2.send(&changed("V-2", "20261010100000", &open)).await;
    assert_eq!("AA", code(&answer), "{answer}");
    assert_eq!(1, begun(&v2.pix).await, "the new number waits still");
    sqlx::query("UPDATE pix.identifier_period SET over_at = now(), due_at = now() WHERE over_at IS NOT NULL")
        .execute(v2.pix.store.pool())
        .await
        .expect("the ends are set back");
    ended::step(&v2.pix.store).await.expect("a step");
    let person = owner(&v2.pix, HOSPITAL_DOMAIN, "H-1").await;
    assert_eq!(StatusCode::NOT_FOUND, asked(&v2.pix, 0).await);
    assert_eq!(person, owner(&v2.pix, BSN_SYSTEM, bsn(1).expose()).await);

    let answer = v2.send(&changed("V-3", "20261011100000", &open)).await;
    assert_eq!("AA", code(&answer), "{answer}");
    assert_eq!(
        StatusCode::NOT_FOUND,
        asked(&v2.pix, 0).await,
        "a message from before the change brings the old number not back"
    );
    assert_eq!(person, owner(&v2.pix, BSN_SYSTEM, bsn(1).expose()).await);
}

/// A page of several patients is read by other statements than a page of one
/// (`store::xref::by_count`): each patient is the same in both.
#[tokio::test]
async fn a_patient_on_a_page_of_several_is_the_patient_read_alone() {
    if !e2e_enabled() {
        return;
    }
    let harness = Harness::start(synthetic_seeds()).await;
    renumbered(&harness).await;
    over(&harness).await;
    assert_eq!(1, begun(&harness).await, "one number waits");
    let plain = [json!({"system": BSN_SYSTEM, "value": bsn(2).expose()})];
    fed(&harness, (HOSPITAL_DOMAIN, "H-2", "Ilse"), &plain).await;
    let read = async |uri: &str| {
        let answer = harness
            .send(Method::GET, uri, Some(&harness.consumer()), &[], None)
            .await;
        assert_eq!(StatusCode::OK, answer.status, "{}", answer.body);
        answer.json()
    };
    let page = read("/fhir/Patient?family=Zandvliet").await;
    let entries = page["entry"].as_array().expect("entries");
    assert_eq!(2, entries.len(), "{page}");
    for entry in entries {
        let id = entry["resource"]["id"].as_str().expect("an id");
        assert_eq!(
            read(&format!("/fhir/Patient/{id}")).await,
            entry["resource"]
        );
    }
    let text = page.to_string();
    assert!(!text.contains(bsn(0).expose()), "the first number is over");
    assert!(text.contains(bsn(1).expose()), "the second has begun");
    assert!(text.contains(bsn(2).expose()));
}

/// The identifiers of the persons `H-1` and `H-2` as `connection` reads them together.
async fn both(
    harness: &Harness,
    connection: &mut sqlx::PgConnection,
    persons: &[uuid::Uuid],
) -> BTreeMap<uuid::Uuid, Vec<xref::Held>> {
    xref::identifiers_of(connection, harness.store.sealer(), persons)
        .await
        .expect("the identifiers read")
}

/// The two statements that read a page of several read one state of the store: a number
/// that ends and one a Source states meanwhile change nothing in the answer under way.
#[tokio::test]
async fn a_page_under_way_sees_no_number_that_ends_or_comes_meanwhile() {
    if !e2e_enabled() {
        return;
    }
    let harness = Harness::start(synthetic_seeds()).await;
    limited(&harness).await;
    fed(&harness, (HOSPITAL_DOMAIN, "H-2", "Ilse"), &[]).await;
    let mut persons = Vec::new();
    for value in ["H-1", "H-2"] {
        let found = owner(&harness, HOSPITAL_DOMAIN, value).await;
        let id = found[0].trim_start_matches("Patient/");
        persons.push(uuid::Uuid::try_parse(id).expect("an id"));
    }
    let mut under_way = harness.store.snapshot().await.expect("a snapshot");
    let before = both(&harness, &mut under_way, &persons).await;
    let numbers = |read: &BTreeMap<uuid::Uuid, Vec<xref::Held>>| {
        persons.iter().map(|id| read[id].len()).collect::<Vec<_>>()
    };
    assert_eq!(vec![2, 1], numbers(&before));

    over(&harness).await;
    let period = json!({"end": "2999-01-01"});
    let number = [valid(BSN_SYSTEM, bsn(1).expose(), &period)];
    fed(&harness, (HOSPITAL_DOMAIN, "H-2", "Ilse"), &number).await;

    assert_eq!(before, both(&harness, &mut under_way, &persons).await);
    let mut next = harness.store.snapshot().await.expect("a snapshot");
    let after = both(&harness, &mut next, &persons).await;
    assert_eq!(vec![1, 2], numbers(&after), "the next answer sees both");
}

/// A page of several shows each patient as the patient read alone: one of two records that
/// hold one number, the hospital's until a day and the laboratory's for good, one fed under
/// a number that is over, and one merged into the last.
#[tokio::test]
async fn each_patient_of_a_page_of_several_is_the_one_read_alone() {
    if !e2e_enabled() {
        return;
    }
    let harness = Harness::start(synthetic_seeds()).await;
    limited(&harness).await;
    let shared = json!({"system": BSN_SYSTEM, "value": bsn(0).expose()});
    let laboratory = (LABORATORY_DOMAIN, "L-1", "Mira");
    fed(&harness, laboratory, std::slice::from_ref(&shared)).await;
    under(
        &harness,
        (BSN_SYSTEM, bsn(1).expose()),
        "Nora",
        &super::own_number::ended(),
    )
    .await;
    for (value, given) in [("H-4", "Tess"), ("H-5", "Wim")] {
        fed(&harness, (HOSPITAL_DOMAIN, value, given), &[]).await;
    }
    let id = |reference: &str| {
        let id = reference.trim_start_matches("Patient/");
        uuid::Uuid::try_parse(id).expect("an id")
    };
    let mira = id(&owner(&harness, HOSPITAL_DOMAIN, "H-1").await[0]);
    assert_eq!(
        mira,
        id(&owner(&harness, LABORATORY_DOMAIN, "L-1").await[0])
    );
    let nora = id(&reference(&named(&harness, "Nora").await)[0]);
    let subsumed = id(&owner(&harness, HOSPITAL_DOMAIN, "H-4").await[0]);
    let survivor = id(&owner(&harness, HOSPITAL_DOMAIN, "H-5").await[0]);
    merge(&harness, "H-4", "H-5").await;

    let mut state = harness.store.snapshot().await.expect("a snapshot");
    let persons = patient::persons(&mut state, &[mira, nora, subsumed, survivor])
        .await
        .expect("the persons read");
    let persons: Vec<patient::Person> = persons.into_values().collect();
    assert_eq!(4, persons.len(), "four persons");
    let sealer = harness.store.sealer();
    let page = patient::patients(&mut state, sealer, "https://pix.example", &persons)
        .await
        .expect("the page reads");
    for person in &persons {
        let alone = patient::patients(&mut state, sealer, "https://pix.example", &[*person])
            .await
            .expect("the patient reads");
        assert_eq!(alone.get(&person.id), page.get(&person.id));
    }
    let shown = |id| serde_json::to_value(&page[&id]).expect("a patient");
    let numbers = |id| -> Vec<serde_json::Value> {
        let patient = shown(id);
        let held = patient["identifier"].as_array().expect("identifiers");
        held.iter()
            .filter(|held| held["system"] == BSN_SYSTEM)
            .cloned()
            .collect()
    };
    let [held] = numbers(mira).try_into().expect("one number, held twice");
    assert_eq!(shared["value"], held["value"]);
    assert!(held["period"].is_null(), "the longest period: {held}");
    assert_eq!("old", number_of(&shown(nora))["use"]);
    let merged = shown(subsumed);
    assert_eq!("replaced-by", merged["link"][0]["type"], "{merged}");
    assert_eq!(Some(1), merged["identifier"].as_array().map(Vec::len));
    assert_eq!(0, numbers(survivor).len());
}
