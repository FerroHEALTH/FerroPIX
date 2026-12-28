// SPDX-FileCopyrightText: Cadasto B.V.
// SPDX-License-Identifier: BUSL-1.1

//! An identifier of an ITI-8 message that is not stored (#1321): the `AA`
//! names it by an ERR of severity `W` (HL7 v2.5.1 §2.15.5.4), with its place
//! and never its value. ITI TF-2 §3.8.4.1.3 has no rule for one.

use ferropix_server::hl7v2::cursor::Cursors;
use ferropix_testkit::containers::e2e_enabled;

use super::{Capture, V2, adt, bsn, bsn_cx, code, segments};

/// ERR-2, ERR-3.1 and ERR-4 of every ERR of `answer`.
fn told(answer: &str) -> Vec<[String; 3]> {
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
fn warning(place: &str, code: &str) -> [String; 3] {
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
            warning("MRG^1^1^2", "0"),
            warning("PID^1^3^3^4", "204"),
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
