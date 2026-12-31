// SPDX-FileCopyrightText: Cadasto B.V.
// SPDX-License-Identifier: BUSL-1.1

//! A pseudonym as the source identifier of an ITI-83 query (#1300), over
//! PostgreSQL 19, behind `FERROPIX_E2E`. A client a domain names asks for the
//! other pseudonyms of the same person in that domain, and for nothing else:
//! - the answer holds no patient number, no pseudonym of another domain and no
//!   `targetId`, which would lead to the person (GDPR Art. 4(5));
//! - it never repeats the pseudonym asked with (PIXm 3.1.0
//!   §2:3.83.4.2.2.1);
//! - every other question gets the answer it got before, whether the pseudonym
//!   exists or not;
//! - nothing is minted, and the query is audited as any other.
//!
//! Every name, date and identifier is synthetic.

use ferropix_operator_api::merge::Outcome;
use ferropix_testkit::containers::e2e_enabled;
use ferropix_testkit::synthetic::LABORATORY_DOMAIN;
use http::{Method, StatusCode, header};
use uuid::Uuid;

use super::decisions::{fed, patient};
use super::operator::document;
use super::pixm::{Answer, Harness, pix_parameters, pix_uri};
use super::pseudonyms::{
    COHORT, EHR, NAMESPACE, OTHER, REGISTRY, RESEARCH, ask, current_and_old, hospital, lab_ask,
    minted, person_of, pseudonyms, research, started, token,
};

/// ITI-83 by `method` from the pseudonym `value` of the domain `namespace`, as
/// `client`, asking `targets`.
pub(super) async fn from_pseudonym(
    harness: &Harness,
    (method, client): (Method, &str),
    (namespace, value): (&str, &str),
    targets: &[&str],
) -> Answer {
    let posted = method == Method::POST;
    let uri = if posted {
        String::from("/fhir/Patient/$ihe-pix")
    } else {
        pix_uri(namespace, value, targets)
    };
    let mut headers = vec![(header::ACCEPT, "application/fhir+json")];
    if posted {
        headers.push((header::CONTENT_TYPE, "application/fhir+json"));
    }
    let body = posted.then(|| pix_parameters(namespace, value, targets));
    harness
        .send(method, &uri, Some(&token(harness, client)), &headers, body)
        .await
}

/// Two patients, of `H-705` and `L-704`, the second merged into the first, and
/// the pseudonym each had before; and the merge.
async fn merged(harness: &Harness) -> ([String; 2], String) {
    hospital(harness, "H-705", "Kroonenberg").await;
    fed(
        harness,
        LABORATORY_DOMAIN,
        "L-704",
        &patient(LABORATORY_DOMAIN, "L-704", "Verhoeven", "Bo", "1980-07-08"),
    )
    .await;
    let one = |answer: &Answer| pseudonyms(answer).remove(0);
    let current = one(&ask(harness, EHR, "H-705", &[NAMESPACE]).await);
    let old = one(&lab_ask(harness).await);
    let survivor = person_of(harness, "H-705").await.to_string();
    let gone = person_of(harness, "L-704").await.to_string();
    let seen = super::merges::preview(harness, &survivor, &gone).await;
    let made: Outcome = document(&super::merges::merge(harness, &seen).await, "a merge");
    ([current, old], made.merge)
}

#[tokio::test]
async fn a_pseudonym_finds_the_others_of_its_person_and_nothing_else() {
    if !e2e_enabled() {
        return;
    }
    let harness = started().await;
    research(&harness).await;
    let ([current, old], merge) = merged(&harness).await;
    let elsewhere = ask(&harness, REGISTRY, "H-705", &[RESEARCH]).await;
    assert_eq!(StatusCode::OK, elsewhere.status, "{}", elsewhere.body);
    let before = minted(&harness).await;
    let person = person_of(&harness, "H-705").await.to_string();

    // A consumer and a reader, by GET and by POST.
    for client in [EHR, COHORT] {
        for method in [Method::GET, Method::POST] {
            let by = (method, client);
            let of_old =
                from_pseudonym(&harness, by.clone(), (NAMESPACE, &old), &[NAMESPACE]).await;
            assert_eq!(
                (vec![current.clone()], Vec::new()),
                current_and_old(&of_old),
                "the older one finds the current one, and is not repeated"
            );
            let of_current =
                from_pseudonym(&harness, by, (NAMESPACE, &current), &[NAMESPACE]).await;
            assert_eq!(
                (Vec::new(), vec![old.clone()]),
                current_and_old(&of_current),
                "the current one finds the older one"
            );
            for answer in [of_old, of_current] {
                let parameters = answer.json()["parameter"].clone();
                assert_eq!(Some(1), parameters.as_array().map(Vec::len), "{parameters}");
                for kept in ["\"targetId\"", "H-705", "L-704", RESEARCH, person.as_str()] {
                    assert!(!answer.body.contains(kept), "{kept} is in the answer");
                }
            }
        }
    }
    assert_eq!(before, minted(&harness).await, "the question mints nothing");

    let seen = super::merges::revert_preview(&harness, &merge).await;
    // The one for research was made while both were one, so it is asked whose it is (#1466).
    let asked = super::merges::revert(&harness, &merge, &seen).await;
    assert_eq!(StatusCode::CONFLICT, asked.status, "{}", asked.body);
    let body = format!(
        r#"{{"survivor_version":"{}","pseudonyms":"unknown","reason":"two patients"}}"#,
        seen.survivor.version
    );
    let uri = format!("/operator/merges/{merge}/revert");
    let undone = super::operator::post(&harness, &uri, &body).await;
    assert_eq!(StatusCode::OK, undone.status, "{}", undone.body);
    for own in [&current, &old] {
        let source = (NAMESPACE, own.as_str());
        let alone = from_pseudonym(&harness, (Method::GET, EHR), source, &[NAMESPACE]).await;
        assert_eq!(
            (Vec::new(), Vec::new()),
            current_and_old(&alone),
            "after the merge is undone each stands alone"
        );
    }
}

#[tokio::test]
async fn every_other_question_about_a_pseudonym_is_refused_alike() {
    if !e2e_enabled() {
        return;
    }
    let harness = started().await;
    research(&harness).await;
    let ([current, _], _) = merged(&harness).await;
    let unknown = Uuid::now_v7().to_string();
    let elsewhere = ask(&harness, REGISTRY, "H-705", &[RESEARCH]).await;
    let elsewhere = super::pseudonyms::pseudonyms_in(&elsewhere, RESEARCH).remove(0);

    // The refusal says nothing of whether the pseudonym exists.
    for (client, targets) in [
        (OTHER, &[NAMESPACE][..]),
        (REGISTRY, &[NAMESPACE][..]),
        (EHR, &[][..]),
        (EHR, &[LABORATORY_DOMAIN][..]),
        (EHR, &[NAMESPACE, LABORATORY_DOMAIN][..]),
        (EHR, &[NAMESPACE, RESEARCH][..]),
    ] {
        let mut answers = Vec::new();
        for value in [&current, &unknown] {
            let source = (NAMESPACE, value.as_str());
            let answer = from_pseudonym(&harness, (Method::GET, client), source, targets).await;
            assert_eq!(
                StatusCode::BAD_REQUEST,
                answer.status,
                "{client} {targets:?}"
            );
            assert_eq!(
                "sourceIdentifier Assigning Authority not found",
                answer.issue().1
            );
            answers.push(answer.body);
        }
        assert_eq!(answers[0], answers[1], "{client} {targets:?}");
    }

    // A client the domain names cannot tell why a value finds nobody.
    let mut answers = Vec::new();
    for value in [unknown.as_str(), elsewhere.as_str(), "H-705"] {
        let source = (NAMESPACE, value);
        let answer = from_pseudonym(&harness, (Method::GET, EHR), source, &[NAMESPACE]).await;
        assert_eq!(StatusCode::NOT_FOUND, answer.status, "{}", answer.body);
        answers.push(answer.body);
    }
    assert!(
        answers.iter().all(|body| *body == answers[0]),
        "{answers:?}"
    );
}

#[tokio::test]
async fn a_pseudonym_alone_finds_no_other_and_its_query_is_audited() {
    if !e2e_enabled() {
        return;
    }
    let harness = started().await;
    hospital(&harness, "H-705", "Kroonenberg").await;
    let own = pseudonyms(&ask(&harness, EHR, "H-705", &[NAMESPACE]).await).remove(0);
    let audited = harness.audit_texts().await;

    let source = (NAMESPACE, own.as_str());
    let answer = from_pseudonym(&harness, (Method::GET, EHR), source, &[NAMESPACE]).await;
    assert_eq!((Vec::new(), Vec::new()), current_and_old(&answer));
    assert!(
        answer.json().get("parameter").is_none(),
        "FHIR JSON has no empty array: {}",
        answer.body
    );

    let mut records = harness.audit_texts().await;
    records.retain(|record| !audited.contains(record));
    assert_eq!(1, records.len(), "one record of the query");
    let record = records.remove(0);
    assert!(
        record.contains("IHE.PIXm.Query.Audit.Manager") && record.contains(NAMESPACE),
        "the record names the source as one of the pseudonymisation domain"
    );
}
