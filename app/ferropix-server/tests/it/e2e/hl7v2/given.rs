// SPDX-FileCopyrightText: Cadasto B.V.
// SPDX-License-Identifier: BUSL-1.1

//! Whose an identifier is after an ADT^A40 gave it to the surviving patient
//! (#1321, #1326), in each order of merge, repeat, undo and A08. ITI TF-2
//! §3.8.4.2.3 replaces the references to MRG-1 by PID-3, §3.8.4.2.2.4 makes
//! PID-3 the survivor's, and the undo is our own design.

use ferropix_server::hl7v2::cursor::Cursors;
use ferropix_testkit::containers::e2e_enabled;
use ferropix_testkit::synthetic::{FAMILY_NAMES, GIVEN_NAMES, HOSPITAL_DOMAIN, LABORATORY_DOMAIN};
use http::StatusCode;

use super::super::BSN_SYSTEM;
use super::super::apart::{LABORATORY, called_two_patients, feed};
use super::super::decisions::{fed, patient};
use super::super::pixm::carrying;
use super::super::undone::{merge_of, owner, undo};
use super::left_out::{a40, has_bsn, told, two, warning};
use super::{V2, adt, bsn, bsn_cx, code};

/// `message` with its event at `time` of the day of [`adt`]'s, `HHMMSS`.
fn at(time: &str, message: &str) -> String {
    message.replace("EVN||20261025100000", &format!("EVN||20261025{time}"))
}

/// Sends `message`, which is taken, and returns its warnings.
async fn taken(v2: &V2, message: &str) -> Vec<[String; 3]> {
    let answer = v2.send(message).await;
    assert_eq!(code(&answer), "AA", "{answer}");
    told(&answer)
}

/// The person the BSN at `index` finds, none when it finds nobody.
async fn who(v2: &V2, index: usize) -> Vec<String> {
    let answer = v2.pix.pix_get(BSN_SYSTEM, &bsn(index), &[]).await;
    if answer.status == StatusCode::OK {
        answer.target_ids()
    } else {
        Vec::new()
    }
}

/// How many identifiers the patients in use hold that merges gave them.
async fn given(v2: &V2) -> i64 {
    v2.count(
        "identifier_given g JOIN pix.source_record r
         ON r.id = g.record_id AND r.head_version = g.version WHERE r.active",
    )
    .await
}

/// Undoes the latest merge of the person `merged`.
async fn undone(v2: &V2, merged: &[String]) {
    let merge = merge_of(&v2.pix, merged[0].trim_start_matches("Patient/")).await;
    assert_eq!(1, undo(&v2.pix, &merge).await);
}

/// The persons of H-1, of H-2 with the numbers `beside`, and of H-3.
async fn three(v2: &V2, beside: &str) -> [Vec<String>; 3] {
    two(v2, beside).await;
    let third = adt("A01", "T-3", "H-3^^^HOSP", 5, "19900615");
    assert_eq!(Vec::<[String; 3]>::new(), taken(v2, &third).await);
    let persons = [
        owner(&v2.pix, HOSPITAL_DOMAIN, "H-1").await,
        owner(&v2.pix, HOSPITAL_DOMAIN, "H-2").await,
        owner(&v2.pix, HOSPITAL_DOMAIN, "H-3").await,
    ];
    assert_ne!(persons[0], persons[1]);
    assert_ne!(persons[0], persons[2]);
    assert_ne!(persons[1], persons[2]);
    persons
}

#[tokio::test]
async fn a_number_only_the_merged_patient_had_finds_the_survivor_until_the_undo() {
    if !e2e_enabled() {
        return;
    }
    let v2 = Box::pin(V2::start(Cursors::default())).await;
    let [one, other, _] = three(&v2, &format!("~{}", bsn_cx(5))).await;
    let warnings = taken(&v2, &a40("A-1", "H-1^^^HOSP", "H-2^^^HOSP")).await;
    assert_eq!(Vec::<[String; 3]>::new(), warnings);
    assert_eq!(one, who(&v2, 5).await);
    assert!(has_bsn(&v2, "H-1", 5).await);
    undone(&v2, &other).await;
    assert_eq!(other, who(&v2, 5).await);
    assert!(!has_bsn(&v2, "H-1", 5).await);
}

#[tokio::test]
async fn two_merges_into_one_patient_undone_leave_it_none_of_their_numbers() {
    if !e2e_enabled() {
        return;
    }
    let v2 = Box::pin(V2::start(Cursors::default())).await;
    let [one, other, third] = three(&v2, &format!("~{}", bsn_cx(5))).await;
    let first = format!("H-1^^^HOSP~{}", bsn_cx(5));
    taken(&v2, &a40("B-1", &first, "H-2^^^HOSP")).await;
    taken(&v2, &a40("B-2", "H-1^^^HOSP~L-7^^^LAB", "H-3^^^HOSP")).await;
    assert_eq!(2, given(&v2).await);
    undone(&v2, &third).await;
    assert_eq!(1, given(&v2).await);
    assert_eq!(one, who(&v2, 5).await, "the first merge stands");
    undone(&v2, &other).await;
    assert_eq!(0, given(&v2).await);
    assert_eq!(other, who(&v2, 5).await);
    assert!(!has_bsn(&v2, "H-1", 5).await);
}

#[tokio::test]
async fn a_number_two_merges_state_stays_until_both_are_undone() {
    if !e2e_enabled() {
        return;
    }
    let v2 = Box::pin(V2::start(Cursors::default())).await;
    let [one, other, third] = three(&v2, "").await;
    let pid3 = format!("H-1^^^HOSP~{}", bsn_cx(5));
    taken(&v2, &a40("C-1", "H-1^^^HOSP", "H-2^^^HOSP")).await;
    taken(&v2, &a40("C-2", &pid3, "H-3^^^HOSP")).await;
    let repeated = taken(&v2, &a40("C-3", &pid3, "H-2^^^HOSP")).await;
    assert_eq!(Vec::<[String; 3]>::new(), repeated);
    undone(&v2, &third).await;
    assert_eq!(one, who(&v2, 5).await, "the first merge states it too");
    undone(&v2, &other).await;
    assert_eq!(Vec::<String>::new(), who(&v2, 5).await);
}

#[tokio::test]
async fn a_number_a_repeated_a40_adds_goes_with_the_undo_of_its_merge() {
    if !e2e_enabled() {
        return;
    }
    let v2 = Box::pin(V2::start(Cursors::default())).await;
    let [one, other, _] = three(&v2, "").await;
    taken(&v2, &a40("D-1", "H-1^^^HOSP~L-7^^^LAB", "H-2^^^HOSP")).await;
    let pid3 = format!("H-1^^^HOSP~L-7^^^LAB~{}", bsn_cx(5));
    let warnings = taken(&v2, &a40("D-2", &pid3, "H-2^^^HOSP")).await;
    assert_eq!(Vec::<[String; 3]>::new(), warnings);
    assert_eq!(one, who(&v2, 5).await);
    assert_eq!(2, given(&v2).await);
    undone(&v2, &other).await;
    assert_eq!(0, given(&v2).await);
    assert_eq!(Vec::<String>::new(), who(&v2, 5).await);
}

#[tokio::test]
async fn an_a08_that_lists_the_number_between_two_merges_makes_it_the_patient_s() {
    if !e2e_enabled() {
        return;
    }
    let v2 = Box::pin(V2::start(Cursors::default())).await;
    let [one, other, third] = three(&v2, "").await;
    let pid3 = format!("H-1^^^HOSP~{}", bsn_cx(5));
    taken(&v2, &a40("E-1", &pid3, "H-2^^^HOSP")).await;
    let listed = taken(&v2, &adt("A08", "E-2", &pid3, 0, "19800229")).await;
    assert_eq!(Vec::<[String; 3]>::new(), listed);
    taken(&v2, &a40("E-3", &pid3, "H-3^^^HOSP")).await;
    assert_eq!(0, given(&v2).await);
    undone(&v2, &third).await;
    undone(&v2, &other).await;
    assert_eq!(one, who(&v2, 5).await);
}

#[tokio::test]
async fn an_a08_that_leaves_a_given_number_out_is_told_so() {
    if !e2e_enabled() {
        return;
    }
    let v2 = Box::pin(V2::start(Cursors::default())).await;
    let [_, other, _] = three(&v2, &format!("~{}", bsn_cx(5))).await;
    taken(&v2, &a40("F-1", "H-1^^^HOSP", "H-2^^^HOSP")).await;
    let short = |control| at("120000", &adt("A08", control, "H-1^^^HOSP", 0, "19800229"));
    assert_eq!(
        vec![warning("PID^1^3", "0")],
        taken(&v2, &short("F-2")).await
    );
    assert_eq!(Vec::<String>::new(), who(&v2, 5).await);
    let next = taken(&v2, &short("F-3")).await;
    assert_eq!(Vec::<[String; 3]>::new(), next, "it is told once");
    undone(&v2, &other).await;
    assert_eq!(other, who(&v2, 5).await);
}

#[tokio::test]
async fn an_a08_older_than_the_merge_leaves_the_given_number_and_its_undo() {
    if !e2e_enabled() {
        return;
    }
    let v2 = Box::pin(V2::start(Cursors::default())).await;
    let [one, other, _] = three(&v2, &format!("~{}", bsn_cx(5))).await;
    taken(&v2, &at("110000", &a40("G-1", "H-1^^^HOSP", "H-2^^^HOSP"))).await;
    let old = adt("A08", "G-2", "H-1^^^HOSP~L-1^^^LAB", 0, "19800229");
    let warnings = taken(&v2, &at("103000", &old)).await;
    assert_eq!(Vec::<[String; 3]>::new(), warnings);
    assert_eq!(one, who(&v2, 5).await);
    let held = "carried_identifier c JOIN pix.source_record r
                ON r.id = c.record_id AND r.head_version = c.version WHERE r.active";
    assert_eq!(4, v2.count(held).await, "H-1, L-1, the BSN and H-3");
    undone(&v2, &other).await;
    assert_eq!(other, who(&v2, 5).await);
    assert!(!has_bsn(&v2, "H-1", 5).await);
    assert_eq!(5, v2.count(held).await, "H-1 and L-1, H-2 and its BSN, H-3");
}

#[tokio::test]
async fn an_a08_older_than_the_merge_that_lists_the_number_makes_it_the_patient_s() {
    if !e2e_enabled() {
        return;
    }
    let v2 = Box::pin(V2::start(Cursors::default())).await;
    let [one, other, _] = three(&v2, "").await;
    let pid3 = format!("H-1^^^HOSP~{}", bsn_cx(5));
    taken(&v2, &at("110000", &a40("I-1", &pid3, "H-2^^^HOSP"))).await;
    let old = adt("A08", "I-2", &pid3, 0, "19800229");
    taken(&v2, &at("103000", &old)).await;
    assert_eq!(0, given(&v2).await);
    undone(&v2, &other).await;
    assert_eq!(one, who(&v2, 5).await);
}

#[tokio::test]
async fn an_a08_older_than_the_merge_with_another_bsn_keeps_its_own_and_is_told() {
    if !e2e_enabled() {
        return;
    }
    let v2 = Box::pin(V2::start(Cursors::default())).await;
    let [one, _, _] = three(&v2, "").await;
    let pid3 = format!("H-1^^^HOSP~{}", bsn_cx(5));
    taken(&v2, &at("110000", &a40("J-1", &pid3, "H-2^^^HOSP"))).await;
    let other = format!("H-1^^^HOSP~{}", bsn_cx(6));
    let old = adt("A08", "J-2", &other, 0, "19800229");
    assert_eq!(
        vec![warning("PID^1^3", "0")],
        taken(&v2, &at("103000", &old)).await
    );
    assert_eq!(one, who(&v2, 6).await);
    assert_eq!(Vec::<String>::new(), who(&v2, 5).await);
}

#[tokio::test]
async fn an_a40_with_two_numbers_where_a_person_has_one_gives_neither_and_says_so() {
    if !e2e_enabled() {
        return;
    }
    let v2 = Box::pin(V2::start(Cursors::default())).await;
    three(&v2, "").await;
    let pid3 = format!("H-1^^^HOSP~{}~{}", bsn_cx(5), bsn_cx(6));
    assert_eq!(
        vec![warning("PID^1^3^2", "0"), warning("PID^1^3^3", "0")],
        taken(&v2, &a40("K-1", &pid3, "H-2^^^HOSP")).await
    );
    assert_eq!(0, given(&v2).await);
    for index in [5, 6] {
        assert_eq!(Vec::<String>::new(), who(&v2, index).await);
    }
}

#[tokio::test]
async fn the_number_an_a40_states_is_believed_before_the_merged_patient_s() {
    if !e2e_enabled() {
        return;
    }
    let v2 = Box::pin(V2::start(Cursors::default())).await;
    let [one, other, _] = three(&v2, &format!("~{}", bsn_cx(6))).await;
    let pid3 = format!("H-1^^^HOSP~{}", bsn_cx(5));
    assert_eq!(
        vec![warning("MRG^1^1", "0")],
        taken(&v2, &a40("N-1", &pid3, "H-2^^^HOSP")).await
    );
    assert_eq!(one, who(&v2, 5).await);
    assert_eq!(Vec::<String>::new(), who(&v2, 6).await);
    undone(&v2, &other).await;
    assert_eq!(Vec::<String>::new(), who(&v2, 5).await);
    assert_eq!(other, who(&v2, 6).await);
}

#[tokio::test]
async fn a_merge_back_is_refused_until_the_first_is_undone() {
    if !e2e_enabled() {
        return;
    }
    let v2 = Box::pin(V2::start(Cursors::default())).await;
    let [one, other, _] = three(&v2, &format!("~{}", bsn_cx(5))).await;
    taken(&v2, &a40("O-1", "H-1^^^HOSP", "H-2^^^HOSP")).await;
    let back = v2.send(&a40("O-2", "H-2^^^HOSP", "H-1^^^HOSP")).await;
    assert_eq!(code(&back), "AE", "{back}");
    assert_eq!(one, who(&v2, 5).await, "nothing moved");
    undone(&v2, &other).await;
    taken(&v2, &a40("O-3", "H-2^^^HOSP", "H-1^^^HOSP")).await;
    assert_eq!(other, owner(&v2.pix, HOSPITAL_DOMAIN, "H-1").await);
    assert_eq!(other, who(&v2, 5).await);
}

#[tokio::test]
async fn a_second_number_where_another_record_of_the_patient_has_one_is_told() {
    if !e2e_enabled() {
        return;
    }
    let v2 = Box::pin(V2::start(Cursors::default())).await;
    let whole = format!("H-1^^^HOSP~{}", bsn_cx(5));
    taken(&v2, &adt("A01", "P-1", &whole, 0, "19800229")).await;
    let laboratory = patient(
        LABORATORY_DOMAIN,
        "L-1",
        FAMILY_NAMES[0],
        GIVEN_NAMES[0],
        "1980-02-29",
    );
    let laboratory = carrying(&laboratory, BSN_SYSTEM, &bsn(5));
    fed(&v2.pix, LABORATORY_DOMAIN, "L-1", &laboratory).await;
    let one = owner(&v2.pix, HOSPITAL_DOMAIN, "H-1").await;
    assert_eq!(one, owner(&v2.pix, LABORATORY_DOMAIN, "L-1").await);
    taken(&v2, &adt("A08", "P-2", "H-1^^^HOSP", 0, "19800229")).await;
    let second = format!("H-2^^^HOSP~{}", bsn_cx(6));
    taken(&v2, &adt("A01", "P-3", &second, 3, "19700101")).await;
    let other = owner(&v2.pix, HOSPITAL_DOMAIN, "H-2").await;
    assert_eq!(
        vec![warning("MRG^1^1", "0")],
        taken(&v2, &a40("P-4", "H-1^^^HOSP", "H-2^^^HOSP")).await
    );
    assert!(has_bsn(&v2, "H-1", 5).await);
    assert!(!has_bsn(&v2, "H-1", 6).await);
    undone(&v2, &other).await;
    assert_eq!(other, who(&v2, 6).await);
}

#[tokio::test]
async fn an_a40_joins_no_third_patient_a_steward_called_another() {
    if !e2e_enabled() {
        return;
    }
    let v2 = Box::pin(V2::start(Cursors::default())).await;
    called_two_patients(&v2.pix).await;
    feed(&v2.pix, (HOSPITAL_DOMAIN, "H-9"), "Ada", None).await;
    taken(&v2, &a40("R-1", "H-9^^^HOSP", "H-1^^^HOSP")).await;
    assert!(has_bsn(&v2, "H-9", 0).await, "the number went along");
    let third = owner(&v2.pix, LABORATORY_DOMAIN, "L-1").await;
    assert_ne!(third, owner(&v2.pix, HOSPITAL_DOMAIN, "H-9").await);
    feed(&v2.pix, LABORATORY, "Ada", Some(0)).await;
    assert_ne!(third, owner(&v2.pix, HOSPITAL_DOMAIN, "H-9").await);
}
