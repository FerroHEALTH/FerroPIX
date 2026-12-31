// SPDX-FileCopyrightText: Cadasto B.V.
// SPDX-License-Identifier: BUSL-1.1

//! A message about another person under a number a hospital gives itself, one of a `local`
//! domain, behind `FERROPIX_E2E`, over ITI-104 and over ITI-8 (#1428). No specification governs
//! this: our own design. Every name, date and identifier is synthetic.

use ferropix_testkit::containers::e2e_enabled;

use super::fed_message::{FACES, Face, ILSE, MIRA, Message, Sent};

/// Holds that `next` is refused over `face` under the number of Mira, who stays.
async fn refused_beside_mira(face: Face, next: Message) {
    let mira = MIRA.local();
    let mut sent = Sent::start(face).await;
    sent.taken(mira, &[]).await;
    sent.refused(next.local()).await;
    sent.has(mira, 1).await;
}

#[tokio::test]
async fn another_given_name_and_birth_date_is_another_person() {
    if !e2e_enabled() {
        return;
    }
    refused_beside_mira(Face::Fhir, MIRA.given("Ilse").born("1950-11-30")).await;
}

#[tokio::test]
async fn in_iti_8_another_given_name_and_birth_date_is_another_person() {
    if !e2e_enabled() {
        return;
    }
    refused_beside_mira(Face::V2, MIRA.given("Ilse").born("1950-11-30")).await;
}

#[tokio::test]
async fn another_name_and_birth_date_is_another_person() {
    if !e2e_enabled() {
        return;
    }
    refused_beside_mira(Face::Fhir, ILSE).await;
}

#[tokio::test]
async fn in_iti_8_another_name_and_birth_date_is_another_person() {
    if !e2e_enabled() {
        return;
    }
    refused_beside_mira(Face::V2, ILSE).await;
}

#[tokio::test]
async fn another_family_name_and_birth_date_is_stored_and_told() {
    if !e2e_enabled() {
        return;
    }
    for face in FACES {
        let mut sent = Sent::start(face).await;
        sent.taken(MIRA.local(), &[]).await;
        let other = MIRA.family("Verschuur").born("1950-11-30").local();
        sent.taken(other, &["name", "birth date"]).await;
        sent.has(other, 1).await;
    }
}

#[tokio::test]
async fn one_correction_at_a_time_is_taken() {
    if !e2e_enabled() {
        return;
    }
    for face in FACES {
        let mut sent = Sent::start(face).await;
        sent.taken(MIRA.local(), &[]).await;
        sent.taken(MIRA.family("Verschuur").local(), &[]).await;
        sent.taken(MIRA.local(), &[]).await;
        sent.taken(MIRA.born("1950-01-20").local(), &[]).await;
        // Both are put right in two messages, the name first.
        sent.taken(MIRA.local(), &[]).await;
        sent.taken(MIRA.given("Ilse").local(), &["name"]).await;
        let right = MIRA.given("Ilse").born("1950-11-30").local();
        sent.taken(right, &[]).await;
        sent.has(right, 1).await;
    }
}

#[tokio::test]
async fn a_child_gets_a_name_and_a_corrected_birth_date_in_one_message() {
    if !e2e_enabled() {
        return;
    }
    for face in FACES {
        let mut sent = Sent::start(face).await;
        let unnamed = MIRA.given("Baby girl").born("2026-10-20").named("temp");
        sent.taken(unnamed.local(), &[]).await;
        let mirabel = MIRA.given("Mirabel").born("2026-10-19").local();
        sent.taken(mirabel, &["name", "birth date"]).await;
        sent.has(mirabel, 1).await;
    }
}

#[tokio::test]
async fn an_unknown_patient_gets_their_name_and_birth_date_in_one_message() {
    if !e2e_enabled() {
        return;
    }
    for face in FACES {
        let mut sent = Sent::start(face).await;
        // An emergency department estimates the birth date.
        let unknown = MIRA.given("Unknown").born("1960-01-01").named("temp");
        sent.taken(unknown.local(), &[]).await;
        sent.taken(ILSE.local(), &["name", "birth date"]).await;
        sent.has(ILSE.local(), 1).await;
        // From then on another person is refused.
        sent.refused(MIRA.local()).await;
    }
}
