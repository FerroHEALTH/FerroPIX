// SPDX-FileCopyrightText: Cadasto B.V.
// SPDX-License-Identifier: BUSL-1.1

//! An identifier of an ITI-8 message that is not stored (#1321): the `AA`
//! names it by an ERR of severity `W` (HL7 v2.5.1 §2.15.5.4), with its place
//! and never its value. ITI TF-2 §3.8.4.1.3 has no rule for one.

use ferropix_server::hl7v2::cursor::Cursors;
use ferropix_testkit::containers::e2e_enabled;

use ferropix_testkit::synthetic::HOSPITAL_DOMAIN;
use http::StatusCode;

use super::super::BSN_SYSTEM;
use super::super::undone::{merge_of, owner, undo};
use super::{Capture, V2, adt, bsn, bsn_cx, code, segments};

/// ERR-2, ERR-3.1 and ERR-4 of every ERR of `answer`.
pub(crate) fn told(answer: &str) -> Vec<[String; 3]> {
    segments(answer)
        .iter()
        .filter(|segment| segment.starts_with("ERR|"))
        .map(|err| {
            [2, 3, 4].map(|field| {
                let written = err.split('|').nth(field).unwrap_or_default();
                let first = if field == 3 {
                    written.split('^').next().unwrap_or_default()
                } else {
                    written
                };
                first.to_owned()
            })
        })
        .collect()
}

/// A warning at `place` with `code`.
pub(crate) fn warning(place: &str, code: &str) -> [String; 3] {
    [place, code, "W"].map(str::to_owned)
}

#[tokio::test]
async fn an_identifier_of_an_unknown_authority_beside_a_good_one_is_named_in_the_aa() {
    if !e2e_enabled() {
        return;
    }
    let v2 = Box::pin(V2::start(Cursors::default())).await;
    let pid3 = "H-1^^^HOSP~X-NAME^^^NOWHERE~X-OID^^^&2.999.9.9&ISO";
    let answer = v2.send(&adt("A01", "U-1", pid3, 0, "19800229")).await;
    assert_eq!(code(&answer), "AA", "{answer}");
    assert_eq!(
        vec![warning("PID^1^3^2^4", "204"), warning("PID^1^3^3^4", "204")],
        told(&answer)
    );
    assert!(
        !answer.contains("X-"),
        "no value is in the answer: {answer}"
    );
    assert_eq!(1, v2.count("carried_identifier").await);
}

#[tokio::test]
async fn a_message_whose_every_authority_is_unknown_is_refused() {
    if !e2e_enabled() {
        return;
    }
    let v2 = Box::pin(V2::start(Cursors::default())).await;
    let pid3 = "X-1^^^NOWHERE~X-2^^^&2.999.9.9&ISO";
    let answer = v2.send(&adt("A01", "R-1", pid3, 0, "19800229")).await;
    assert_eq!(code(&answer), "AE", "{answer}");
    let refused = ["PID^1^3^1^4", "204", "E"].map(str::to_owned);
    assert_eq!(vec![refused], told(&answer));
    assert_eq!(0, v2.count("source_record").await);
}

#[tokio::test]
async fn an_identifier_of_a_retired_domain_is_named_in_the_aa() {
    if !e2e_enabled() {
        return;
    }
    let v2 = Box::pin(V2::start(Cursors::default())).await;
    let pid3 = "H-1^^^HOSP~L-1^^^LAB";
    let held = v2.send(&adt("A01", "D-1", pid3, 0, "19800229")).await;
    assert_eq!((code(&held).as_str(), told(&held)), ("AA", Vec::new()));
    sqlx::query("UPDATE pix.identifier_domain SET retired_at = now() WHERE system = $1")
        .bind(super::LABORATORY_DOMAIN)
        .execute(v2.pix.store.pool())
        .await
        .expect("the domain retires");
    let answer = v2.send(&adt("A08", "D-2", pid3, 0, "19800229")).await;
    assert_eq!(code(&answer), "AA", "{answer}");
    assert_eq!(vec![warning("PID^1^3^2^4", "204")], told(&answer));
}

#[tokio::test]
async fn an_identifier_past_its_last_valid_day_is_named_in_the_aa() {
    if !e2e_enabled() {
        return;
    }
    let v2 = Box::pin(V2::start(Cursors::default())).await;
    let pid3 = format!("H-1^^^HOSP~{}^^^^20200101", bsn_cx(0));
    let answer = v2.send(&adt("A01", "V-1", &pid3, 0, "19800229")).await;
    assert_eq!(code(&answer), "AA", "{answer}");
    assert_eq!(vec![warning("PID^1^3^2^8", "0")], told(&answer));
    assert_eq!(1, v2.count("carried_identifier").await);
}

#[tokio::test]
async fn an_a40_names_each_identifier_beside_the_pair_it_merges() {
    if !e2e_enabled() {
        return;
    }
    let v2 = Box::pin(V2::start(Cursors::default())).await;
    for (control, pid3) in [
        ("P-1", "H-1^^^HOSP"),
        ("P-2", "H-2^^^HOSP"),
        ("P-3", "H-3^^^HOSP"),
    ] {
        let fed = v2.send(&adt("A01", control, pid3, 0, "19800229")).await;
        assert_eq!(code(&fed), "AA", "{fed}");
    }
    let pid3 = "H-1^^^HOSP~H-4^^^HOSP~X-1^^^NOWHERE";
    let merge = adt("A40", "P-4", pid3, 0, "19800229").replace(
        "PV1|1|O\r",
        "MRG|H-2^^^HOSP~H-3^^^HOSP~H-2^^^HOSP\rPV1|1|O\r",
    );
    let answer = v2.send(&merge).await;
    assert_eq!(code(&answer), "AA", "{answer}");
    assert_eq!(
        vec![
            warning("PID^1^3^2", "0"),
            warning("PID^1^3^3^4", "204"),
            warning("MRG^1^1^2", "0"),
        ],
        told(&answer)
    );
    assert_eq!(
        1,
        v2.count("source_record WHERE NOT active").await,
        "H-2 alone is merged"
    );
}

#[tokio::test]
async fn a_message_sent_again_is_told_again_that_an_identifier_was_left_out() {
    if !e2e_enabled() {
        return;
    }
    let v2 = Box::pin(V2::start(Cursors::default())).await;
    let whole = adt("A01", "S-1", "H-1^^^HOSP", 0, "19800229");
    let short = adt("A08", "S-2", "H-1^^^HOSP~X-1^^^NOWHERE", 0, "19800229");
    for message in [&whole, &short] {
        assert_eq!(code(&v2.send(message).await), "AA");
    }
    let again = v2.send(&whole).await;
    assert_eq!((code(&again).as_str(), told(&again)), ("AA", Vec::new()));
    let again = v2.send(&short).await;
    assert_eq!(code(&again), "AA", "{again}");
    assert_eq!(vec![warning("", "0")], told(&again));
    assert_eq!(
        2,
        v2.count("source_record_version").await,
        "none is applied twice"
    );
}

#[tokio::test]
async fn an_identifier_left_out_reaches_no_log_line() {
    if !e2e_enabled() {
        return;
    }
    let capture = Capture::default();
    let sink = capture.clone();
    let subscriber = tracing_subscriber::fmt()
        .with_max_level(tracing::Level::TRACE)
        .with_ansi(false)
        .with_writer(move || sink.clone())
        .finish();
    let v2 = Box::pin(V2::start(Cursors::default())).await;
    let _subscriber = tracing::subscriber::set_default(subscriber);
    let pid3 = format!("H-1^^^HOSP~X-SECRET^^^NOWHERE~{}^^^^20200101", bsn_cx(0));
    let answer = v2.send(&adt("A01", "L-1", &pid3, 0, "19800229")).await;
    assert_eq!(2, told(&answer).len(), "{answer}");
    let logged = String::from_utf8(capture.0.lock().unwrap().clone()).expect("UTF-8");
    assert!(logged.contains("left_out=2"), "the count is logged");
    assert!(
        !logged.contains("X-SECRET"),
        "no value of an unknown authority"
    );
    assert!(!logged.contains(&bsn(0)), "no value past its last day");
}

/// The A40 `control` that merges `subsumed` into the first of `pid3`.
pub(crate) fn a40(control: &str, pid3: &str, subsumed: &str) -> String {
    adt("A40", control, pid3, 0, "19800229")
        .replace("PV1|1|O\r", &format!("MRG|{subsumed}\rPV1|1|O\r"))
}

/// Feeds H-1, born in 1980, and H-2, born in 1970, H-2 with the numbers
/// `beside`.
pub(super) async fn two(v2: &V2, beside: &str) {
    let second = format!("H-2^^^HOSP{beside}");
    for message in [
        adt("A01", "T-1", "H-1^^^HOSP", 0, "19800229"),
        adt("A01", "T-2", &second, 3, "19700101"),
    ] {
        assert_eq!(code(&v2.send(&message).await), "AA");
    }
}

/// Whether the person of the hospital's `value` answers the BSN at `index`.
pub(super) async fn has_bsn(v2: &V2, value: &str, index: usize) -> bool {
    let answer = v2.pix.pix_get(HOSPITAL_DOMAIN, value, &[]).await;
    assert_eq!(answer.status, StatusCode::OK, "{}", answer.body);
    answer
        .identifiers()
        .contains(&format!("{BSN_SYSTEM}|{}", bsn(index)))
}

// NOTE: ITI TF-2 §3.8.4.2.2.4: "The PID and PV1 segments contain the dominant patient
// information, including patient identifier".
#[tokio::test]
async fn a_number_that_first_comes_with_an_a40_finds_the_surviving_patient() {
    if !e2e_enabled() {
        return;
    }
    let v2 = Box::pin(V2::start(Cursors::default())).await;
    two(&v2, "").await;
    let survivor = owner(&v2.pix, HOSPITAL_DOMAIN, "H-1").await;
    let pid3 = format!("H-1^^^HOSP~{}", bsn_cx(5));
    let answer = v2.send(&a40("G-1", &pid3, "H-2^^^HOSP")).await;
    assert_eq!((code(&answer).as_str(), told(&answer)), ("AA", Vec::new()));
    assert_eq!(survivor, owner(&v2.pix, BSN_SYSTEM, &bsn(5)).await);
    assert!(has_bsn(&v2, "H-1", 5).await);
    let name: String = sqlx::query_scalar(
        "SELECT v.demographics ->> 'birthDate' FROM pix.source_record r
         JOIN pix.source_record_version v ON v.record_id = r.id AND v.version = r.head_version
         WHERE r.active",
    )
    .fetch_one(v2.pix.store.pool())
    .await
    .expect("the survivor's version");
    assert_eq!("1980-02-29", name, "its demographics stay");
}

#[tokio::test]
async fn an_a40_that_repeats_a_number_the_survivor_holds_writes_it_no_version() {
    if !e2e_enabled() {
        return;
    }
    let v2 = Box::pin(V2::start(Cursors::default())).await;
    let pid3 = format!("H-1^^^HOSP~{}", bsn_cx(5));
    for message in [
        adt("A01", "K-1", &pid3, 0, "19800229"),
        adt("A01", "K-2", "H-2^^^HOSP", 3, "19700101"),
    ] {
        assert_eq!(code(&v2.send(&message).await), "AA");
    }
    let answer = v2.send(&a40("K-3", &pid3, "H-2^^^HOSP")).await;
    assert_eq!((code(&answer).as_str(), told(&answer)), ("AA", Vec::new()));
    assert!(has_bsn(&v2, "H-1", 5).await);
    let versions =
        "source_record_version v JOIN pix.source_record r ON r.id = v.record_id WHERE r.active";
    assert_eq!(1, v2.count(versions).await);
}

#[tokio::test]
async fn an_a40_gives_no_second_number_where_a_person_has_one_and_says_so() {
    if !e2e_enabled() {
        return;
    }
    let v2 = Box::pin(V2::start(Cursors::default())).await;
    let first = format!("H-1^^^HOSP~{}", bsn_cx(5));
    for message in [
        adt("A01", "C-1", &first, 0, "19800229"),
        adt("A01", "C-2", "H-2^^^HOSP", 3, "19700101"),
    ] {
        assert_eq!(code(&v2.send(&message).await), "AA");
    }
    let other = format!("H-1^^^HOSP~{}", bsn_cx(6));
    let answer = v2.send(&a40("C-3", &other, "H-2^^^HOSP")).await;
    assert_eq!(code(&answer), "AA", "{answer}");
    assert_eq!(vec![warning("PID^1^3^2", "0")], told(&answer));
    assert!(has_bsn(&v2, "H-1", 5).await);
    assert!(!has_bsn(&v2, "H-1", 6).await);
}

#[tokio::test]
async fn an_a40_older_than_the_list_of_the_survivor_adds_nothing_and_says_so() {
    if !e2e_enabled() {
        return;
    }
    let v2 = Box::pin(V2::start(Cursors::default())).await;
    two(&v2, "").await;
    let pid3 = format!("H-1^^^HOSP~{}", bsn_cx(5));
    let old = a40("Q-1", &pid3, "H-2^^^HOSP").replace("EVN||20261025100000", "EVN||20261024100000");
    let answer = v2.send(&old).await;
    assert_eq!(code(&answer), "AA", "{answer}");
    assert_eq!(vec![warning("PID^1^3^2", "0")], told(&answer));
    assert!(!has_bsn(&v2, "H-1", 5).await);
}

#[tokio::test]
async fn the_undo_of_an_a40_takes_back_the_number_it_gave_the_survivor() {
    if !e2e_enabled() {
        return;
    }
    let v2 = Box::pin(V2::start(Cursors::default())).await;
    two(&v2, &format!("~{}", bsn_cx(5))).await;
    let one = owner(&v2.pix, HOSPITAL_DOMAIN, "H-1").await;
    let other = owner(&v2.pix, HOSPITAL_DOMAIN, "H-2").await;
    assert_ne!(one, other);
    let pid3 = format!("H-1^^^HOSP~{}", bsn_cx(5));
    let answer = v2.send(&a40("B-1", &pid3, "H-2^^^HOSP")).await;
    assert_eq!((code(&answer).as_str(), told(&answer)), ("AA", Vec::new()));
    assert!(has_bsn(&v2, "H-1", 5).await);

    let merge = merge_of(&v2.pix, other[0].trim_start_matches("Patient/")).await;
    assert_eq!(1, undo(&v2.pix, &merge).await);
    assert!(!has_bsn(&v2, "H-1", 5).await);
    assert!(has_bsn(&v2, "H-2", 5).await);
    let next = v2
        .send(&adt("A08", "B-2", "H-1^^^HOSP", 0, "19800229"))
        .await;
    assert_eq!(code(&next), "AA", "{next}");
    assert_eq!(one, owner(&v2.pix, HOSPITAL_DOMAIN, "H-1").await);
    assert_eq!(other, owner(&v2.pix, BSN_SYSTEM, &bsn(5)).await);
}

#[tokio::test]
async fn the_undo_of_an_a40_leaves_a_number_the_source_stated_since() {
    if !e2e_enabled() {
        return;
    }
    let v2 = Box::pin(V2::start(Cursors::default())).await;
    two(&v2, "").await;
    let other = owner(&v2.pix, HOSPITAL_DOMAIN, "H-2").await;
    let pid3 = format!("H-1^^^HOSP~{}", bsn_cx(5));
    for message in [
        a40("Z-1", &pid3, "H-2^^^HOSP"),
        adt("A08", "Z-2", &pid3, 0, "19800229"),
    ] {
        assert_eq!(code(&v2.send(&message).await), "AA");
    }
    let merge = merge_of(&v2.pix, other[0].trim_start_matches("Patient/")).await;
    assert_eq!(1, undo(&v2.pix, &merge).await);
    assert!(has_bsn(&v2, "H-1", 5).await);
}

// NOTE: ITI TF-2 §3.8.4.2.2: "A separate merge message shall be sent for each pair of patient
// records to be merged."
#[tokio::test]
async fn an_a40_of_two_pairs_is_refused_whole() {
    if !e2e_enabled() {
        return;
    }
    let v2 = Box::pin(V2::start(Cursors::default())).await;
    two(&v2, "").await;
    let merge = adt("A40", "M-1", "H-1^^^HOSP", 0, "19800229").replace(
        "PV1|1|O\r",
        "MRG|H-2^^^HOSP\rPID|2||H-1^^^HOSP\rMRG|H-3^^^HOSP\r",
    );
    let answer = v2.send(&merge).await;
    assert_eq!(code(&answer), "AE", "{answer}");
    let refused = ["PID^2^3", "100", "E"].map(str::to_owned);
    assert_eq!(vec![refused], told(&answer));
    assert_eq!(0, v2.count("source_record WHERE NOT active").await);
    assert_eq!(2, v2.count("person WHERE status = 'active'").await);
}

#[tokio::test]
async fn a_second_number_of_the_sender_s_own_domain_is_named_in_the_aa() {
    if !e2e_enabled() {
        return;
    }
    let v2 = Box::pin(V2::start(Cursors::default())).await;
    let pid3 = "H-1^^^HOSP~H-4^^^HOSP~H-1^^^HOSP";
    for (event, control) in [
        ("A01", "O-1"),
        ("A04", "O-2"),
        ("A05", "O-3"),
        ("A08", "O-4"),
    ] {
        let answer = v2.send(&adt(event, control, pid3, 0, "19800229")).await;
        assert_eq!(code(&answer), "AA", "{answer}");
        assert_eq!(vec![warning("PID^1^3^2", "0")], told(&answer), "{event}");
    }
    let unknown = v2.pix.pix_get(HOSPITAL_DOMAIN, "H-4", &[]).await;
    assert_ne!(StatusCode::OK, unknown.status, "nobody is found by it");
}

#[tokio::test]
async fn a_second_number_with_a_name_and_the_oid_of_another_domain_is_named_in_the_aa() {
    if !e2e_enabled() {
        return;
    }
    let v2 = Box::pin(V2::start(Cursors::default())).await;
    let pid3 = "H-1^^^HOSP~L-1^^^LAB&2.999.9.9";
    let answer = v2.send(&adt("A01", "Y-1", pid3, 0, "19800229")).await;
    assert_eq!(code(&answer), "AA", "{answer}");
    assert_eq!(vec![warning("PID^1^3^2^4", "204")], told(&answer));
}
