// SPDX-FileCopyrightText: Cadasto B.V.
// SPDX-License-Identifier: BUSL-1.1

//! Two persons that hold different national numbers, over PostgreSQL 19
//! (#1228, #1229, #1230), behind `FERROPIX_E2E`: no feed joins them, with
//! `auto_link` on or by another identifier they share, whichever of their
//! records holds the number; a steward's link and merge of them is refused
//! and writes nothing, and the pair and the preview name both numbers. A
//! retired number neither links nor conflicts, and a type a person may hold
//! several of is no conflict. The cases of the floor hold what the scorer
//! may link alone at all.
//!
//! Every name, date and identifier is synthetic.

use ferropix_operator_api::candidate::{Candidate, IdentifierConflict};
use ferropix_operator_api::patient::{Grade, IdentifierType};
use ferropix_operator_api::persons::TwoNumbers;
use ferropix_server::config::section::domain::{DomainKind, DomainSeed};
use ferropix_testkit::containers::e2e_enabled;
use ferropix_testkit::synthetic::{HOSPITAL_DOMAIN, LABORATORY_DOMAIN, PRACTICE_DOMAIN};
use fhir_types::codec::Value as Document;
use http::StatusCode;

use super::decisions::{body, candidate, decide, fed, queue};
use super::ended::{begun, over};
use super::merges::{merge, preview};
use super::operator::{document, get};
use super::pixm::{Answer, Harness, SOURCE, synthetic_seeds};
use super::{BSN_SYSTEM, bsn};

/// A domain of passport numbers, invented for these cases.
const PASSPORTS: &str = "urn:oid:2.999.1.9";

/// A domain of the national numbers of another country, invented for these
/// cases.
pub(super) const ABROAD: &str = "urn:oid:2.999.1.8";

/// The synthetic BSN at `index`.
fn number(index: usize) -> String {
    bsn(index).expose().to_owned()
}

/// The seeds with two more authoritative domains beside the synthetic ones:
/// the passports, of a type one person may hold several of, and the numbers of
/// another country, of which a person has one.
pub(super) fn seeds() -> Vec<DomainSeed> {
    let authoritative = |system: &str, name: &str, identifier_type| DomainSeed {
        system: system.to_owned(),
        name: name.to_owned(),
        kind: DomainKind::Authoritative,
        identifier_type,
        source_client_id: SOURCE.to_owned(),
        sensitive: true,
        time_zone: None,
    };
    let mut seeds = synthetic_seeds();
    seeds.push(authoritative(
        PASSPORTS,
        "Synthetic passports",
        IdentifierType::Ppn,
    ));
    seeds.push(authoritative(
        ABROAD,
        "Synthetic numbers abroad",
        IdentifierType::Ni,
    ));
    seeds
}

/// A harness with `auto_link` as given.
async fn started(auto_link: bool) -> Harness {
    Harness::start_with(seeds(), |settings| {
        settings.matching.auto_link = auto_link;
    })
    .await
}

/// A patient of one household, as one Source states it.
struct Stated {
    /// The Source's domain.
    system: &'static str,
    /// Its number for the patient.
    value: String,
    /// The given names.
    given: &'static [&'static str],
    /// The gender, when stated.
    gender: Option<&'static str>,
    /// The household, which sets the birth year and the postal code.
    household: usize,
    /// The other identifiers, as JSON objects.
    carried: Vec<String>,
}

impl Stated {
    /// Returns Ada of `system`, a woman, known there as `value`.
    fn ada(system: &'static str, value: &str) -> Self {
        Self {
            system,
            value: value.to_owned(),
            given: &["Ada"],
            gender: Some("female"),
            household: 0,
            carried: Vec::new(),
        }
    }

    /// Returns this patient carrying `value` in `system`, with the members
    /// `more`.
    fn carrying(mut self, system: &str, value: &str, more: &str) -> Self {
        self.carried.push(format!(
            r#"{{"system":"{system}","value":"{value}"{more}}}"#
        ));
        self
    }

    /// Feeds the patient.
    async fn feed(self, harness: &Harness) {
        let own = format!(r#"{{"system":"{}","value":"{}"}}"#, self.system, self.value);
        let identifiers = std::iter::once(own)
            .chain(self.carried)
            .collect::<Vec<_>>()
            .join(",");
        let given = if self.given.is_empty() {
            String::new()
        } else {
            format!(r#","given":["{}"]"#, self.given.join(r#"",""#))
        };
        let gender = self
            .gender
            .map_or_default(|gender| format!(r#""gender":"{gender}","#));
        let household = self.household;
        let patient: Document = serde_json::from_str(&format!(
            r#"{{"resourceType":"Patient","identifier":[{identifiers}],"name":[{{"family":"Wolderink"{given}}}],{gender}"birthDate":"{}-08-17","address":[{{"line":["Proefkade 12"],"city":"Proefdorp","postalCode":"99{household:02}ZZ"}}]}}"#,
            1960 + household
        ))
        .expect("a patient");
        fed(harness, self.system, &self.value, &patient).await;
    }
}

/// The person the record of `value` is in.
async fn person_of(harness: &Harness, value: &str) -> String {
    sqlx::query_scalar(
        "SELECT l.person_id::text FROM pix.link l
         JOIN pix.source_record r ON r.id = l.record_id
         WHERE upper_inf(l.valid) AND r.identifier_value = $1",
    )
    .bind(value)
    .fetch_one(harness.store.pool())
    .await
    .expect("the record's person")
}

/// The merges made.
async fn merges(harness: &Harness) -> i64 {
    sqlx::query_scalar("SELECT count(*) FROM pix.merge")
        .fetch_one(harness.store.pool())
        .await
        .expect("the merges count")
}

/// The one candidate in the queue.
async fn waiting(harness: &Harness) -> Candidate {
    let queued = queue(harness, "").await;
    assert_eq!(1, queued.total, "one candidate");
    candidate(harness, &queued.rows[0].id).await
}

/// The problem type `answer` refuses with.
fn refused_as(answer: &Answer) -> String {
    let problem: ferropix_operator_api::problem::Problem =
        serde_json::from_str(&answer.body).expect("a problem");
    problem.slug().unwrap_or_default().to_owned()
}

/// Feeds Ada of the hospital with the BSN `first` and Ada of the laboratory
/// with `second`, alike in everything else.
async fn two_numbers(harness: &Harness, first: &str, second: &str) {
    Stated::ada(HOSPITAL_DOMAIN, "H-1")
        .carrying(BSN_SYSTEM, first, "")
        .feed(harness)
        .await;
    Stated::ada(LABORATORY_DOMAIN, "L-1")
        .carrying(BSN_SYSTEM, second, "")
        .feed(harness)
        .await;
}

#[tokio::test]
async fn a_certain_pair_with_two_national_numbers_never_links_alone() {
    if !e2e_enabled() {
        return;
    }
    let harness = started(true).await;
    two_numbers(&harness, &number(0), &number(1)).await;
    assert_eq!(0, merges(&harness).await, "nothing links the two");
    let held = waiting(&harness).await;
    assert_eq!(Grade::Certain, held.grade, "whatever the pair scores");
    assert_eq!(vec!["authoritative_identifier"], held.evidence.conflicts);
}

#[tokio::test]
async fn a_number_another_record_of_the_person_holds_keeps_a_pair_apart_too() {
    if !e2e_enabled() {
        return;
    }
    let harness = started(true).await;
    Stated::ada(HOSPITAL_DOMAIN, "H-1")
        .carrying(BSN_SYSTEM, &number(0), "")
        .feed(&harness)
        .await;
    Stated::ada(LABORATORY_DOMAIN, "L-1").feed(&harness).await;
    assert_eq!(
        person_of(&harness, "H-1").await,
        person_of(&harness, "L-1").await,
        "a record that states no number links on its score"
    );
    Stated::ada(PRACTICE_DOMAIN, "P-1")
        .carrying(BSN_SYSTEM, &number(1), "")
        .feed(&harness)
        .await;
    assert_ne!(
        person_of(&harness, "L-1").await,
        person_of(&harness, "P-1").await,
        "the laboratory's record states no number, and its person holds another"
    );
    let queued = queue(&harness, "").await;
    assert_eq!(2, queued.total, "a candidate for each record of the person");
    for row in &queued.rows {
        let held = candidate(&harness, &row.id).await;
        assert_eq!(vec!["authoritative_identifier"], held.evidence.conflicts);
    }
}

#[tokio::test]
async fn an_identifier_two_persons_share_does_not_join_them_over_two_national_numbers() {
    if !e2e_enabled() {
        return;
    }
    let harness = started(false).await;
    Stated::ada(HOSPITAL_DOMAIN, "H-1")
        .carrying(BSN_SYSTEM, &number(0), "")
        .carrying(PASSPORTS, "SYN-1", "")
        .feed(&harness)
        .await;
    Stated::ada(LABORATORY_DOMAIN, "L-1")
        .carrying(BSN_SYSTEM, &number(1), "")
        .carrying(PASSPORTS, "SYN-2", "")
        .feed(&harness)
        .await;
    Stated::ada(PRACTICE_DOMAIN, "P-1")
        .carrying(PASSPORTS, "SYN-1", "")
        .carrying(PASSPORTS, "SYN-2", "")
        .feed(&harness)
        .await;
    let (hospital, laboratory) = (
        person_of(&harness, "H-1").await,
        person_of(&harness, "L-1").await,
    );
    assert_ne!(hospital, laboratory, "the passports join no two numbers");
    assert_eq!(
        hospital,
        person_of(&harness, "P-1").await,
        "the record joins the person made first"
    );
    super::assert_blocks_mirror(harness.store.pool(), "a person held apart").await;
    let named: Vec<Vec<u8>> =
        sqlx::query_scalar("SELECT evidence FROM pix.candidate WHERE status = 'open'")
            .fetch_all(harness.store.pool())
            .await
            .expect("the candidates read");
    assert!(
        named.iter().any(|stored| {
            let evidence =
                ferropix_server::store::evidence::unpack(stored).expect("the evidence reads");
            evidence.blocking_key.is_none()
                && evidence.conflicts
                    == [ferropix_server::matching::conflict::Conflict::AuthoritativeIdentifier]
        }),
        "the pair the passport names waits for a steward"
    );
}

#[tokio::test]
async fn two_numbers_of_a_type_a_person_may_hold_several_of_are_no_conflict() {
    if !e2e_enabled() {
        return;
    }
    let harness = started(true).await;
    Stated::ada(HOSPITAL_DOMAIN, "H-1")
        .carrying(PASSPORTS, "SYN-1", "")
        .feed(&harness)
        .await;
    Stated::ada(LABORATORY_DOMAIN, "L-1")
        .carrying(PASSPORTS, "SYN-2", "")
        .feed(&harness)
        .await;
    assert_eq!(
        person_of(&harness, "H-1").await,
        person_of(&harness, "L-1").await
    );
}

#[tokio::test]
async fn a_retired_number_neither_links_nor_conflicts() {
    if !e2e_enabled() {
        return;
    }
    let harness = started(false).await;
    let ways = [
        r#","use":"old""#,
        r#","period":{"start":"2001-01-01","end":"2020-12-31"}"#,
    ];
    for (household, retired) in ways.into_iter().enumerate() {
        let (wrong, right) = (number(2 * household), number(2 * household + 1));
        let ada = |system, letter: &str| Stated {
            household,
            ..Stated::ada(system, &format!("{letter}-{household}"))
        };
        ada(HOSPITAL_DOMAIN, "H")
            .carrying(BSN_SYSTEM, &wrong, "")
            .feed(&harness)
            .await;
        let laboratory = format!("L-{household}");
        ada(LABORATORY_DOMAIN, "L")
            .carrying(BSN_SYSTEM, &wrong, retired)
            .carrying(BSN_SYSTEM, &right, "")
            .feed(&harness)
            .await;
        assert_ne!(
            person_of(&harness, &format!("H-{household}")).await,
            person_of(&harness, &laboratory).await,
            "a corrected number does not link its record to the person it was wrong for: {retired}"
        );
        let answered = harness
            .pix_get(LABORATORY_DOMAIN, &laboratory, &[BSN_SYSTEM])
            .await;
        assert_eq!(
            vec![format!("{BSN_SYSTEM}|{right}")],
            answered.identifiers().into_iter().collect::<Vec<_>>(),
            "ITI-83 answers the current number alone: {retired}"
        );
        ada(PRACTICE_DOMAIN, "P")
            .carrying(BSN_SYSTEM, &right, "")
            .feed(&harness)
            .await;
        assert_eq!(
            person_of(&harness, &laboratory).await,
            person_of(&harness, &format!("P-{household}")).await,
            "the retired number is no conflict: {retired}"
        );
    }
}

#[tokio::test]
async fn what_a_scored_pair_lacks_or_differs_in_sends_it_to_a_steward() {
    if !e2e_enabled() {
        return;
    }
    let harness = started(true).await;
    let (woman, man) = (Some("female"), Some("male"));
    let cases: [(&str, &'static [&'static str], &'static [&'static str], _, _); 5] = [
        ("twins", &["Anna", "Maria"], &["Eva", "Maria"], woman, woman),
        ("a boy and a girl", &["Anna"], &["Bram"], woman, man),
        (
            "a similar given name",
            &["Marieke"],
            &["Marieken"],
            None,
            None,
        ),
        ("another gender", &["Anna"], &["Anna"], woman, man),
        ("no given name", &["Anna"], &[], woman, woman),
    ];
    for (household, (case, first, second, one, other)) in cases.into_iter().enumerate() {
        for (system, letter, given, gender) in [
            (HOSPITAL_DOMAIN, "H", first, one),
            (LABORATORY_DOMAIN, "L", second, other),
        ] {
            Stated {
                given,
                gender,
                household,
                ..Stated::ada(system, &format!("{letter}-{household}"))
            }
            .feed(&harness)
            .await;
        }
        assert_eq!(0, merges(&harness).await, "{case}: nothing links alone");
        let queued = queue(&harness, "?grade=certain").await;
        assert_eq!(
            u64::try_from(household + 1).expect("a count"),
            queued.total,
            "{case}: the scorer is certain, and a steward decides"
        );
    }
}

#[tokio::test]
async fn a_steward_s_link_over_two_national_numbers_is_refused_and_writes_nothing() {
    if !e2e_enabled() {
        return;
    }
    let harness = started(false).await;
    for (system, value, national) in [
        (HOSPITAL_DOMAIN, "H-1", "SYN-A-333"),
        (LABORATORY_DOMAIN, "L-1", "SYN-B-333"),
    ] {
        Stated::ada(system, value)
            .carrying(ABROAD, national, "")
            .feed(&harness)
            .await;
    }
    let read = waiting(&harness).await;
    let conflict = read.link.conflicts.first().expect("the page names it");
    assert_eq!(ABROAD, conflict.domain.system);
    assert_eq!((1, 1), (conflict.first.len(), conflict.second.len()));
    assert_eq!(
        conflict.first, conflict.second,
        "the mask shows the two alike"
    );
    assert_eq!(
        2,
        read.link.authoritative.len(),
        "both numbers are listed, though they end alike"
    );
    let records = harness.records().await;
    let answer = decide(&harness, &read.id, &body("link", &read, "")).await;
    assert_eq!(StatusCode::CONFLICT, answer.status, "{}", answer.body);
    assert_eq!("identifier-conflict", refused_as(&answer));
    assert_eq!(0, merges(&harness).await, "no merge");
    assert_eq!(records, harness.records().await, "no record of a decision");
    let after = waiting(&harness).await;
    assert_eq!(read.status, after.status, "the pair still waits");
    let apart = decide(&harness, &read.id, &body("not-a-match", &read, "")).await;
    assert_eq!(StatusCode::OK, apart.status, "{}", apart.body);
}

#[tokio::test]
async fn a_merge_over_two_national_numbers_is_refused_and_its_preview_names_them() {
    if !e2e_enabled() {
        return;
    }
    let harness = started(false).await;
    let (first, second) = (number(2), number(3));
    two_numbers(&harness, &first, &second).await;
    let (survivor, merged) = (
        person_of(&harness, "H-1").await,
        person_of(&harness, "L-1").await,
    );
    let seen = preview(&harness, &survivor, &merged).await;
    let conflict = seen.conflicts.first().expect("the preview names it");
    let last = |number: &str| number.get(6..).unwrap_or_default().to_owned();
    assert_eq!(
        (vec![last(&first)], vec![last(&second)]),
        (
            conflict.first.iter().map(|m| m.0.clone()).collect(),
            conflict.second.iter().map(|m| m.0.clone()).collect()
        ),
        "the survivor's number first"
    );
    for party in [&seen.survivor, super::merges::merged_of(&seen)] {
        assert_eq!(Some("Ada Wolderink"), party.summary.name.as_deref());
        assert_eq!(Some("1960-08-17"), party.summary.birth_date.as_deref());
        assert_eq!(Some("female"), party.summary.gender.as_deref());
        assert_eq!(2, party.identifiers.len(), "its own number and the BSN");
    }
    let answer = merge(&harness, &seen).await;
    assert_eq!(StatusCode::CONFLICT, answer.status, "{}", answer.body);
    assert_eq!("identifier-conflict", refused_as(&answer));
    assert_eq!(0, merges(&harness).await, "nothing was merged");
}

/// Feeds Ada of the hospital with the BSN at `0` until a far day and the one at `1` from
/// the day after it.
async fn renumbered(harness: &Harness) {
    Stated::ada(HOSPITAL_DOMAIN, "H-1")
        .carrying(BSN_SYSTEM, &number(0), r#","period":{"end":"2999-01-01"}"#)
        .carrying(
            BSN_SYSTEM,
            &number(1),
            r#","period":{"start":"2999-01-02"}"#,
        )
        .feed(harness)
        .await;
}

/// The persons the server counts that hold two numbers of a domain that gives one.
async fn with_two(harness: &Harness) -> u64 {
    let answer = get(harness, "/operator/persons/two-numbers").await;
    document::<TwoNumbers>(&answer, "the count").persons
}

#[tokio::test]
async fn a_feed_joins_on_the_number_that_began_before_the_pass_has_run() {
    if !e2e_enabled() {
        return;
    }
    let harness = started(true).await;
    renumbered(&harness).await;
    over(&harness).await;
    assert_eq!(1, begun(&harness).await);
    Stated::ada(LABORATORY_DOMAIN, "L-1")
        .carrying(BSN_SYSTEM, &number(1), "")
        .feed(&harness)
        .await;
    assert_eq!(
        person_of(&harness, "H-1").await,
        person_of(&harness, "L-1").await,
        "the number that is over contradicts nobody"
    );
    Stated::ada(PRACTICE_DOMAIN, "P-1")
        .carrying(BSN_SYSTEM, &number(0), "")
        .feed(&harness)
        .await;
    assert_ne!(
        person_of(&harness, "H-1").await,
        person_of(&harness, "P-1").await,
        "the number that began contradicts another one"
    );
}

#[tokio::test]
async fn a_steward_merges_two_persons_by_their_numbers_of_today_before_the_pass_has_run() {
    if !e2e_enabled() {
        return;
    }
    let harness = started(false).await;
    renumbered(&harness).await;
    Stated::ada(LABORATORY_DOMAIN, "L-1")
        .carrying(BSN_SYSTEM, &number(1), "")
        .feed(&harness)
        .await;
    let (survivor, merged) = (
        person_of(&harness, "H-1").await,
        person_of(&harness, "L-1").await,
    );
    assert_ne!(survivor, merged, "two numbers");
    let read = waiting(&harness).await;
    assert_eq!(1, read.link.conflicts.len(), "the page names them");
    assert_eq!(1, begun(&harness).await);
    assert_eq!(1, with_two(&harness).await, "the old number and the new");
    over(&harness).await;
    assert_eq!(0, with_two(&harness).await, "the new number alone");
    let read = waiting(&harness).await;
    assert!(read.link.conflicts.is_empty(), "{:?}", read.link.conflicts);
    let seen = preview(&harness, &survivor, &merged).await;
    assert!(seen.conflicts.is_empty(), "{:?}", seen.conflicts);
    let answer = merge(&harness, &seen).await;
    assert_eq!(StatusCode::OK, answer.status, "{}", answer.body);
    assert_eq!(1, merges(&harness).await);
}

#[tokio::test]
async fn a_preview_shows_the_record_the_person_s_page_shows() {
    if !e2e_enabled() {
        return;
    }
    let harness = started(false).await;
    let national = number(4);
    // The two join under one name, and the national number's record states
    // another one later.
    for given in ["Ada", "Adelheid"] {
        let own: Document = serde_json::from_str(&format!(
            r#"{{"resourceType":"Patient","identifier":[{{"system":"{BSN_SYSTEM}","value":"{national}"}}],"name":[{{"family":"Wolderink","given":["{given}"]}}],"gender":"female","birthDate":"1960-08-17"}}"#
        ))
        .expect("a patient");
        fed(&harness, BSN_SYSTEM, &national, &own).await;
        Stated::ada(HOSPITAL_DOMAIN, "H-1")
            .carrying(BSN_SYSTEM, &national, "")
            .feed(&harness)
            .await;
    }
    Stated {
        given: &["Bram"],
        ..Stated::ada(LABORATORY_DOMAIN, "L-1")
    }
    .feed(&harness)
    .await;
    let seen = preview(
        &harness,
        &person_of(&harness, "H-1").await,
        &person_of(&harness, "L-1").await,
    )
    .await;
    assert_eq!(
        Some("Adelheid Wolderink"),
        seen.survivor.summary.name.as_deref(),
        "the national number's record, though the hospital's is newer"
    );
    assert_eq!(
        Vec::<IdentifierConflict>::new(),
        seen.conflicts,
        "one of the two holds a national number"
    );
    let made: ferropix_operator_api::merge::Outcome =
        document(&merge(&harness, &seen).await, "the merge");
    let undo = super::merges::revert_preview(&harness, &made.merge).await;
    assert_eq!(
        Some("Bram Wolderink"),
        super::merges::merged_of(&undo).summary.name.as_deref(),
        "the person an undo restores shows what its record states"
    );
}
