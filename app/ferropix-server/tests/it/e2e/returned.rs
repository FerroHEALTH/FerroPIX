// SPDX-FileCopyrightText: Cadasto B.V.
// SPDX-License-Identifier: BUSL-1.1

//! A pseudonym given back after a restore of an older store (#1280).
//!
//! Behind `FERROPIX_E2E`: ITI-83 answers a returned value alone as the current
//! one and mints none, and beside a newer one as `old`; the undo of its merge
//! takes it away again, after which it can go to its own patient; and what
//! cannot be given back is refused and leaves nothing. The route and the
//! command do the same, each with its audit record, and neither answers nor
//! logs a number or a pseudonym. No specification governs it: our own design.
//!
//! Every name, date and identifier is synthetic.

use ferropix_operator_api::merge::Outcome;
use ferropix_operator_api::pseudonym::GivenBack;
use ferropix_server::feed::Context;
use ferropix_server::feed::returned::{self, Asked, ReturnError};
use ferropix_server::give_back::{self, List, Order};
use ferropix_server::store::record::Channel;
use ferropix_testkit::containers::e2e_enabled;
use ferropix_testkit::synthetic::{HOSPITAL_DOMAIN, LABORATORY_DOMAIN};
use http::{Method, StatusCode};
use uuid::Uuid;

use super::apart;
use super::leak::Capture;
use super::merges::{merge, person, preview, revert, revert_preview};
use super::operator::{document, post};
use super::pixm::{Answer, Harness};
use super::pseudonym_source::from_pseudonym;
use super::pseudonyms::{
    EHR, NAMESPACE, ask, current_and_old, disclosure_records, mint_records, started,
};
use super::{BSN_SYSTEM, bsn};

/// Two pseudonyms the restored store no longer holds.
const HAD: Uuid = Uuid::from_u128(0x5f0c_2a9e_0000_4000_8000_0000_0000_1280);
const OTHER: Uuid = Uuid::from_u128(0x5f0c_2a9e_0000_4000_8000_0000_0000_1281);

/// The return of `value` to the hospital's patient `number`.
fn asked(number: &str, value: Uuid) -> Asked {
    Asked {
        namespace: NAMESPACE.to_owned(),
        value,
        system: HOSPITAL_DOMAIN.to_owned(),
        number: number.to_owned(),
        reason: String::from("the index was restored"),
    }
}

/// Gives `value` back to `number` and commits, and returns the merge.
async fn give(harness: &Harness, number: &str, value: Uuid) -> Result<Option<Uuid>, ReturnError> {
    let context = Context {
        actor: String::from("synthetic-steward"),
        channel: Channel::Fhir,
        request_id: None,
        zone: None,
    };
    let (transaction, given) =
        returned::give(&harness.store, &asked(number, value), &context).await?;
    transaction.commit().await.expect("the return commits");
    Ok(given.merge)
}

/// What the clinical domain's consumer is answered for `number`: the current
/// pseudonyms and the old ones.
async fn answered(harness: &Harness, number: &str) -> (Vec<String>, Vec<String>) {
    current_and_old(&ask(harness, EHR, number, &[NAMESPACE]).await)
}

/// Undoes `merge`.
async fn undone(harness: &Harness, merge: Uuid) {
    let merge = merge.to_string();
    let seen = revert_preview(harness, &merge).await;
    let answer = revert(harness, &merge, &seen).await;
    assert_eq!(StatusCode::OK, answer.status, "{}", answer.body);
}

/// How many pseudonyms the store holds.
async fn held(harness: &Harness) -> i64 {
    sqlx::query_scalar("SELECT count(*) FROM pix.pseudonym")
        .fetch_one(harness.store.pool())
        .await
        .expect("the pseudonyms count")
}

#[tokio::test]
async fn a_returned_pseudonym_alone_is_the_current_one_until_it_is_undone() {
    if !e2e_enabled() {
        return;
    }
    let harness = started().await;
    person(
        &harness,
        HOSPITAL_DOMAIN,
        "H-1",
        "Kroonenberg",
        "1971-03-05",
    )
    .await;
    let merge = give(&harness, "H-1", HAD)
        .await
        .expect("it is given back")
        .expect("by a merge");
    assert_eq!(
        (vec![HAD.to_string()], Vec::new()),
        answered(&harness, "H-1").await
    );
    assert_eq!(1, held(&harness).await, "the ask mints none beside it");
    assert_eq!(
        None,
        give(&harness, "H-1", HAD).await.expect("a repeat"),
        "a second time changes nothing"
    );

    undone(&harness, merge).await;
    let mut asked_from = Vec::new();
    for value in [HAD, OTHER] {
        let value = value.to_string();
        let by = (Method::GET, EHR);
        let answer = from_pseudonym(&harness, by, (NAMESPACE, &value), &[NAMESPACE]).await;
        asked_from.push(answer.status);
        let resolved = post(
            &harness,
            "/operator/pseudonyms/resolve",
            &format!(r#"{{"namespace":"{NAMESPACE}","pseudonym":"{value}","reason":"asked"}}"#),
        )
        .await;
        assert_eq!(StatusCode::NOT_FOUND, resolved.status, "{}", resolved.body);
    }
    assert_eq!(
        asked_from[1], asked_from[0],
        "one taken away is answered as one that never was"
    );
    let (current, old) = answered(&harness, "H-1").await;
    assert_eq!(1, current.len(), "a new one is minted");
    assert_ne!(vec![HAD.to_string()], current);
    assert!(old.is_empty(), "the returned one is gone: {old:?}");
}

#[tokio::test]
async fn a_returned_pseudonym_stands_beside_a_newer_one_as_old() {
    if !e2e_enabled() {
        return;
    }
    let harness = started().await;
    person(
        &harness,
        HOSPITAL_DOMAIN,
        "H-1",
        "Kroonenberg",
        "1971-03-05",
    )
    .await;
    let (new, _) = answered(&harness, "H-1").await;
    let merge = give(&harness, "H-1", HAD)
        .await
        .expect("it is given back")
        .expect("by a merge");
    assert_eq!(
        (new.clone(), vec![HAD.to_string()]),
        answered(&harness, "H-1").await
    );
    undone(&harness, merge).await;
    assert_eq!((new, Vec::new()), answered(&harness, "H-1").await);
}

#[tokio::test]
async fn of_two_returned_pseudonyms_the_last_is_current_whichever_is_asked_with() {
    if !e2e_enabled() {
        return;
    }
    let harness = started().await;
    person(
        &harness,
        HOSPITAL_DOMAIN,
        "H-1",
        "Kroonenberg",
        "1971-03-05",
    )
    .await;
    for value in [HAD, OTHER] {
        give(&harness, "H-1", value)
            .await
            .expect("it is given back");
    }
    let (had, last) = (HAD.to_string(), OTHER.to_string());
    assert_eq!(
        (vec![last.clone()], vec![had.clone()]),
        answered(&harness, "H-1").await
    );
    let by = (Method::GET, EHR);
    let of_had = from_pseudonym(&harness, by.clone(), (NAMESPACE, &had), &[NAMESPACE]).await;
    assert_eq!((vec![last.clone()], Vec::new()), current_and_old(&of_had));
    let of_last = from_pseudonym(&harness, by, (NAMESPACE, &last), &[NAMESPACE]).await;
    assert_eq!((Vec::new(), vec![had]), current_and_old(&of_last));
}

#[tokio::test]
async fn a_pseudonym_given_back_again_is_the_last_one_given() {
    if !e2e_enabled() {
        return;
    }
    let harness = started().await;
    person(
        &harness,
        HOSPITAL_DOMAIN,
        "H-1",
        "Kroonenberg",
        "1971-03-05",
    )
    .await;
    person(&harness, HOSPITAL_DOMAIN, "H-2", "Wolderink", "1983-11-20").await;
    let wrong = give(&harness, "H-2", HAD)
        .await
        .expect("it is given back")
        .expect("by a merge");
    give(&harness, "H-1", OTHER).await.expect("another");
    undone(&harness, wrong).await;
    give(&harness, "H-1", HAD).await.expect("it is free again");
    assert_eq!(
        (vec![HAD.to_string()], vec![OTHER.to_string()]),
        answered(&harness, "H-1").await
    );
}

#[tokio::test]
async fn a_patient_merged_into_the_empty_person_has_its_pseudonym() {
    if !e2e_enabled() {
        return;
    }
    let harness = started().await;
    person(
        &harness,
        HOSPITAL_DOMAIN,
        "H-1",
        "Kroonenberg",
        "1971-03-05",
    )
    .await;
    let two = person(&harness, HOSPITAL_DOMAIN, "H-2", "Wolderink", "1983-11-20").await;
    let returned = give(&harness, "H-1", HAD)
        .await
        .expect("it is given back")
        .expect("by a merge");
    undone(&harness, returned).await;
    let empty: String =
        sqlx::query_scalar("SELECT person_id::text FROM pix.pseudonym WHERE value = $1")
            .bind(HAD)
            .fetch_one(harness.store.pool())
            .await
            .expect("the person that holds it");
    let seen = preview(&harness, &empty, &two).await;
    let answer = merge(&harness, &seen).await;
    assert_eq!(StatusCode::OK, answer.status, "{}", answer.body);
    assert!(matches!(
        give(&harness, "H-1", HAD).await,
        Err(ReturnError::Another { .. })
    ));
    assert_eq!(
        (vec![HAD.to_string()], Vec::new()),
        answered(&harness, "H-2").await
    );
}

/// Returns the person that holds [`HAD`], which an undo left without a record,
/// after a patient was merged into it, a record of the laboratory's joined them,
/// and that merge was undone: the laboratory's record stays.
pub(super) async fn holder_with_a_record(harness: &Harness) -> String {
    let empty: String =
        sqlx::query_scalar("SELECT person_id::text FROM pix.pseudonym WHERE value = $1")
            .bind(HAD)
            .fetch_one(harness.store.pool())
            .await
            .expect("the person that holds it");
    apart::feed(harness, apart::HOSPITAL, "Ada", Some(0)).await;
    let ada = apart::page(harness, "H-1").await.id;
    let made = merge(harness, &preview(harness, &empty, &ada).await).await;
    let made: Outcome = document(&made, "the merge");
    apart::feed(harness, apart::LABORATORY, "Ada", Some(0)).await;
    undone(harness, made.merge.parse().expect("a UUID")).await;
    assert_eq!(ada, apart::page(harness, "H-1").await.id);
    assert_eq!(
        empty,
        apart::page(harness, "L-1").await.id,
        "what joined after the merge stays"
    );
    empty
}

#[tokio::test]
async fn a_person_a_record_joined_is_never_merged_away_by_a_return() {
    if !e2e_enabled() {
        return;
    }
    let harness = started().await;
    person(
        &harness,
        HOSPITAL_DOMAIN,
        "H-2",
        "Kroonenberg",
        "1971-03-05",
    )
    .await;
    let returned = give(&harness, "H-2", HAD)
        .await
        .expect("it is given back")
        .expect("by a merge");
    undone(&harness, returned).await;
    let holder = holder_with_a_record(&harness).await;
    assert!(matches!(
        give(&harness, "H-2", HAD).await,
        Err(ReturnError::Another { .. })
    ));
    assert_eq!(
        holder,
        apart::page(&harness, "L-1").await.id,
        "the record stays with its own patient"
    );
}

#[tokio::test]
async fn a_pseudonym_given_to_the_wrong_patient_goes_to_the_right_one_after_the_undo() {
    if !e2e_enabled() {
        return;
    }
    let harness = started().await;
    person(
        &harness,
        HOSPITAL_DOMAIN,
        "H-1",
        "Kroonenberg",
        "1971-03-05",
    )
    .await;
    person(&harness, HOSPITAL_DOMAIN, "H-2", "Wolderink", "1983-11-20").await;
    let merge = give(&harness, "H-1", HAD)
        .await
        .expect("it is given back")
        .expect("by a merge");
    assert!(
        matches!(
            give(&harness, "H-2", HAD).await,
            Err(ReturnError::Another { .. })
        ),
        "a value has one patient at a time"
    );
    undone(&harness, merge).await;
    give(&harness, "H-2", HAD).await.expect("it is free again");
    assert_eq!(
        (vec![HAD.to_string()], Vec::new()),
        answered(&harness, "H-2").await
    );
    assert_ne!(vec![HAD.to_string()], answered(&harness, "H-1").await.0);
}

#[tokio::test]
async fn a_returned_pseudonym_is_its_own_patient_s_through_a_later_merge() {
    if !e2e_enabled() {
        return;
    }
    let harness = started().await;
    let survivor = person(
        &harness,
        HOSPITAL_DOMAIN,
        "H-1",
        "Kroonenberg",
        "1971-03-05",
    )
    .await;
    let merged = person(&harness, HOSPITAL_DOMAIN, "H-2", "Wolderink", "1983-11-20").await;
    give(&harness, "H-2", HAD).await.expect("it is given back");
    let seen = preview(&harness, &survivor, &merged).await;
    let answer = merge(&harness, &seen).await;
    assert_eq!(StatusCode::OK, answer.status, "{}", answer.body);
    let (current, old) = answered(&harness, "H-1").await;
    assert_eq!(1, current.len());
    assert_ne!(
        vec![HAD.to_string()],
        current,
        "the survivor gets one of its own, so an undo gives each its record"
    );
    assert_eq!(vec![HAD.to_string()], old);
}

#[tokio::test]
async fn what_cannot_be_given_back_is_refused_and_leaves_nothing() {
    if !e2e_enabled() {
        return;
    }
    let harness = started().await;
    person(
        &harness,
        HOSPITAL_DOMAIN,
        "H-1",
        "Kroonenberg",
        "1971-03-05",
    )
    .await;
    let unknown = give(&harness, "H-9", HAD).await;
    assert!(matches!(unknown, Err(ReturnError::NoPatient)));
    let no_pseudonym = give(&harness, "H-1", Uuid::from_u128(1)).await;
    assert!(matches!(no_pseudonym, Err(ReturnError::NotAPseudonym)));
    let context = Context {
        actor: String::from("synthetic-steward"),
        channel: Channel::Fhir,
        request_id: None,
        zone: None,
    };
    let elsewhere = Asked {
        namespace: String::from("urn:oid:2.999.7.9"),
        ..asked("H-1", HAD)
    };
    let refused = returned::give(&harness.store, &elsewhere, &context).await;
    assert!(matches!(refused, Err(ReturnError::NoDomain)));

    let checked = returned::give(&harness.store, &asked("H-1", OTHER), &context)
        .await
        .expect("it could be given back");
    drop(checked);
    assert_eq!(
        0,
        held(&harness).await,
        "a check that is dropped writes nothing"
    );

    sqlx::query("UPDATE pix.pseudonym_domain SET retired_at = now() WHERE namespace = $1")
        .bind(NAMESPACE)
        .execute(harness.store.pool())
        .await
        .expect("the domain is retired");
    assert!(matches!(
        give(&harness, "H-1", HAD).await,
        Err(ReturnError::Retired)
    ));
    let error = give(&harness, "H-1", HAD).await.expect_err("it is refused");
    assert!(
        !format!("{error} {error:?} {:?}", asked("H-1", HAD)).contains(&HAD.to_string()),
        "no text names the value"
    );
}

/// Asks the route for `value` back for the hospital's patient `number`.
pub(super) async fn posted(harness: &Harness, number: &str, value: &str) -> Answer {
    given_to(harness, (HOSPITAL_DOMAIN, number), value).await
}

/// Asks the route for `value` back for the patient of the record `(system, number)`.
pub(super) async fn given_to(
    harness: &Harness,
    (system, number): (&str, &str),
    value: &str,
) -> Answer {
    post(
        harness,
        "/operator/pseudonyms/return",
        &format!(
            r#"{{"namespace":"{NAMESPACE}","pseudonym":"{value}","system":"{system}","value":"{number}","reason":"the index was restored"}}"#
        ),
    )
    .await
}

#[tokio::test]
async fn the_route_gives_a_pseudonym_back_and_names_the_person_alone() {
    if !e2e_enabled() {
        return;
    }
    let capture = Capture::default();
    let _subscriber = tracing::subscriber::set_default(capture.subscriber());
    let harness = started().await;
    let one = person(
        &harness,
        HOSPITAL_DOMAIN,
        "synthetic-one",
        "Kroonenberg",
        "1971-03-05",
    )
    .await;
    let two = person(
        &harness,
        HOSPITAL_DOMAIN,
        "synthetic-two",
        "Wolderink",
        "1983-11-20",
    )
    .await;
    let value = HAD.to_string();
    let answer = posted(&harness, "synthetic-one", &value).await;
    let given: GivenBack = document(&answer, "the return");
    assert_eq!(one, given.person);
    assert!(given.merge.is_some());
    assert_eq!(1, mint_records(&harness).await, "recorded as a mint is");
    let again = posted(&harness, "synthetic-one", &value).await;
    let repeated: GivenBack = document(&again, "the repeat");
    assert_eq!((given.person, None), (repeated.person, repeated.merge));
    assert_eq!(1, mint_records(&harness).await, "nothing was written");
    assert_eq!(
        1,
        disclosure_records(&harness).await,
        "that the patient has it is told, and recorded"
    );

    let mut answers = vec![answer.body, again.body];
    for (number, pseudonym, status, kind) in [
        (
            "synthetic-two",
            value.as_str(),
            StatusCode::CONFLICT,
            "pseudonym-held",
        ),
        (
            "synthetic-none",
            value.as_str(),
            StatusCode::NOT_FOUND,
            "not-found",
        ),
        (
            "synthetic-two",
            "synthetic",
            StatusCode::BAD_REQUEST,
            "invalid-request",
        ),
    ] {
        let refused = posted(&harness, number, pseudonym).await;
        assert_eq!(status, refused.status, "{}", refused.body);
        assert!(refused.body.contains(kind), "{}", refused.body);
        answers.push(refused.body);
    }
    assert_eq!(
        2,
        disclosure_records(&harness).await,
        "that it is not this patient's is told, and recorded; the other refusals tell nothing"
    );
    let trail: Vec<(String, String, bool, bool)> = sqlx::query_as(
        "SELECT kind, person_id::text, record_id IS NOT NULL, reason = 'the index was restored'
         FROM pix.steward_action WHERE pseudonym_domain_id IS NOT NULL ORDER BY at, id",
    )
    .fetch_all(harness.store.pool())
    .await
    .expect("the trail");
    let resolve = String::from("pseudonym-resolve");
    assert_eq!(
        vec![
            (String::from("pseudonym-return"), one.clone(), true, true),
            (resolve.clone(), one, false, true),
            (resolve, two, false, true),
        ],
        trail,
        "each names the patient asked about and never who holds the pseudonym"
    );
    answers.push(capture.text());
    for text in answers {
        assert!(
            !text.contains(&value) && !text.contains("synthetic-one"),
            "no answer and no log line names a value: {text}"
        );
    }
}

#[tokio::test]
async fn a_number_two_persons_carry_does_not_say_whose_the_pseudonym_is() {
    if !e2e_enabled() {
        return;
    }
    let harness = started().await;
    apart::feed(&harness, apart::HOSPITAL, "Ada", Some(0)).await;
    apart::feed(&harness, apart::LABORATORY, "Ada", Some(0)).await;
    let both = apart::page(&harness, "H-1").await;
    let separated = apart::separate(&harness, &both, 1, "two patients").await;
    assert_eq!(StatusCode::OK, separated.status, "{}", separated.body);
    let answer = post(
        &harness,
        "/operator/pseudonyms/return",
        &format!(
            r#"{{"namespace":"{NAMESPACE}","pseudonym":"{HAD}","system":"{BSN_SYSTEM}","value":"{}","reason":"the index was restored"}}"#,
            bsn(0).expose()
        ),
    )
    .await;
    assert_eq!(StatusCode::CONFLICT, answer.status, "{}", answer.body);
    assert!(answer.body.contains("several-persons"), "{}", answer.body);
}

/// Gives `value` back to the patient with the synthetic BSN at 0, and returns
/// the record its action names.
async fn by_bsn(harness: &Harness, value: Uuid) -> Result<Option<Uuid>, ReturnError> {
    let context = Context {
        actor: String::from("synthetic-steward"),
        channel: Channel::Fhir,
        request_id: None,
        zone: None,
    };
    let asked = Asked {
        system: BSN_SYSTEM.to_owned(),
        number: bsn(0).expose().to_owned(),
        ..asked("", value)
    };
    let (transaction, given) = returned::give(&harness.store, &asked, &context).await?;
    transaction.commit().await.expect("the return commits");
    let record = sqlx::query_scalar(
        "SELECT record_id FROM pix.steward_action WHERE kind = 'pseudonym-return' AND merge_id = $1",
    )
    .bind(given.merge)
    .fetch_one(harness.store.pool())
    .await
    .expect("the action");
    Ok(record)
}

#[tokio::test]
async fn the_action_names_the_one_record_that_carries_the_number() {
    if !e2e_enabled() {
        return;
    }
    let harness = started().await;
    apart::feed(&harness, apart::HOSPITAL, "Ada", Some(0)).await;
    let hospital: Uuid =
        sqlx::query_scalar("SELECT id FROM pix.source_record WHERE identifier_value = 'H-1'")
            .fetch_one(harness.store.pool())
            .await
            .expect("the record");
    assert_eq!(
        Some(hospital),
        by_bsn(&harness, HAD).await.expect("it is given back")
    );
    apart::feed(&harness, apart::LABORATORY, "Ada", Some(0)).await;
    assert_eq!(
        None,
        by_bsn(&harness, OTHER).await.expect("it is given back"),
        "two records carry it, so neither brought the pseudonym"
    );
}

#[tokio::test]
async fn a_number_many_persons_held_does_not_say_whose_the_pseudonym_is() {
    if !e2e_enabled() {
        return;
    }
    let harness = started().await;
    apart::feed(&harness, apart::HOSPITAL, "Ada", Some(0)).await;
    sqlx::query(
        "INSERT INTO pix.shared_number
             (domain_id, identifier_hmac, identifier_sealed, identifier_value, key_id)
         SELECT c.domain_id, c.identifier_hmac, c.identifier_sealed, c.identifier_value, c.key_id
         FROM pix.carried_identifier c JOIN pix.identifier_domain d ON d.id = c.domain_id
         WHERE d.system = $1",
    )
    .bind(BSN_SYSTEM)
    .execute(harness.store.pool())
    .await
    .expect("the number is written down");
    assert!(matches!(
        by_bsn(&harness, HAD).await,
        Err(ReturnError::SeveralPatients)
    ));
    assert_eq!(0, held(&harness).await);
}

/// Runs the command over `text`, and returns what it printed and how many
/// lines it refused.
async fn command(harness: &Harness, text: &str, apply: bool) -> (Vec<String>, usize) {
    let mut said = Vec::new();
    let refused = give_back::run(
        &harness.store,
        &harness.public_base_url,
        List::parse(text).expect("the list reads"),
        &Order::new("synthetic-steward", "the index was restored", apply).expect("an order"),
        &mut |line| said.push(line),
    )
    .await
    .expect("the command runs");
    (said, refused)
}

/// A line of the list: `value` for the patient `number` of `system`.
fn line(system: &str, number: &str, value: Uuid) -> String {
    format!(
        r#"{{"namespace":"{NAMESPACE}","pseudonym":"{value}","system":"{system}","value":"{number}"}}"#
    )
}

/// Two patients: `synthetic-one` of the hospital, and `synthetic-two` of the
/// laboratory.
async fn two_patients(harness: &Harness) -> (String, String) {
    let one = person(
        harness,
        HOSPITAL_DOMAIN,
        "synthetic-one",
        "Kroonenberg",
        "1971-03-05",
    )
    .await;
    let two = person(
        harness,
        LABORATORY_DOMAIN,
        "synthetic-two",
        "Wolderink",
        "1983-11-20",
    )
    .await;
    (one, two)
}

#[tokio::test]
async fn the_command_checks_first_writes_when_told_and_can_run_again() {
    if !e2e_enabled() {
        return;
    }
    let harness = started().await;
    let (one, two) = two_patients(&harness).await;
    let third = Uuid::from_u128(0x5f0c_2a9e_0000_4000_8000_0000_0000_1282);
    let list = [
        line(HOSPITAL_DOMAIN, "synthetic-one", HAD),
        line(LABORATORY_DOMAIN, "synthetic-two", OTHER),
        line(HOSPITAL_DOMAIN, "synthetic-none", third),
    ]
    .join("\n");

    let (checked, refused) = command(&harness, &list, false).await;
    assert_eq!(1, refused);
    assert_eq!(format!("1\twould be given back\t{one}\t-"), checked[1]);
    assert_eq!(format!("2\twould be given back\t{two}\t-"), checked[2]);
    assert_eq!(
        "3\trefused: no patient has this identifier\t-\t-",
        checked[3]
    );
    assert_eq!(
        (0, 0),
        (held(&harness).await, mint_records(&harness).await),
        "a check writes nothing"
    );

    let (given, refused) = command(&harness, &list, true).await;
    assert_eq!(1, refused);
    assert!(given[1].starts_with(&format!("1\tgiven back\t{one}\t")));
    assert!(given[2].starts_with(&format!("2\tgiven back\t{two}\t")));
    assert_eq!(checked[3], given[3]);
    assert_eq!((2, 2), (held(&harness).await, mint_records(&harness).await));

    let (again, _) = command(&harness, &list, true).await;
    assert_eq!(format!("1\talready there\t{one}\t-"), again[1]);
    assert_eq!(2, held(&harness).await, "a second run writes nothing");
    let said = [checked, given, again].concat().join("\n");
    for secret in [
        HAD.to_string(),
        OTHER.to_string(),
        String::from("synthetic-"),
    ] {
        assert!(!said.contains(&secret), "the output names no value");
    }
}

#[tokio::test]
async fn a_pseudonym_the_list_gives_two_patients_goes_to_neither() {
    if !e2e_enabled() {
        return;
    }
    let harness = started().await;
    two_patients(&harness).await;
    let list = [
        line(HOSPITAL_DOMAIN, "synthetic-one", HAD),
        line(LABORATORY_DOMAIN, "synthetic-two", HAD),
    ]
    .join("\n");
    let why = "refused: lines 1, 2 do not agree whose this pseudonym is\t-\t-";
    for apply in [false, true] {
        let (said, refused) = command(&harness, &list, apply).await;
        assert_eq!(2, refused);
        assert_eq!([format!("1\t{why}"), format!("2\t{why}")], said[1..]);
    }
    assert_eq!((0, 0), (held(&harness).await, mint_records(&harness).await));
}

#[tokio::test]
async fn a_patient_the_list_gives_two_pseudonyms_gets_no_second_one() {
    if !e2e_enabled() {
        return;
    }
    let harness = started().await;
    two_patients(&harness).await;
    let list = [
        line(HOSPITAL_DOMAIN, "synthetic-one", HAD),
        line(HOSPITAL_DOMAIN, "synthetic-one", OTHER),
    ]
    .join("\n");
    let why = "refused: lines 1, 2 give this patient more than one pseudonym\t-\t-";
    let expected = [format!("1\t{why}"), format!("2\t{why}")];
    for apply in [false, true] {
        let (said, refused) = command(&harness, &list, apply).await;
        assert_eq!((2, 0), (refused, held(&harness).await));
        assert_eq!(expected, said[1..]);
    }
    give(&harness, "synthetic-one", HAD)
        .await
        .expect("a steward gives the first by hand");
    let (said, _) = command(&harness, &list, true).await;
    assert_eq!(expected, said[1..], "one that is there counts too");
    assert_eq!(1, held(&harness).await);
}

#[tokio::test]
async fn the_command_says_when_the_patient_has_another_pseudonym_already() {
    if !e2e_enabled() {
        return;
    }
    let harness = started().await;
    let (one, _two) = two_patients(&harness).await;
    answered(&harness, "synthetic-one").await;
    let list = line(HOSPITAL_DOMAIN, "synthetic-one", HAD);
    let (checked, _) = command(&harness, &list, false).await;
    assert_eq!(
        format!("1\twould be given back beside another\t{one}\t-"),
        checked[1]
    );
    let (given, _) = command(&harness, &list, true).await;
    assert!(given[1].starts_with(&format!("1\tgiven back beside another\t{one}\t")));
}
