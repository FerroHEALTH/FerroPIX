// SPDX-FileCopyrightText: Cadasto B.V.
// SPDX-License-Identifier: BUSL-1.1

//! What a number two records share says of them (#1253), over PostgreSQL 19.
//!
//! Behind `FERROPIX_E2E`: a shared number joins two records only when they
//! also state one name and one birth date, in every authoritative domain; the
//! rest waits for a steward, whose link settles it; and the persons a number
//! alone joined before are listed and can be taken apart. Every name, date
//! and identifier is synthetic.

use ferropix_operator_api::patient::IdentifierType;
use ferropix_server::config::section::domain::{DomainKind, DomainSeed};
use ferropix_server::store::unconfirmed::{Unconfirmed, unconfirmed};
use ferropix_testkit::containers::e2e_enabled;
use ferropix_testkit::synthetic::{HOSPITAL_DOMAIN, LABORATORY_DOMAIN, PRACTICE_DOMAIN};
use fhir_types::codec::Value as Document;
use http::{Method, StatusCode};
use uuid::Uuid;

use super::decisions::{body, candidate, decide, fed, queue};
use super::feeds::condition;
use super::merges::{revert, revert_preview};
use super::pixm::{Harness, SOURCE, synthetic_seeds};
use super::{BSN_SYSTEM, bsn};

/// A domain of passport numbers, of which a person may hold several, invented
/// for these cases.
const PASSPORTS: &str = "urn:oid:2.999.1.9";

/// A number typed for want of a real one. It passes the BSN's own proof.
const FILLER: &str = "000000000";

/// A patient as one Source states it, known by one number.
#[derive(Clone, Copy)]
struct Stated {
    /// The family names, each a name of its own.
    families: &'static [&'static str],
    /// The given name.
    given: Option<&'static str>,
    /// The birth date.
    birth: Option<&'static str>,
    /// The gender.
    gender: Option<&'static str>,
}

/// Ada Wolderink, born in 1966.
const ADA: Stated = Stated {
    families: &["Wolderink"],
    given: Some("Ada"),
    birth: Some("1966-08-17"),
    gender: Some("female"),
};

impl Stated {
    /// Feeds the patient as `value` of `system`, carrying `number` in
    /// `numbers`.
    async fn feed(self, harness: &Harness, system: &str, value: &str, numbers: &str, number: &str) {
        let given = self
            .given
            .map_or_default(|given| format!(r#","given":["{given}"]"#));
        let names = self
            .families
            .iter()
            .map(|family| format!(r#"{{"family":"{family}"{given}}}"#))
            .collect::<Vec<_>>()
            .join(",");
        let names = if names.is_empty() {
            names
        } else {
            format!(r#","name":[{names}]"#)
        };
        let birth = self
            .birth
            .map_or_default(|birth| format!(r#","birthDate":"{birth}""#));
        let gender = self
            .gender
            .map_or_default(|gender| format!(r#","gender":"{gender}""#));
        let patient: Document = serde_json::from_str(&format!(
            r#"{{"resourceType":"Patient","identifier":[{{"system":"{system}","value":"{value}"}},{{"system":"{numbers}","value":"{number}"}}]{names}{birth}{gender}}}"#
        ))
        .expect("a patient");
        fed(harness, system, value, &patient).await;
    }
}

/// A harness with the passports' domain beside the synthetic ones.
async fn started() -> Harness {
    let mut seeds = synthetic_seeds();
    seeds.push(DomainSeed {
        system: PASSPORTS.to_owned(),
        name: String::from("Synthetic passports"),
        kind: DomainKind::Authoritative,
        identifier_type: IdentifierType::Ppn,
        source_client_id: SOURCE.to_owned(),
        sensitive: true,
    });
    Harness::start(seeds).await
}

/// The person the open link of the record of `value` names.
async fn person_of(harness: &Harness, value: &str) -> Uuid {
    sqlx::query_scalar(
        "SELECT l.person_id FROM pix.link l
         JOIN pix.source_record r ON r.id = l.record_id
         WHERE upper_inf(l.valid) AND r.identifier_value = $1",
    )
    .bind(value)
    .fetch_one(harness.store.pool())
    .await
    .expect("the record's person")
}

/// What the store lists as joined by a number alone.
async fn listed(harness: &Harness) -> Vec<Unconfirmed> {
    unconfirmed(&harness.store).await.expect("the list reads")
}

#[tokio::test]
async fn a_shared_number_alone_joins_nobody_in_any_domain() {
    if !e2e_enabled() {
        return;
    }
    let harness = started().await;
    let cases = [
        (
            "another name",
            Stated {
                families: &["Voorbeeld"],
                given: Some("Bram"),
                ..ADA
            },
        ),
        (
            "another birth day",
            Stated {
                birth: Some("1966-08-18"),
                ..ADA
            },
        ),
        (
            "another family name",
            Stated {
                families: &["Voorbeeld"],
                ..ADA
            },
        ),
        (
            "a twin",
            Stated {
                given: Some("Eva"),
                ..ADA
            },
        ),
        ("no birth date", Stated { birth: None, ..ADA }),
        (
            "a birth year alone",
            Stated {
                birth: Some("1966"),
                ..ADA
            },
        ),
        ("no given name", Stated { given: None, ..ADA }),
        (
            "no name",
            Stated {
                families: &[],
                ..ADA
            },
        ),
    ];
    for (domain, numbers) in [BSN_SYSTEM, PASSPORTS].into_iter().enumerate() {
        for (index, (case, other)) in cases.iter().enumerate() {
            let shared = bsn(domain * cases.len() + index).expose().to_owned();
            let (first, second) = (format!("H-{domain}{index}"), format!("L-{domain}{index}"));
            ADA.feed(&harness, HOSPITAL_DOMAIN, &first, numbers, &shared)
                .await;
            other
                .feed(&harness, LABORATORY_DOMAIN, &second, numbers, &shared)
                .await;
            assert_ne!(
                person_of(&harness, &first).await,
                person_of(&harness, &second).await,
                "{case} in {numbers}"
            );
            let named: i64 = sqlx::query_scalar(
                "SELECT count(*) FROM pix.candidate c
                 JOIN pix.source_record a ON a.id = c.record_a
                 JOIN pix.source_record b ON b.id = c.record_b
                 WHERE c.status = 'open' AND a.identifier_value = ANY($1)
                   AND b.identifier_value = ANY($1)",
            )
            .bind(vec![first, second])
            .fetch_one(harness.store.pool())
            .await
            .expect("the pair counts");
            assert_eq!(1, named, "{case} waits for a steward");
        }
    }
    let merges: i64 = sqlx::query_scalar("SELECT count(*) FROM pix.merge")
        .fetch_one(harness.store.pool())
        .await
        .expect("the merges count");
    assert_eq!(0, merges, "no feed joined two persons");
}

#[tokio::test]
async fn a_number_typed_for_two_patients_queues_the_pair_and_says_why() {
    if !e2e_enabled() {
        return;
    }
    let harness = started().await;
    let bram = Stated {
        families: &["Voorbeeld"],
        given: Some("Bram"),
        birth: Some("1966-01-02"),
        gender: None,
    };
    ADA.feed(&harness, HOSPITAL_DOMAIN, "H-1", BSN_SYSTEM, FILLER)
        .await;
    bram.feed(&harness, LABORATORY_DOMAIN, "L-1", BSN_SYSTEM, FILLER)
        .await;
    assert_ne!(
        person_of(&harness, "H-1").await,
        person_of(&harness, "L-1").await
    );
    let queued = queue(&harness, "").await;
    assert_eq!(1, queued.total);
    let read = candidate(&harness, &queued.rows[0].id).await;
    assert_eq!(vec!["number_alone"], read.evidence.conflicts);
    let asked = harness.pix_get(BSN_SYSTEM, FILLER, &[]).await;
    assert_eq!(
        StatusCode::CONFLICT,
        asked.status,
        "the number names nobody: {}",
        asked.body
    );
}

#[tokio::test]
async fn a_shared_number_joins_records_of_one_name_and_birth_date() {
    if !e2e_enabled() {
        return;
    }
    let harness = started().await;
    let number = bsn(0).expose().to_owned();
    let both = Stated {
        families: &["Voorbeeld", "Wolderink"],
        gender: None,
        ..ADA
    };
    ADA.feed(&harness, HOSPITAL_DOMAIN, "H-1", BSN_SYSTEM, &number)
        .await;
    both.feed(&harness, LABORATORY_DOMAIN, "L-1", BSN_SYSTEM, &number)
        .await;
    let person = person_of(&harness, "H-1").await;
    assert_eq!(person, person_of(&harness, "L-1").await, "both names");
    let married = Stated {
        families: &["Voorbeeld"],
        ..ADA
    };
    married
        .feed(&harness, PRACTICE_DOMAIN, "P-1", BSN_SYSTEM, &number)
        .await;
    assert_eq!(
        person,
        person_of(&harness, "P-1").await,
        "one record of the person that agrees is enough"
    );
    assert_eq!(Vec::<Unconfirmed>::new(), listed(&harness).await);
}

#[tokio::test]
async fn a_steward_s_link_over_another_family_name_is_asked_once() {
    if !e2e_enabled() {
        return;
    }
    let harness = started().await;
    let number = bsn(0).expose().to_owned();
    let married = Stated {
        families: &["Voorbeeld"],
        ..ADA
    };
    ADA.feed(&harness, HOSPITAL_DOMAIN, "H-1", BSN_SYSTEM, &number)
        .await;
    married
        .feed(&harness, LABORATORY_DOMAIN, "L-1", BSN_SYSTEM, &number)
        .await;
    let queued = queue(&harness, "").await;
    assert_eq!(1, queued.total);
    let read = candidate(&harness, &queued.rows[0].id).await;
    let answer = decide(&harness, &read.id, &body("link", &read, "")).await;
    assert_eq!(StatusCode::OK, answer.status, "{}", answer.body);
    let person = person_of(&harness, "H-1").await;
    let later = Stated {
        gender: None,
        ..married
    };
    later
        .feed(&harness, LABORATORY_DOMAIN, "L-1", BSN_SYSTEM, &number)
        .await;
    ADA.feed(&harness, HOSPITAL_DOMAIN, "H-1", BSN_SYSTEM, &number)
        .await;
    assert_eq!(person, person_of(&harness, "H-1").await);
    assert_eq!(person, person_of(&harness, "L-1").await);
    assert_eq!(0, queue(&harness, "").await.total, "nobody is asked again");
}

#[tokio::test]
async fn the_persons_a_number_alone_joined_are_listed_and_taken_apart() {
    if !e2e_enabled() {
        return;
    }
    let harness = started().await;
    let (by_merge, on_arrival) = (bsn(0).expose().to_owned(), bsn(1).expose().to_owned());
    // The two ways a number joined: a merge of two persons, and a record
    // that joined one as it arrived. A later name stands for the one an
    // earlier release did not compare.
    let other = Stated {
        families: &["Voorbeeld"],
        given: Some("Eva"),
        ..ADA
    };
    ADA.feed(&harness, HOSPITAL_DOMAIN, "H-1", BSN_SYSTEM, &by_merge)
        .await;
    ADA.feed(&harness, LABORATORY_DOMAIN, "L-1", PASSPORTS, "SYN-1")
        .await;
    ADA.feed(&harness, LABORATORY_DOMAIN, "L-1", BSN_SYSTEM, &by_merge)
        .await;
    ADA.feed(&harness, HOSPITAL_DOMAIN, "H-2", BSN_SYSTEM, &on_arrival)
        .await;
    ADA.feed(&harness, LABORATORY_DOMAIN, "L-2", BSN_SYSTEM, &on_arrival)
        .await;
    assert_eq!(
        Vec::<Unconfirmed>::new(),
        listed(&harness).await,
        "records that agree are not listed"
    );
    other
        .feed(&harness, LABORATORY_DOMAIN, "L-1", BSN_SYSTEM, &by_merge)
        .await;
    other
        .feed(&harness, LABORATORY_DOMAIN, "L-2", BSN_SYSTEM, &on_arrival)
        .await;
    let found = listed(&harness).await;
    let mut persons: Vec<Uuid> = found.iter().map(|found| found.person).collect();
    persons.sort();
    let mut expected = vec![
        person_of(&harness, "H-1").await,
        person_of(&harness, "H-2").await,
    ];
    expected.sort();
    assert_eq!(expected, persons);
    assert!(found.iter().all(|found| found.records == 2));
    let to_undo: Vec<Uuid> = found.iter().filter_map(|found| found.merge).collect();
    assert_eq!(1, to_undo.len(), "one of them by a merge");
    let merge = to_undo[0].to_string();
    let seen = revert_preview(&harness, &merge).await;
    let undone = revert(&harness, &merge, &seen).await;
    assert_eq!(StatusCode::OK, undone.status, "{}", undone.body);
    let removal = format!("/fhir/Patient?{}", condition(LABORATORY_DOMAIN, "L-2"));
    let removed = harness
        .send(Method::DELETE, &removal, Some(&harness.source()), &[], None)
        .await;
    assert!(removed.status.is_success(), "{}", removed.body);
    for (value, number) in [("L-1", &by_merge), ("L-2", &on_arrival)] {
        other
            .feed(&harness, LABORATORY_DOMAIN, value, BSN_SYSTEM, number)
            .await;
    }
    for (first, second) in [("H-1", "L-1"), ("H-2", "L-2")] {
        assert_ne!(
            person_of(&harness, first).await,
            person_of(&harness, second).await,
            "{first} and {second} stay apart with the next message"
        );
    }
    assert_eq!(Vec::<Unconfirmed>::new(), listed(&harness).await);
}
