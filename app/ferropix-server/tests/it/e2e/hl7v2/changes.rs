// SPDX-FileCopyrightText: Cadasto B.V.
// SPDX-License-Identifier: BUSL-1.1

//! What an ITI-8 message changes of a patient (#1275).
//!
//! HL7 v2.4 §2.7: an omitted value stays and one sent as `""` is deleted. The
//! messages count in the order of their EVN-2, which no specification governs:
//! our own design. An ITI-104 revision states the whole patient.
use ferropix_server::hl7v2::cursor::Cursors;
use ferropix_testkit::containers::e2e_enabled;
use ferropix_testkit::synthetic::{FAMILY_NAMES, GIVEN_NAMES, HOSPITAL_DOMAIN, LABORATORY_DOMAIN};
use http::{Method, StatusCode};
use serde_json::{Value, json};

use super::{BSN_SYSTEM, V2, bsn, bsn_cx, code, errors, msh, pdq_query, segments};

/// The time of a death, as PID-29 and as FHIR write it.
const DIED: &str = "20261220041000+0000";
const DIED_FHIR: &str = "2026-12-20T04:10:00+00:00";

/// The PID fields after PID-6 a case sets: each position with its text.
type Fields<'a> = &'a [(usize, &'a str)];

/// An ADT message of `event` recorded at `recorded` from the hospital, on its
/// H-1 of the synthetic name at `name`, with `fields`.
fn told(event: &str, control: &str, recorded: &str, name: usize, fields: Fields<'_>) -> String {
    let mut pid = vec![String::new(); 40];
    pid[0] = String::from("1");
    pid[2] = String::from("H-1^^^HOSP");
    pid[4] = format!("{}^{}^^^^^L", FAMILY_NAMES[name], GIVEN_NAMES[name]);
    for (position, text) in fields {
        pid[position - 1] = (*text).to_owned();
    }
    format!(
        "{}\rEVN||{recorded}\rPID|{}\rPV1|1|O\r",
        msh("ADT", "EAST", &format!("ADT^{event}^ADT_A01"), control),
        pid.join("|").trim_end_matches('|')
    )
}

/// Sends `message`, which the face accepts.
async fn accepted(v2: &V2, message: &str) {
    let answer = v2.send(message).await;
    assert_eq!(code(&answer), "AA", "{answer}");
}

/// The demographics the current version of `value` in `system` holds.
async fn held(v2: &V2, system: &str, value: &str) -> Value {
    let text: String = sqlx::query_scalar(
        "SELECT v.demographics::text FROM pix.source_record r
         JOIN pix.identifier_domain d ON d.id = r.domain_id
         JOIN pix.source_record_version v ON v.record_id = r.id AND v.version = r.head_version
         WHERE d.system = $1 AND r.identifier_value = $2",
    )
    .bind(system)
    .bind(value)
    .fetch_one(v2.pix.store.pool())
    .await
    .expect("the record reads");
    serde_json::from_str(&text).expect("JSON")
}

/// The hospital's own version of H-1.
async fn hospital(v2: &V2) -> Value {
    held(v2, HOSPITAL_DOMAIN, "H-1").await
}

/// The Patient ITI-78 answers for the hospital's H-1.
async fn iti_78(v2: &V2) -> Value {
    let answer = v2
        .pix
        .send(
            Method::GET,
            &format!(
                "/fhir/Patient?{}",
                super::super::feeds::condition(HOSPITAL_DOMAIN, "H-1")
            ),
            Some(&v2.pix.consumer()),
            &[],
            None,
        )
        .await;
    assert_eq!(answer.status, StatusCode::OK, "{}", answer.body);
    answer.json()["entry"][0]["resource"].clone()
}

/// The PID-7, PID-8 and PID-29 ITI-21 answers for the hospital's H-1.
async fn iti_21(v2: &V2, control: &str) -> [String; 3] {
    let query = pdq_query(
        control,
        control,
        "@PID.3.1^H-1~@PID.3.4.1^HOSP",
        "",
        "",
        None,
    );
    let answer = v2.send(&query).await;
    let pid: Vec<&str> = segments(&answer)
        .into_iter()
        .find(|segment| segment.starts_with("PID|"))
        .unwrap_or_else(|| panic!("no PID in {answer}"))
        .split('|')
        .collect();
    [7, 8, 29].map(|field| pid.get(field).copied().unwrap_or_default().to_owned())
}

/// The family name `demographics` states first.
fn family(demographics: &Value) -> &str {
    demographics["name"][0]["family"]
        .as_str()
        .unwrap_or_default()
}

#[tokio::test]
async fn a_field_left_empty_keeps_the_death_the_birth_date_and_the_sex() {
    if !e2e_enabled() {
        return;
    }
    let v2 = Box::pin(V2::start(Cursors::default())).await;
    let whole = told(
        "A01",
        "K-1",
        "20261220100000",
        0,
        &[(7, "19610412"), (8, "F"), (29, DIED), (30, "Y")],
    );
    accepted(&v2, &whole).await;
    let before = iti_21(&v2, "K-2").await;
    assert_eq!("19610412", before[0]);
    assert_eq!("F", before[1]);
    assert!(before[2].starts_with("20261220"), "{before:?}");
    accepted(&v2, &told("A08", "K-3", "20261221100000", 0, &[])).await;
    let patient = iti_78(&v2).await;
    assert_eq!(DIED_FHIR, patient["deceasedDateTime"], "{patient}");
    assert_eq!("1961-04-12", patient["birthDate"]);
    assert_eq!("female", patient["gender"]);
    assert_eq!(before, iti_21(&v2, "K-4").await);
}

#[tokio::test]
async fn a_null_value_deletes_the_field_it_stands_in() {
    if !e2e_enabled() {
        return;
    }
    let v2 = Box::pin(V2::start(Cursors::default())).await;
    let whole = &[(7, "19610412"), (8, "F"), (29, DIED)];
    accepted(&v2, &told("A01", "N-1", "20261220100000", 0, whole)).await;
    for (position, element, control) in [
        (29, "deceasedDateTime", "N-2"),
        (7, "birthDate", "N-3"),
        (8, "gender", "N-4"),
    ] {
        assert!(!hospital(&v2).await[element].is_null(), "{element}");
        let deletes = told("A08", control, "20261221100000", 0, &[(position, "\"\"")]);
        accepted(&v2, &deletes).await;
        let after = hospital(&v2).await;
        assert!(after[element].is_null(), "{element}: {after}");
    }
    assert_eq!(FAMILY_NAMES[0], family(&hospital(&v2).await));
}

#[tokio::test]
async fn a_death_denied_ends_and_one_confirmed_keeps_its_time() {
    if !e2e_enabled() {
        return;
    }
    let v2 = Box::pin(V2::start(Cursors::default())).await;
    accepted(&v2, &told("A01", "E-1", "20261220100000", 0, &[(29, DIED)])).await;
    accepted(&v2, &told("A08", "E-2", "20261221100000", 0, &[(30, "Y")])).await;
    assert_eq!(DIED_FHIR, hospital(&v2).await["deceasedDateTime"]);
    accepted(&v2, &told("A08", "E-3", "20261222100000", 0, &[(30, "N")])).await;
    let after = hospital(&v2).await;
    assert!(after["deceasedDateTime"].is_null(), "{after}");
    assert_eq!(false, after["deceasedBoolean"]);
    let refused = v2
        .send(&told("A08", "E-4", "20261223100000", 0, &[(29, "unknown")]))
        .await;
    assert_eq!(code(&refused), "AE", "{refused}");
    assert_eq!(
        errors(&refused),
        vec![(String::from("PID^1^29"), String::from("102"))]
    );
}

// NOTE: HL7 v2.5.1 §3.4.2.24 and §3.4.2.30 code both fields by table 0136, and §3.4.2.25 has
// PID-25 a number.
#[tokio::test]
async fn a_death_or_a_birth_order_that_is_not_read_is_told_and_keeps_what_was_known() {
    if !e2e_enabled() {
        return;
    }
    let v2 = Box::pin(V2::start(Cursors::default())).await;
    let whole = &[(25, "2"), (30, "Y")];
    accepted(&v2, &told("A01", "U-1", "20261220100000", 0, whole)).await;
    for (position, sent, control, error) in [
        (30, "J", "U-2", "103"),
        (24, "J", "U-3", "103"),
        (25, "second", "U-4", "102"),
    ] {
        let message = told("A08", control, "20261221100000", 0, &[(position, sent)]);
        let answer = v2.send(&message).await;
        assert_eq!(code(&answer), "AA", "{answer}");
        assert_eq!(
            errors(&answer),
            vec![(format!("PID^1^{position}"), String::from(error))]
        );
        assert!(!answer.contains("second"), "no value is told");
        let after = hospital(&v2).await;
        assert_eq!(true, after["deceasedBoolean"], "PID-{position}: {after}");
        assert_eq!(2, after["multipleBirthInteger"], "PID-{position}: {after}");
    }
}

#[tokio::test]
async fn a_number_outside_pid_3_is_told_unless_pid_3_repeats_it() {
    if !e2e_enabled() {
        return;
    }
    let v2 = Box::pin(V2::start(Cursors::default())).await;
    let fields = &[
        (2, "H-1"),
        (4, "ALT-7"),
        (19, "SSN-7"),
        (20, "DL-7"),
        (21, "MOM-7^^^HOSP"),
    ];
    let answer = v2
        .send(&told("A01", "O-1", "20261220100000", 0, fields))
        .await;
    assert_eq!(code(&answer), "AA", "{answer}");
    let named = [4, 19, 20, 21].map(|field| (format!("PID^1^{field}"), String::from("0")));
    assert_eq!(errors(&answer), named.to_vec());
    for value in ["ALT-7", "SSN-7", "DL-7", "MOM-7"] {
        assert!(!answer.contains(value), "no value is told");
    }
}

#[tokio::test]
async fn a_late_message_takes_nothing_newer_away_and_still_gives_the_death() {
    if !e2e_enabled() {
        return;
    }
    let v2 = Box::pin(V2::start(Cursors::default())).await;
    let first = &[(7, "19610412"), (8, "F")];
    accepted(&v2, &told("A01", "L-1", "20261220100000", 0, first)).await;
    let newest = &[(7, "19610413")];
    accepted(&v2, &told("A08", "L-2", "20261220120000", 1, newest)).await;
    let late = &[(7, "19600101"), (29, DIED), (30, "Y")];
    accepted(&v2, &told("A08", "L-3", "20261220110000", 2, late)).await;
    let after = hospital(&v2).await;
    assert_eq!(FAMILY_NAMES[1], family(&after), "the newer name");
    assert_eq!("1961-04-13", after["birthDate"], "the newer date");
    assert_eq!(DIED_FHIR, after["deceasedDateTime"], "only it said so");
    let older = &[(8, "M"), (30, "N")];
    accepted(&v2, &told("A08", "L-4", "20261220103000", 3, older)).await;
    let after = hospital(&v2).await;
    assert_eq!(DIED_FHIR, after["deceasedDateTime"], "the later word");
    assert_eq!("male", after["gender"], "later than the one before it");
    assert_eq!(FAMILY_NAMES[1], family(&after));
    let next = &[(30, "N")];
    accepted(&v2, &told("A08", "L-5", "20261220130000", 0, next)).await;
    let after = hospital(&v2).await;
    assert_eq!(false, after["deceasedBoolean"]);
    assert_eq!(FAMILY_NAMES[0], family(&after), "the newest of all");
}

#[tokio::test]
async fn a_late_message_keeps_the_number_a_newer_one_gave() {
    if !e2e_enabled() {
        return;
    }
    let v2 = Box::pin(V2::start(Cursors::default())).await;
    let carrying = |index: usize| format!("H-1^^^HOSP~{}", bsn_cx(index));
    let newer = carrying(1);
    accepted(
        &v2,
        &told("A01", "B-1", "20261220120000", 0, &[(3, &newer)]),
    )
    .await;
    let older = carrying(2);
    accepted(
        &v2,
        &told("A08", "B-2", "20261220110000", 0, &[(3, &older)]),
    )
    .await;
    let answer = v2.pix.pix_get(HOSPITAL_DOMAIN, "H-1", &[BSN_SYSTEM]).await;
    assert_eq!(answer.status, StatusCode::OK, "{}", answer.body);
    assert_eq!(
        vec![format!("{BSN_SYSTEM}|{}", bsn(1))],
        answer.identifiers().into_iter().collect::<Vec<_>>()
    );
}

#[tokio::test]
async fn a_list_changes_in_the_field_that_is_sent() {
    if !e2e_enabled() {
        return;
    }
    let v2 = Box::pin(V2::start(Cursors::default())).await;
    let both = &[
        (13, "^PRN^PH^^^^^^^^^+31600000001"),
        (14, "^WPN^PH^^^^^^^^^+31600000002"),
    ];
    accepted(&v2, &told("A01", "T-1", "20261220100000", 0, both)).await;
    let home = &[(13, "^PRN^PH^^^^^^^^^+31600000003")];
    accepted(&v2, &told("A08", "T-2", "20261221100000", 0, home)).await;
    let after = hospital(&v2).await;
    let numbers: Vec<&str> = after["telecom"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|point| point["value"].as_str())
        .collect();
    assert_eq!(vec!["+31600000003", "+31600000002"], numbers, "{after}");
}

#[tokio::test]
async fn what_another_source_said_is_never_taken_over() {
    if !e2e_enabled() {
        return;
    }
    let v2 = Box::pin(V2::start(Cursors::default())).await;
    let number = format!("H-1^^^HOSP~{}", bsn_cx(0));
    let born = &[(3, number.as_str()), (7, "19610412")];
    accepted(&v2, &told("A01", "S-1", "20261220100000", 0, born)).await;
    let laboratory = json!({
        "resourceType": "Patient",
        "identifier": [
            {"system": LABORATORY_DOMAIN, "value": "L-1"},
            {"system": BSN_SYSTEM, "value": bsn(0)}
        ],
        "name": [{"family": FAMILY_NAMES[0], "given": [GIVEN_NAMES[0]]}],
        "birthDate": "1961-04-12",
        "gender": "female",
        "deceasedDateTime": DIED_FHIR
    });
    let body = serde_json::from_value(laboratory).expect("a document");
    let fed = v2.pix.feed(LABORATORY_DOMAIN, "L-1", &body).await;
    assert_eq!(fed.status, StatusCode::CREATED, "{}", fed.body);
    let again = &[(3, number.as_str())];
    accepted(&v2, &told("A08", "S-2", "20261221100000", 0, again)).await;
    let own = hospital(&v2).await;
    assert_eq!("1961-04-12", own["birthDate"], "its own word");
    assert!(own["gender"].is_null(), "{own}");
    assert!(own["deceasedDateTime"].is_null(), "{own}");
}

#[tokio::test]
async fn two_messages_at_once_lose_no_value() {
    if !e2e_enabled() {
        return;
    }
    let v2 = Box::pin(V2::start(Cursors::default())).await;
    accepted(&v2, &told("A01", "C-0", "20261220100000", 0, &[])).await;
    for round in 0..8 {
        let clear = &[(7, "\"\""), (8, "\"\""), (29, "\"\""), (30, "\"\"")];
        let at = format!("202612211{round}0000");
        accepted(&v2, &told("A08", &format!("C-{round}-0"), &at, 0, clear)).await;
        let messages = [
            told("A08", &format!("C-{round}-1"), &at, 0, &[(7, "19610412")]),
            told("A08", &format!("C-{round}-2"), &at, 0, &[(8, "F")]),
            told("A08", &format!("C-{round}-3"), &at, 0, &[(29, DIED)]),
        ];
        let [first, second, third] = &messages;
        tokio::join!(
            accepted(&v2, first),
            accepted(&v2, second),
            accepted(&v2, third)
        );
        let after = hospital(&v2).await;
        assert_eq!("1961-04-12", after["birthDate"], "round {round}: {after}");
        assert_eq!("female", after["gender"], "round {round}: {after}");
        assert_eq!(
            DIED_FHIR, after["deceasedDateTime"],
            "round {round}: {after}"
        );
    }
}

#[tokio::test]
async fn an_iti_104_revision_replaces_the_record_and_a_message_follows_it() {
    if !e2e_enabled() {
        return;
    }
    let v2 = Box::pin(V2::start(Cursors::default())).await;
    let whole = &[(7, "19610412"), (8, "F"), (29, DIED)];
    accepted(&v2, &told("A01", "W-1", "20261220100000", 0, whole)).await;
    let revised = json!({
        "resourceType": "Patient",
        "identifier": [{"system": HOSPITAL_DOMAIN, "value": "H-1"}],
        "name": [{"family": FAMILY_NAMES[1]}],
        "gender": "male",
        "contact": [{"name": {"family": FAMILY_NAMES[2]}}]
    });
    let body = serde_json::from_value(revised).expect("a document");
    let fed = v2.pix.feed(HOSPITAL_DOMAIN, "H-1", &body).await;
    assert_eq!(fed.status, StatusCode::OK, "{}", fed.body);
    let issues = fed.json()["issue"].as_array().map(Vec::len);
    assert_eq!(Some(1), issues, "no merge gave a number: {}", fed.body);
    let after = hospital(&v2).await;
    assert!(after["birthDate"].is_null(), "{after}");
    assert!(after["deceasedDateTime"].is_null(), "{after}");
    let born = &[(7, "19610413")];
    accepted(&v2, &told("A08", "W-2", "20261219100000", 0, born)).await;
    let after = hospital(&v2).await;
    assert_eq!("1961-04-13", after["birthDate"], "it arrived later");
    assert_eq!("male", after["gender"], "what the revision said stays");
    assert_eq!(FAMILY_NAMES[2], after["contact"][0]["name"]["family"]);
}

/// The page of the HL7 v2 face, whose query lists the values lost before.
const PAGE: &str = include_str!(concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../../website/book/src/integrate/hl7v2-face.md"
));

#[tokio::test]
async fn the_book_s_query_lists_what_an_earlier_release_took_away() {
    if !e2e_enabled() {
        return;
    }
    let v2 = Box::pin(V2::start(Cursors::default())).await;
    let whole = &[(7, "19610412"), (8, "F"), (29, DIED)];
    accepted(&v2, &told("A01", "Q-1", "20261220100000", 0, whole)).await;
    let query = PAGE
        .split_once("```sql\n")
        .and_then(|(_, rest)| rest.split_once("```"))
        .map(|(query, _)| query)
        .expect("the page has its query");
    let listed = || async {
        sqlx::query_as::<_, (uuid::Uuid, String, String)>(sqlx::AssertSqlSafe(query))
            .fetch_all(v2.pix.store.pool())
            .await
            .expect("the query runs")
            .into_iter()
            .map(|(_, _, lost)| lost)
            .collect::<Vec<String>>()
    };
    assert_eq!(Vec::<String>::new(), listed().await, "nothing is lost yet");
    // The version FerroPIX up to v0.0.71 made of an A08 that names the patient alone.
    let mut transaction = v2.pix.store.pool().begin().await.expect("a transaction");
    for statement in [
        "INSERT INTO pix.source_record_version (record_id, version, demographics, channel)
         SELECT v.record_id, v.version + 1,
                v.demographics - 'birthDate' - 'gender' - 'deceasedDateTime', v.channel
         FROM pix.source_record_version v
         JOIN pix.source_record r ON r.id = v.record_id AND r.head_version = v.version",
        "UPDATE pix.source_record SET head_version = head_version + 1",
    ] {
        sqlx::query(statement)
            .execute(&mut *transaction)
            .await
            .expect("the version is written");
    }
    transaction.commit().await.expect("committed");
    assert_eq!(vec!["birth date", "death", "sex"], listed().await);
    accepted(&v2, &told("A08", "Q-2", "20261221100000", 0, whole)).await;
    assert_eq!(Vec::<String>::new(), listed().await, "sent again");
}
