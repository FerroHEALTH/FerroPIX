// SPDX-FileCopyrightText: Cadasto B.V.
// SPDX-License-Identifier: BUSL-1.1

//! The code beside the text of a refused message, over ITI-104 and over ITI-8, and what
//! the `CapabilityStatement` states of the patient who has a number, behind `FERROPIX_E2E`
//! (#1453). No specification governs either: our own design. Every name, date and
//! identifier is synthetic.

use ferropix_testkit::containers::e2e_enabled;
use http::StatusCode;

use super::fed_message::{FACES, ILSE, MIRA, Sent};
use super::operator::get;
use super::waiting_person::{another, asked, one};

#[tokio::test]
async fn a_message_kept_for_a_steward_says_so_by_a_code_each_time_it_is_sent() {
    if !e2e_enabled() {
        return;
    }
    for face in FACES {
        let mut sent = Sent::start(face).await;
        sent.taken(MIRA.local(), &[]).await;
        for _ in 0..2 {
            sent.refused_for(ILSE.local(), "kept-for-data-steward")
                .await;
        }
        let answered = one(&sent, &asked(&sent, 1).await).await;
        assert_eq!(StatusCode::OK, answered.status, "{}", answered.body);
        sent.taken(ILSE.local(), &[]).await;
    }
}

#[tokio::test]
async fn a_message_of_whom_a_steward_said_another_patient_says_so_by_a_code() {
    if !e2e_enabled() {
        return;
    }
    for face in FACES {
        let mut sent = Sent::start(face).await;
        sent.taken(MIRA.local(), &[]).await;
        sent.refused_for(ILSE.local(), "kept-for-data-steward")
            .await;
        another(&sent, &asked(&sent, 1).await).await;
        sent.refused_for(ILSE.local(), "said-another-patient").await;
    }
}

#[tokio::test]
async fn what_the_statement_says_holds_in_each_kind_of_domain() {
    if !e2e_enabled() {
        return;
    }
    for face in FACES {
        let mut sent = Sent::start(face).await;
        let statement = get(sent.pix(), "/fhir/metadata").await;
        assert!(
            statement.body.contains(
                r#"{"url":"https://ferropix.eu/fhir/StructureDefinition/number-holder-kept","valueBoolean":true}"#
            ),
            "{}",
            statement.body
        );
        for (held, other, code) in [
            (MIRA, ILSE, "another-patient"),
            (MIRA.local(), ILSE.local(), "kept-for-data-steward"),
        ] {
            sent.taken(held, &[]).await;
            sent.refused_for(other, code).await;
        }
    }
}
