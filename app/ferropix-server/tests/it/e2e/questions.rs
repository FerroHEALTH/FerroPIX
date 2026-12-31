// SPDX-FileCopyrightText: Cadasto B.V.
// SPDX-License-Identifier: BUSL-1.1

//! The operator routes of the questions a message about another person asks, behind
//! `FERROPIX_E2E` (#1428): both persons are shown, an answer and its undo do what the
//! steward said, what they read is audited without the person who is in no index, and the
//! dashboard and the gauges count what waits. No specification governs this: our own design.
//! Every name, date and identifier is synthetic.
#![expect(
    clippy::disallowed_types,
    reason = "the patients sent are the wire seam these cases drive"
)]

use std::sync::Arc;

use ferrohealth_telemetry::section::TelemetrySection;
use ferrohealth_telemetry::telemetry::{Service, Telemetry};
use ferropix_operator_api::overview::Overview;
use ferropix_operator_api::question::{
    self, Answered, Kind, Question, Questions, State, Undo, Verdict,
};
use ferropix_server::feed::waiting::watch;
use ferropix_testkit::containers::e2e_enabled;
use ferropix_testkit::synthetic::HOSPITAL_DOMAIN;
use http::StatusCode;
use serde_json::json;

use super::decisions::patient;
use super::operator::{document, get, post};
use super::pixm::{Answer, Harness, synthetic_seeds};
use super::{BSN_SYSTEM, bsn};

/// Sends the hospital's `H-1` as the patient `given` `family` born on `born`.
async fn sent(harness: &Harness, family: &str, given: &str, born: &str) -> StatusCode {
    let patient = patient(HOSPITAL_DOMAIN, "H-1", family, given, born);
    harness.feed(HOSPITAL_DOMAIN, "H-1", &patient).await.status
}

/// Mira under a number of the hospital, and a message of Ilse that waits.
async fn asking() -> Harness {
    let harness = Harness::start(synthetic_seeds()).await;
    let mira = sent(&harness, "Zandvliet", "Mira", "1950-01-02").await;
    assert!(mira.is_success(), "{mira}");
    let ilse = sent(&harness, "Verschuur", "Ilse", "1950-11-30").await;
    assert_eq!(StatusCode::UNPROCESSABLE_ENTITY, ilse);
    harness
}

/// The questions of the list at `query`.
async fn listed(harness: &Harness, query: &str) -> Questions {
    let answer = get(harness, &format!("/operator/questions{query}")).await;
    document(&answer, "the questions")
}

/// The question `id`.
async fn read(harness: &Harness, id: &str) -> Question {
    let answer = get(harness, &format!("/operator/questions/{id}")).await;
    document(&answer, "the question")
}

/// The one open question.
async fn asked(harness: &Harness) -> Question {
    let listed = listed(harness, "").await;
    assert_eq!((1, 1), (listed.total, listed.rows.len()));
    read(harness, &listed.rows[0].id).await
}

/// Answers `question` with `verdict`, as somebody who read it.
async fn answered(
    harness: &Harness,
    question: &Question,
    verdict: Verdict,
    reason: &str,
) -> Answer {
    let last = question.messages.last().expect("a message waits");
    let body = question::Answer {
        verdict,
        version: question.record.version,
        message: last.id.clone(),
        reason: reason.to_owned(),
    };
    let body = serde_json::to_string(&body).expect("an answer serializes");
    let uri = format!("/operator/questions/{}/answer", question.id);
    post(harness, &uri, &body).await
}

/// Undoes the answer to `question`, as somebody who read it.
async fn undone(harness: &Harness, question: &Question) -> Answer {
    let body = Undo {
        version: question.record.version,
        reason: String::from("a mistake"),
    };
    let body = serde_json::to_string(&body).expect("an undo serializes");
    let uri = format!("/operator/questions/{}/undo", question.id);
    post(harness, &uri, &body).await
}

/// The given names the record of `question` holds.
fn held(question: &Question) -> Option<&str> {
    let name = question.record.demographics.names.first()?;
    name.given.first().map(String::as_str)
}

#[tokio::test]
async fn a_question_shows_both_persons_and_the_record_of_the_read_names_one() {
    if !e2e_enabled() {
        return;
    }
    let harness = asking().await;
    let page = listed(&harness, "").await;
    let [row] = page.rows.as_slice() else {
        panic!("one question: {}", page.total);
    };
    let said = row.said.as_ref().expect("the person of the message");
    assert_eq!(
        (Some("Mira Zandvliet"), Some("Ilse Verschuur")),
        (row.held.name.as_deref(), said.name.as_deref())
    );
    assert_eq!((State::Open, 1), (row.state, row.times));
    let question = read(&harness, &row.id).await;
    assert_eq!(Some("Mira"), held(&question));
    let [message] = question.messages.as_slice() else {
        panic!("one message waits: {}", question.messages.len());
    };
    assert_eq!(
        Some("1950-11-30"),
        message.demographics.birth_date.as_deref()
    );
    assert!(question.before.is_none());
    for record in harness.audit_texts().await {
        assert!(!record.contains("Ilse") && !record.contains("Verschuur"));
    }
}

#[tokio::test]
async fn one_patient_is_applied_listed_as_answered_and_undone() {
    if !e2e_enabled() {
        return;
    }
    let harness = asking().await;
    let question = asked(&harness).await;
    let refused = answered(&harness, &question, Verdict::OnePatient, " ").await;
    assert!(refused.status.is_client_error(), "a reason is needed");
    let one = answered(
        &harness,
        &question,
        Verdict::OnePatient,
        "a wrong registration",
    )
    .await;
    let one: Answered = document(&one, "the answer");
    assert_eq!(question.record.person, one.person);
    assert_eq!(0, listed(&harness, "").await.total);
    let again = answered(&harness, &question, Verdict::OnePatient, "once more").await;
    assert_eq!(StatusCode::CONFLICT, again.status, "{}", again.body);
    let page = listed(&harness, "?answered=true").await;
    assert_eq!(State::OnePatient, page.rows[0].state);
    let after = read(&harness, &question.id).await;
    assert_eq!(Some("Ilse"), held(&after));
    assert!(after.before.is_some() && after.messages.is_empty());
    let stale = undone(&harness, &question).await;
    assert_eq!(StatusCode::CONFLICT, stale.status, "{}", stale.body);
    let undo = undone(&harness, &after).await;
    assert_eq!(StatusCode::OK, undo.status, "{}", undo.body);
    let back = read(&harness, &question.id).await;
    assert_eq!(
        (Some("Mira"), State::AnotherPatient),
        (held(&back), back.state)
    );
}

#[tokio::test]
async fn another_patient_is_refused_until_the_answer_is_undone() {
    if !e2e_enabled() {
        return;
    }
    let harness = asking().await;
    let question = asked(&harness).await;
    let another = answered(&harness, &question, Verdict::AnotherPatient, "two charts").await;
    assert_eq!(StatusCode::OK, another.status, "{}", another.body);
    let ilse = sent(&harness, "Verschuur", "Ilse", "1950-11-30").await;
    assert_eq!(StatusCode::UNPROCESSABLE_ENTITY, ilse);
    assert_eq!(
        0,
        listed(&harness, "").await.total,
        "she is not asked again"
    );
    let undo = undone(&harness, &read(&harness, &question.id).await).await;
    assert_eq!(StatusCode::OK, undo.status, "{}", undo.body);
    let gone = get(&harness, &format!("/operator/questions/{}", question.id)).await;
    assert_eq!(StatusCode::NOT_FOUND, gone.status, "{}", gone.body);
    sent(&harness, "Verschuur", "Ilse", "1950-11-30").await;
    assert_eq!(1, listed(&harness, "").await.total, "she is asked again");
    let kinds: Vec<String> = sqlx::query_scalar(
        "SELECT kind FROM pix.steward_action WHERE kind LIKE 'another-%' ORDER BY id",
    )
    .fetch_all(harness.store.pool())
    .await
    .expect("the actions read");
    assert_eq!(vec!["another-patient", "another-patient-undo"], kinds);
}

#[tokio::test]
async fn the_dashboard_and_the_gauges_count_what_waits() {
    if !e2e_enabled() {
        return;
    }
    let harness = asking().await;
    sqlx::query("UPDATE pix.holder_question SET asked_at = asked_at - interval '2 hours'")
        .execute(harness.store.pool())
        .await
        .expect("two hours pass");
    let overview: Overview = document(&get(&harness, "/operator/overview").await, "overview");
    assert_eq!(1, overview.questions.open);
    assert!(overview.questions.oldest_seconds >= 7200);
    let telemetry = Telemetry::new(
        &TelemetrySection::default(),
        Service::new("ferropix", "0.0.0"),
    );
    let telemetry = Arc::new(telemetry.expect("the telemetry"));
    let watching = watch::start(&telemetry, harness.store.clone());
    let shown = async {
        loop {
            let text = telemetry.render_prometheus().expect("the metrics");
            if text.contains("ferropix_questions_open") {
                break text;
            }
            tokio::task::yield_now().await;
        }
    };
    let text = tokio::time::timeout(std::time::Duration::from_secs(30), shown).await;
    watching.abort();
    let text = text.expect("the questions are counted");
    let open = text
        .lines()
        .find(|line| line.starts_with("ferropix_questions_open"));
    assert!(open.is_some_and(|line| line.ends_with(" 1")), "{open:?}");
    for gauge in [
        "ferropix_questions_oldest_age_seconds",
        "ferropix_questions_deaths",
        "ferropix_questions_oldest_death_age_seconds",
    ] {
        assert!(text.contains(gauge), "{gauge}");
    }
}

#[tokio::test]
async fn a_message_that_reports_a_death_stands_first_with_its_day_until_it_is_answered() {
    if !e2e_enabled() {
        return;
    }
    let harness = asking().await;
    let noor = patient(HOSPITAL_DOMAIN, "H-2", "Terpstra", "Noor", "1944-03-04");
    let taken = harness.feed(HOSPITAL_DOMAIN, "H-2", &noor).await;
    assert!(taken.status.is_success(), "{}", taken.body);
    let oda = patient(HOSPITAL_DOMAIN, "H-2", "Wiersma", "Oda", "1931-05-06");
    let oda = serde_json::to_string(&oda).expect("a patient serializes");
    let died = r#""deceasedDateTime":"2026-12-20T23:30:00+01:00","gender""#;
    let oda = serde_json::from_str(&oda.replacen(r#""gender""#, died, 1)).expect("a patient");
    let kept = harness.feed(HOSPITAL_DOMAIN, "H-2", &oda).await;
    assert_eq!(StatusCode::UNPROCESSABLE_ENTITY, kept.status);
    sqlx::query(
        "UPDATE pix.holder_question
         SET asked_at = asked_at - CASE WHEN death THEN interval '1 hour' ELSE interval '5 hours' END",
    )
    .execute(harness.store.pool())
    .await
    .expect("the hours pass");
    let counted = async || {
        let mut connection = harness.store.pool().acquire().await.expect("a connection");
        let open = watch::open(&mut connection)
            .await
            .expect("the questions count");
        (
            open.deaths,
            open.oldest_death_seconds.checked_div(3600),
            open.oldest_seconds.checked_div(3600),
        )
    };
    assert_eq!((1, Some(1), Some(5)), counted().await);
    let page = listed(&harness, "").await;
    let day = |death: &Option<question::Death>| death.as_ref().and_then(|one| one.date.clone());
    let days: Vec<Option<String>> = page.rows.iter().map(|row| day(&row.death)).collect();
    assert_eq!(vec![Some("2026-12-20".to_owned()), None], days);
    let question = read(&harness, &page.rows[0].id).await;
    assert_eq!(Some("2026-12-20"), day(&question.death).as_deref());
    let kinds = vec![Kind::Death, Kind::Correction, Kind::Address];
    assert_eq!(kinds, question.messages[0].kinds);
    let count = async || {
        let overview = get(&harness, "/operator/overview").await;
        let overview: Overview = document(&overview, "overview");
        (overview.questions.open, overview.questions.deaths)
    };
    assert_eq!((2, 1), count().await);
    let another = answered(&harness, &question, Verdict::AnotherPatient, "two charts").await;
    assert_eq!(StatusCode::OK, another.status, "{}", another.body);
    assert_eq!((1, 0), count().await);
    assert_eq!((0, Some(0), Some(5)), counted().await);
    let marked: i64 = sqlx::query_scalar("SELECT count(*) FROM pix.holder_question WHERE death")
        .fetch_one(harness.store.pool())
        .await
        .expect("the questions read");
    assert_eq!(0, marked, "nothing says that somebody died");
}

/// The hospital's `number` as the patient `given` born on `born`, with the BSNs at `bsns`.
fn numbered(number: &str, given: &str, born: &str, bsns: &[usize]) -> serde_json::Value {
    let mut identifiers = vec![json!({"system": HOSPITAL_DOMAIN, "value": number})];
    for index in bsns {
        identifiers.push(json!({"system": BSN_SYSTEM, "value": bsn(*index).expose()}));
    }
    json!({
        "resourceType": "Patient", "identifier": identifiers, "gender": "male",
        "name": [{"family": "Zandvliet", "given": [given]}, {"use": "nickname", "given": ["Bo"]}],
        "birthDate": born
    })
}

#[tokio::test]
async fn the_page_says_whether_the_national_numbers_are_the_same() {
    if !e2e_enabled() {
        return;
    }
    let harness = Harness::start(synthetic_seeds()).await;
    let cases = [
        ("H-1", vec![0], vec![0], Some(true)),
        ("H-2", vec![1], vec![2], Some(false)),
        ("H-3", vec![3], vec![], None),
    ];
    for (number, held, said, same) in cases {
        let father = numbered(number, "Pieter", "1950-01-02", &held);
        let mut son = numbered(number, "Gijs", "1981-07-09", &said);
        son["name"][1] = json!({"given": ["Gijsbert"]});
        for (patient, taken) in [(father, true), (son, false)] {
            let patient = serde_json::from_value(patient).expect("a patient");
            let answer = harness.feed(HOSPITAL_DOMAIN, number, &patient).await;
            assert_eq!(taken, answer.status.is_success(), "{}", answer.body);
        }
        let page = listed(&harness, "").await;
        let last = page.rows.last().expect("a question");
        let question = read(&harness, &last.id).await;
        let [pair] = question.numbers.as_slice() else {
            panic!("one domain: {:?}", question.numbers);
        };
        assert_eq!(same, pair.same, "{number}");
        assert_eq!((1, said.len()), (pair.first.len(), pair.second.len()));
        for masked in pair.first.iter().chain(&pair.second) {
            assert_eq!(3, masked.0.len(), "a number is masked");
        }
    }
}
