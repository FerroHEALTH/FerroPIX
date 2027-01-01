// SPDX-FileCopyrightText: Cadasto B.V.
// SPDX-License-Identifier: BUSL-1.1

//! The operator API documents the person, queue and merge pages read, as
//! the wiremock server answers them.

use ferropix_testkit::problem::{ProblemError, refusal};
use serde_json::json;
use wiremock::matchers::{body_partial_json, method, path};
use wiremock::{Mock, MockServer, ResponseTemplate};

use super::{CHANGED, MERGE, NEWBORNS, PAIR, PERSON, TWINS, TWO_NUMBERS, WITHDRAWN};

fn domain(id: &str, system: &str, name: &str, kind: &str) -> serde_json::Value {
    json!({ "id": id, "system": system, "name": name, "kind": kind })
}

pub(super) fn persons() -> serde_json::Value {
    let names = [
        ("Jordan Sample", "1980-01-01", "female", "active"),
        ("Eva Specimen", "1939-04-11", "female", "active"),
        ("Tim Dummy", "2012-10-03", "male", "merged"),
        ("Max Mock", "1983-12-22", "male", "active"),
        ("Sam Proef", "1966-05-05", "female", "inactive"),
    ];
    let rows: Vec<serde_json::Value> = names
        .iter()
        .enumerate()
        .map(|(n, (name, born, gender, state))| {
            json!({
                "id": format!("0193f2a4-7c1e-7000-8000-00000000000{}", n + 1),
                "state": state,
                "summary": { "name": name, "birth_date": born, "gender": gender },
                "records": if *state == "inactive" { 0 } else { 1 + n % 3 },
                "domains": if *state == "inactive" { vec![] } else {
                    vec![domain("0193f2c0-0000-7000-8000-000000000011", "urn:oid:2.999.10.1", "Hospital EHR", "local"),
                         domain("0193f2c0-0000-7000-8000-000000000013", "urn:oid:2.999.10.3", "Laboratory", "local")]
                },
                "changed_at": format!("2026-12-18T1{n}:02:00Z"),
            })
        })
        .collect();
    json!({ "total": 482_113, "offset": 0, "next": 25, "rows": rows })
}

pub(super) fn person() -> serde_json::Value {
    let ehr = domain(
        "0193f2c0-0000-7000-8000-000000000011",
        "urn:oid:2.999.10.1",
        "Hospital EHR",
        "local",
    );
    let gp = domain(
        "0193f2c0-0000-7000-8000-000000000012",
        "urn:oid:2.999.10.2",
        "GP network",
        "local",
    );
    let lab = domain(
        "0193f2c0-0000-7000-8000-000000000013",
        "urn:oid:2.999.10.3",
        "Laboratory",
        "local",
    );
    let bsn = domain(
        "0193f2c0-0000-7000-8000-000000000010",
        "urn:oid:2.999.10.0",
        "National ID (BSN)",
        "authoritative",
    );
    let old = domain(
        "0193f2c0-0000-7000-8000-000000000019",
        "urn:oid:2.999.10.9",
        "Old lab system",
        "local",
    );
    let demographics = |given: &str, phone: &str| {
        json!({
            "names": [{ "family": "Sample", "given": [given] }],
            "birth_date": "1980-01-01", "gender": "female",
            "addresses": [{ "postal_code": "1000 AA" }],
            "telecom": [{ "system": "phone", "value": phone }]
        })
    };
    json!({
        "id": PERSON, "status": "active", "created_at": "2025-01-14T09:00:00Z",
        "leading": demographics("Jordan A.", "+31 6 0000 0001"),
        "identifiers": [
            { "handle": { "record": "r-ehr" }, "domain": ehr, "last": "471", "state": "active",
              "last_fed": "2026-12-18T08:02:00Z", "link": { "kind": "feed", "made_by": "hospital-ehr", "made_at": "2025-01-14T09:00:00Z" } },
            { "handle": { "carried": "c-bsn" }, "domain": bsn, "last": "123", "state": "active",
              "last_fed": "2026-12-18T08:02:00Z" },
            { "handle": { "record": "r-gp" }, "domain": gp, "last": "218", "state": "active",
              "last_fed": "2026-12-17T10:00:00Z", "link": { "kind": "merge", "made_by": "Ava Steward", "made_at": "2026-12-16T10:12:00Z" } },
            { "handle": { "record": "0193f2b0-1a2b-7000-8000-0000000010ab" }, "domain": lab, "last": "804", "state": "active",
              "last_fed": "2026-12-02T08:40:00Z", "link": { "kind": "probabilistic", "made_by": "ferropix", "made_at": "2026-12-02T08:40:00Z" } },
            { "handle": { "record": "0193f2b0-1a2b-7000-8000-0000000010ac" }, "domain": old, "last": "055", "state": "removed", "retired": true,
              "last_fed": "2025-06-02T08:40:00Z" }
        ],
        "records": [
            { "id": "r-ehr", "domain": ehr, "version": 4, "received_at": "2026-12-18T08:02:00Z", "channel": "fhir", "state": "active",
              "demographics": demographics("Jordan A.", "+31 6 0000 0001") },
            { "id": "r-gp", "domain": gp, "version": 2, "received_at": "2026-12-17T10:00:00Z", "channel": "v2", "state": "active",
              "demographics": demographics("Jordan", "+31 6 0000 0009") },
            { "id": "0193f2b0-1a2b-7000-8000-0000000010ab", "domain": lab, "version": 1, "received_at": "2026-12-02T08:40:00Z", "channel": "v2", "state": "active",
              "demographics": { "names": [{ "family": "Sample", "given": ["Jordan A."] }], "birth_date": "1980-01-01", "gender": "female" } },
            { "id": "0193f2b0-1a2b-7000-8000-0000000010ac", "domain": old, "version": 3, "received_at": "2025-06-02T08:40:00Z", "channel": "v2", "state": "removed", "retired": true,
              "demographics": { "names": [{ "family": "Voorbeeldenberg-Proefstra", "given": ["Jordan"] }, { "family": "Sample", "given": ["Jordan A."] }], "birth_date": "1980-10-01",
                "telecom": [{ "system": "phone", "value": "+31 6 0000 0042" }, { "system": "phone", "value": "+31 6 0000 0001" }] } }
        ],
        "history": [
            { "at": "2026-12-18T12:58:00Z", "actor": "Sam Example", "event": { "action": { "kind": "view", "by": "person" } } },
            { "at": "2026-12-16T10:12:00Z", "actor": "Ava Steward", "reason": "Same patient, confirmed by the ward",
              "event": { "merged": { "merge": "0193f2a5-0000-7000-8000-00000000000b", "survivor": PERSON, "merged": "0193f2a3-d740-7000-8000-000000000009" } } },
            { "at": "2026-12-12T09:30:00Z", "actor": "hospital-ehr", "event": { "version": { "record": "r-ehr", "version": 4, "channel": "fhir" } } },
            { "at": "2026-12-02T08:40:00Z", "event": { "linked": { "record": "0193f2b0-1a2b-7000-8000-0000000010ab", "kind": "probabilistic" } } }
        ],
        "history_truncated": false, "undo": MERGE,
        "pseudonyms": [
            { "domain": "p-research", "namespace": "urn:oid:2.999.40.1", "name": "Research cohort A", "last": "7f2" },
            { "domain": "p-quality", "namespace": "urn:oid:2.999.40.2", "name": "Quality registry", "last": "c91" },
            { "domain": "p-region", "namespace": "urn:oid:2.999.40.3", "name": "Regional exchange" }
        ]
    })
}

/// How many persons a search finds: more than one page of 25.
const FOUND: u32 = 27;

/// A given name and a family name of the length real records have shown.
const LONG_GIVEN: &str = "Wilhelmina Theodora Alexandra";
const LONG_FAMILY: &str = "van Voorbeeld-Verzonnen tot Nergenshuizen en Elders";

/// The search finds [`FOUND`] persons; this is the page of 25 after `offset`.
pub(super) fn results(offset: u32) -> serde_json::Value {
    let ehr = domain(
        "0193f2c0-0000-7000-8000-000000000011",
        "urn:oid:2.999.10.1",
        "Hospital EHR",
        "local",
    );
    let persons: Vec<_> = (offset + 1..=FOUND.min(offset + 25))
        .map(|n| {
            let (given, family, score, grade) = match n {
                1 => ("Jordan", "Sample", 0.99, "certain"),
                2 => (LONG_GIVEN, LONG_FAMILY, 0.93, "probable"),
                n if n < 12 => ("Jorinde", "Sample", 0.82, "probable"),
                _ => ("Jory", "Sample-Specimen", 0.64, "possible"),
            };
            json!({
                "id": format!("0193f2a4-7c1e-7000-8000-{n:012}"), "status": "active",
                "leading": {
                    "names": [{ "family": family, "given": [given] }],
                    "birth_date": format!("19{}-01-01", 50 + n), "gender": "female"
                },
                "identifiers": [{ "domain": ehr, "last": format!("{:03}", 400 + n) }],
                "score": score, "grade": grade
            })
        })
        .collect();
    // The server leaves `next` out on the last page.
    if offset + 25 < FOUND {
        json!({ "total": FOUND, "offset": offset, "next": offset + 25, "persons": persons })
    } else {
        json!({ "total": FOUND, "offset": offset, "persons": persons })
    }
}

/// What an identifier in every domain finds: a person two domains gave the
/// number, and another that one domain gave it.
fn identified() -> serde_json::Value {
    let ehr = domain(
        "0193f2c0-0000-7000-8000-000000000011",
        "urn:oid:2.999.10.1",
        "Hospital EHR",
        "local",
    );
    let laboratory = domain(
        "0193f2c0-0000-7000-8000-000000000013",
        "urn:oid:2.999.10.3",
        "Laboratory",
        "local",
    );
    let hit = |n: u32, given: &str, family: &str, found_in: serde_json::Value| {
        json!({
            "id": format!("0193f2a4-7c1e-7000-8000-{n:012}"), "status": "active",
            "leading": {
                "names": [{ "family": family, "given": [given] }],
                "birth_date": format!("19{}-01-01", 50 + n), "gender": "female"
            },
            "identifiers": [
                { "domain": ehr, "last": "471" },
                { "domain": laboratory, "last": "471" }
            ],
            "found_in": found_in
        })
    };
    json!({ "total": 2, "offset": 0, "persons": [
        hit(1, "Jordan", "Sample", json!([ehr, laboratory])),
        hit(2, LONG_GIVEN, LONG_FAMILY, json!([laboratory])),
    ] })
}

/// The open pairs of the queue.
pub(super) fn candidates() -> serde_json::Value {
    let ehr = domain(
        "0193f2c0-0000-7000-8000-000000000011",
        "urn:oid:2.999.10.1",
        "Hospital EHR",
        "local",
    );
    let gp = domain(
        "0193f2c0-0000-7000-8000-000000000012",
        "urn:oid:2.999.10.2",
        "GP network",
        "local",
    );
    let lab = domain(
        "0193f2c0-0000-7000-8000-000000000013",
        "urn:oid:2.999.10.3",
        "Laboratory",
        "local",
    );
    let rows = [
        (
            "Jordan Sample",
            "1980-01-01",
            "female",
            0.97,
            "probable",
            "2026-12-18T11:02:00Z",
        ),
        (
            "Tim Dummy",
            "2012-10-03",
            "male",
            0.71,
            "possible",
            "2026-12-04T09:12:00Z",
        ),
        (
            "Eva Specimen",
            "1939-04-11",
            "female",
            0.74,
            "possible",
            "2026-12-05T10:40:00Z",
        ),
        (
            "Max Mock",
            "1983-12-22",
            "male",
            0.88,
            "probable",
            "2026-12-06T08:05:00Z",
        ),
        (
            "Sam Proef",
            "1966-05-05",
            "female",
            0.79,
            "possible",
            "2026-12-09T15:30:00Z",
        ),
    ];
    let rows: Vec<serde_json::Value> = rows
        .iter()
        .enumerate()
        .map(|(n, (name, born, gender, score, grade, at))| {
            let summary = json!({ "name": name, "birth_date": born, "gender": gender });
            json!({
                "id": format!("0193f2b0-1a2b-7000-8000-00000001049{}", n + 1),
                "a": { "domain": ehr, "summary": summary },
                "b": { "domain": if n % 2 == 0 { &gp } else { &lab }, "summary": summary },
                "score": score, "grade": grade, "status": "open", "changed": n == 3, "created_at": at,
            })
        })
        .collect();
    json!({ "total": 37, "offset": 0, "rows": rows, "last_decision_at": "2026-12-18T12:46:00Z" })
}

/// The question that waits, and the one that was answered.
const QUESTION: &str = "0193f2b7-0000-7000-8000-000000000001";
const ANSWERED: &str = "0193f2b7-0000-7000-8000-000000000003";
/// The question whether a patient lives whose death an answer kept.
const LIVES: &str = "0193f2b7-0000-7000-8000-000000000006";

/// The question whose number passed on to another patient.
const PASSED: &str = "0193f2b7-0000-7000-8000-000000000007";

/// The question whose the number of a nameless child is.
const WHOSE: &str = "0193f2b7-0000-7000-8000-000000000008";

/// The person of the message: names as long as real records have shown.
fn sent() -> serde_json::Value {
    json!({
        "names": [{ "family": "van Voorbeeld-Verzonnen tot Nergenshuizen", "given": ["Wilhelmina Theodora", "Alexandrina"] }],
        "birth_date": "1950-11-30", "gender": "female",
        "addresses": [{ "lines": ["Example Street 1"], "postal_code": "1000 AA", "city": "Sampletown" }]
    })
}

/// The hospital's record of the pair.
fn hospital() -> serde_json::Value {
    candidate().get("a").cloned().unwrap_or_default()
}

/// The question `id` in `state`, on the hospital's record of the pair's first side.
fn question(id: &str, state: &str) -> serde_json::Value {
    let question = json!({
        "id": id, "state": state, "asked_at": "2026-12-16T09:12:00Z",
        "last_at": "2026-12-18T07:40:00Z", "times": 3, "record": hospital(), "messages": []
    });
    let changes = if state == "open" {
        vec![
            (String::from("/said"), sent()),
            (
                String::from("/numbers"),
                json!([{ "domain": domain("0193f2c0-0000-7000-8000-000000000014", "http://fhir.nl/fhir/NamingSystem/bsn", "National number", "authoritative"),
                    "first": ["024"], "second": ["135"], "same": false }]),
            ),
            (String::from("/death"), json!({ "date": "2026-12-17" })),
            (
                String::from("/joins"),
                json!({ "sources": ["City registry", "GP practice"], "records": 2, "pseudonyms": true }),
            ),
            (
                String::from("/messages"),
                json!([
                    { "id": "0193f2b7-0000-7000-8000-000000000011", "received_at": "2026-12-16T09:12:00Z", "channel": "v2", "kinds": ["correction", "address"], "demographics": sent() },
                    { "id": "0193f2b7-0000-7000-8000-000000000012", "received_at": "2026-12-18T07:40:00Z", "channel": "fhir", "kinds": ["death", "correction", "address"], "demographics": sent() }
                ]),
            ),
        ]
    } else {
        vec![
            (String::from("/before"), sent()),
            (String::from("/answered_at"), json!("2026-12-18T08:00:00Z")),
        ]
    };
    with(question, changes)
}

/// The question whether the patient of the hospital's record lives.
fn lives() -> serde_json::Value {
    let hospital = hospital();
    let said = hospital.get("demographics").cloned().unwrap_or_default();
    with(
        question(LIVES, "open"),
        vec![
            (String::from("/lives"), json!(true)),
            (String::from("/held_death"), json!({ "date": "2026-12-11" })),
            (String::from("/said"), said.clone()),
            (String::from("/numbers"), json!([])),
            (String::from("/death"), json!(null)),
            (String::from("/joins"), json!(null)),
            (String::from("/times"), json!(1)),
            (
                String::from("/messages"),
                json!([{ "id": "0193f2b7-0000-7000-8000-000000000013", "received_at": "2026-12-18T07:40:00Z", "channel": "v2", "kinds": ["lives"], "demographics": said }]),
            ),
        ],
    )
}

/// The question about a marriage of the patient whose number passed on while it waited.
fn passed() -> serde_json::Value {
    let hospital = hospital();
    let mut said = hospital.get("demographics").cloned().unwrap_or_default();
    if let Some(family) = said.pointer_mut("/names/0/family") {
        *family = json!("Example-Married");
    }
    with(
        question(PASSED, "open"),
        vec![
            (String::from("/passed"), json!(true)),
            (String::from("/said"), said.clone()),
            (String::from("/numbers"), json!([])),
            (String::from("/death"), json!(null)),
            (String::from("/joins"), json!(null)),
            (String::from("/times"), json!(1)),
            (
                String::from("/messages"),
                json!([{ "id": "0193f2b7-0000-7000-8000-000000000014", "received_at": "2026-12-18T07:40:00Z", "channel": "v2", "kinds": ["correction"], "demographics": said }]),
            ),
        ],
    )
}

/// The question whose a number is that another patient had before: a nameless child has it, and a
/// name and a death came since.
fn whose() -> serde_json::Value {
    let child = json!({
        "names": [{ "family": "Example" }], "birth_date": "2026-12-12", "gender": "female"
    });
    let named = with(
        child.clone(),
        vec![(String::from("/names/0/given"), json!(["Robin"]))],
    );
    with(
        question(WHOSE, "open"),
        vec![
            (String::from("/passes_on"), json!(true)),
            (String::from("/record/demographics"), child.clone()),
            (String::from("/said"), named.clone()),
            (String::from("/numbers"), json!([])),
            (String::from("/joins"), json!(null)),
            (String::from("/times"), json!(2)),
            (
                String::from("/messages"),
                json!([
                    { "id": "0193f2b7-0000-7000-8000-000000000015", "received_at": "2026-12-16T09:12:00Z", "channel": "v2", "kinds": ["correction"], "demographics": named },
                    { "id": "0193f2b7-0000-7000-8000-000000000016", "received_at": "2026-12-18T07:40:00Z", "channel": "v2", "kinds": ["death", "correction"], "demographics": child }
                ]),
            ),
        ],
    )
}

/// The open questions.
fn questions() -> serde_json::Value {
    let hospital = hospital();
    let domain = hospital.get("domain");
    let row = |id: &str, held: &str, said: &str, times: u8, death: serde_json::Value| {
        json!({
            "death": death,
            "id": id, "state": "open", "domain": domain, "times": times,
            "held": { "name": held, "birth_date": "1980-01-01", "gender": "female" },
            "said": { "name": said, "birth_date": "1950-11-30", "gender": "female" },
            "asked_at": "2026-12-16T09:12:00Z", "last_at": "2026-12-18T07:40:00Z"
        })
    };
    let long = "Wilhelmina Theodora Alexandrina van Voorbeeld-Verzonnen tot Nergenshuizen";
    let held =
        json!({ "name": "Jordan A. Sample", "birth_date": "1980-01-01", "gender": "female" });
    let lives = with(
        row(
            LIVES,
            "Jordan A. Sample",
            "Jordan A. Sample",
            1,
            json!(null),
        ),
        vec![
            (String::from("/lives"), json!(true)),
            (String::from("/said"), held),
        ],
    );
    let whose = with(
        row(
            WHOSE,
            "Example",
            "Robin Example",
            2,
            json!({ "date": "2026-12-17" }),
        ),
        vec![(String::from("/whose"), json!(true))],
    );
    json!({ "total": 4, "offset": 0, "rows": [
        row(QUESTION, "Jordan A. Sample", long, 3, json!({ "date": "2026-12-17" })),
        whose,
        row("0193f2b7-0000-7000-8000-000000000005", long, "Robin Example", 1, json!(null)),
        lives,
    ] })
}

/// The pseudonyms nobody could tell the patient of: one named at nobody, and one that is the
/// first patient's until the answer.
fn pseudonym_questions() -> serde_json::Value {
    let long = "Wilhelmina Theodora Alexandrina van Voorbeeld-Verzonnen tot Nergenshuizen";
    let ehr = domain(
        "0193f2c0-0000-7000-8000-000000000011",
        "urn:oid:2.999.10.1",
        "Hospital EHR",
        "local",
    );
    let patient = |person: &str, name: &str, last: &str| {
        json!({
            "person": person,
            "summary": { "name": name, "birth_date": "1980-01-01", "gender": "female" },
            "numbers": [{ "domain": ehr, "last": last }]
        })
    };
    let row = |id: &str,
               last: &str,
               aside: bool,
               others: &[(&str, &str, &str)],
               made_for: Option<&str>| {
        json!({
            "id": id, "namespace": "urn:oid:2.999.7.1", "name": "Clinical record",
            "last": last, "made_at": "2026-12-12T08:30:00Z",
            "asked_at": "2026-12-18T07:40:00Z", "aside": aside, "made_for": made_for,
            "first": patient(PERSON, "Jordan A. Sample", "417"),
            "others": others.iter().map(|(person, name, last)| patient(person, name, last)).collect::<Vec<_>>(),
        })
    };
    json!({ "total": 2, "rows": [
        row("0193f2b8-0000-7000-8000-000000000002", "a07", false, &[(CHANGED, long, "938"), (TWINS, "Robin Example", "205")], Some(CHANGED)),
        row("0193f2b8-0000-7000-8000-000000000001", "3e1", true, &[(CHANGED, "Robin Example", "938")], None),
    ], "answered": [
        row("0193f2b8-0000-7000-8000-000000000003", "5c2", false, &[(CHANGED, long, "938")], Some("first")),
    ] })
}

/// The pair the queue opens and the compare page shows.
pub(super) fn candidate() -> serde_json::Value {
    let ehr = domain(
        "0193f2c0-0000-7000-8000-000000000011",
        "urn:oid:2.999.10.1",
        "Hospital EHR",
        "local",
    );
    let gp = domain(
        "0193f2c0-0000-7000-8000-000000000012",
        "urn:oid:2.999.10.2",
        "GP network",
        "local",
    );
    let lab = domain(
        "0193f2c0-0000-7000-8000-000000000013",
        "urn:oid:2.999.10.3",
        "Laboratory",
        "local",
    );
    let bsn = domain(
        "0193f2c0-0000-7000-8000-000000000010",
        "urn:oid:2.999.10.0",
        "National ID (BSN)",
        "authoritative",
    );
    let field = |field: &str, a: Option<&str>, b: Option<&str>, agreement: &str, weight: f64| json!({ "field": field, "comparator": "exact", "a": a, "b": b, "agreement": agreement, "weight": weight });
    let identifier = |handle: serde_json::Value,
                      domain: &serde_json::Value,
                      last: &str,
                      fed: &str| {
        json!({ "handle": handle, "domain": domain, "last": last, "state": "active", "last_fed": fed })
    };
    json!({
        "id": PAIR, "status": "open", "changed": false, "gone": false, "score": 0.97, "grade": "probable",
        "evidence": {
            "blocking_key": "birth_date", "total": 18.9, "score": 0.97, "grade": "probable",
            "fields": [
                field("family_name", Some("Sample"), Some("Sample"), "agree", 4.1),
                field("given_names", Some("Jordan A."), Some("Jordan"), "partial", 2.2),
                field("birth_date", Some("1980-01-01"), Some("1980-01-01"), "agree", 6.0),
                field("gender", Some("female"), Some("female"), "agree", 0.8),
                field("postal_code", Some("1000 AA"), Some("1000 AA"), "agree", 3.4),
                field("telephone", Some("+31 6 0000 0001"), Some("+31 6 0000 0009"), "disagree", -1.6),
                field("address", Some("Example Street 1"), None, "absent", 0.0),
            ]
        },
        "a": {
            "id": "r-ehr", "version": 4, "head_version": 4, "domain": ehr,
            "demographics": { "names": [{ "family": "Sample", "given": ["Jordan A."] }], "birth_date": "1980-01-01", "gender": "female" },
            "birth": "not_stated", "began_at": "2026-12-02T08:40:00Z",
            "person": PERSON, "person_status": "active", "records": 3,
            "identifiers": [
                identifier(json!({ "record": "r-ehr" }), &ehr, "471", "2026-12-18T08:02:00Z"),
                identifier(json!({ "carried": "c-bsn" }), &bsn, "123", "2026-12-18T08:02:00Z"),
                identifier(json!({ "record": "0193f2b0-1a2b-7000-8000-0000000010ab" }), &lab, "804", "2026-12-02T08:40:00Z"),
            ]
        },
        "b": {
            "id": "r-gp", "version": 2, "head_version": 2, "domain": gp,
            "demographics": { "names": [{ "family": "Sample", "given": ["Jordan"] }], "birth_date": "1980-01-01", "gender": "female" },
            "birth": "not_stated", "began_at": "2026-12-17T10:00:00Z",
            "person": "0193f2a3-9e05-7000-8000-000000000002", "person_status": "active", "records": 1,
            "identifiers": [identifier(json!({ "record": "r-gp" }), &gp, "218", "2026-12-17T10:00:00Z")]
        },
        "thresholds": { "certain": 0.98, "probable": 0.8, "possible": 0.6 },
        "merges": true,
        "link": {
            "survivor": PERSON,
            "moves": [{ "domain": gp, "last": "218" }],
            "shared": [],
            "authoritative": [{ "domain": bsn, "last": "123" }],
            "conflicts": []
        },
        "others": [
            { "id": "0193f2b0-1a2b-7000-8000-000000010492", "shares": "a", "person": "0193f2a3-f9a2-7000-8000-000000000003",
              "domain": lab, "summary": { "name": "Jorinde Sample", "birth_date": "1981-01-01", "gender": "female" },
              "score": 0.86, "grade": "probable", "differs": ["given_names", "birth_date"], "created_at": "2026-12-18T11:02:00Z" },
            { "id": "0193f2b0-1a2b-7000-8000-000000010488", "shares": "b", "person": "0193f2a1-02b7-7000-8000-000000000004",
              "domain": ehr, "summary": { "name": "Jordan Samples", "birth_date": "1980-01-01", "gender": "female" },
              "score": 0.82, "grade": "probable", "differs": ["family_name", "postal_code"], "created_at": "2026-12-17T09:30:00Z" }
        ],
        "created_at": "2026-12-18T11:02:00Z",
        "next": "0193f2b0-1a2b-7000-8000-000000010492"
    })
}

/// Returns `document` with each value of `changes` set at its JSON pointer
/// (RFC 6901), whose last name is a member of an object the document holds.
fn with(
    mut document: serde_json::Value,
    changes: impl IntoIterator<Item = (String, serde_json::Value)>,
) -> serde_json::Value {
    for (pointer, value) in changes {
        let member = pointer.rsplit_once('/').and_then(|(parent, name)| {
            let parent = document.pointer_mut(parent)?.as_object_mut()?;
            Some((parent, name))
        });
        if let Some((parent, name)) = member {
            parent.insert(name.to_owned(), value);
        }
    }
    document
}

/// A pair with long names that waits because one record states a second child and the
/// other only that there were several.
pub(super) fn newborns() -> serde_json::Value {
    let changes = [
        ("/id", json!(NEWBORNS)),
        ("/evidence/conflicts", json!(["birth_order_unsaid"])),
        ("/a/birth", json!({ "order": 2 })),
        ("/b/birth", json!("several")),
    ]
    .map(|(at, value)| (at.to_owned(), value));
    with(
        candidate(),
        changes
            .into_iter()
            .chain(long_names("Wilhelmina Alexandra", "Wilhelmina Alexandra")),
    )
}

/// A pair of two patients that a mistyped number made, closed once it was put right.
fn withdrawn() -> serde_json::Value {
    let changes = [
        ("/id", json!(WITHDRAWN)),
        ("/status", json!("withdrawn")),
        ("/decided_by", json!("hospital-adapter")),
        ("/decided_at", json!("2026-12-18T09:30:00Z")),
        ("/evidence/blocking_key", json!(null)),
        ("/evidence/conflicts", json!(["number_alone"])),
        (
            "/b/demographics/names",
            json!([{ "family": "Example", "given": ["Robin"] }]),
        ),
        ("/evidence/fields/0/b", json!("Example")),
        ("/evidence/fields/0/agreement", json!("disagree")),
        ("/evidence/fields/0/weight", json!(-5.2)),
        ("/evidence/fields/1/b", json!("Robin")),
        ("/evidence/fields/1/agreement", json!("disagree")),
        ("/evidence/fields/1/weight", json!(-4.4)),
        ("/evidence/fields/2/b", json!("1950-11-30")),
        ("/evidence/fields/2/agreement", json!("disagree")),
        ("/evidence/fields/2/weight", json!(-6.3)),
        ("/b/demographics/birth_date", json!("1950-11-30")),
        ("/score", json!(0.04)),
        ("/grade", json!("certainly-not")),
        ("/evidence/score", json!(0.04)),
        ("/evidence/grade", json!("certainly-not")),
    ]
    .map(|(at, value)| (at.to_owned(), value));
    with(candidate(), changes)
}

/// The changes that give the records of a pair one long family name, the first the given
/// name `a` and the second `b`.
fn long_names(a: &str, b: &str) -> impl Iterator<Item = (String, serde_json::Value)> {
    let family = "Sample-Testperson van den Voorbeeldenberg-Proefstra";
    [("a", json!(a)), ("b", json!(b))]
        .into_iter()
        .flat_map(move |(side, given)| {
            [
                (
                    format!("/{side}/demographics/names"),
                    json!([{ "family": family, "given": [given.clone()] }]),
                ),
                (format!("/evidence/fields/0/{side}"), json!(family)),
                (format!("/evidence/fields/1/{side}"), given),
            ]
        })
}

/// A pair of twins with long names, who hold two national numbers that end
/// alike.
pub(super) fn twins() -> serde_json::Value {
    let bsn = domain(
        "0193f2c0-0000-7000-8000-000000000010",
        "urn:oid:2.999.10.0",
        "National ID (BSN)",
        "authoritative",
    );
    let gp = domain(
        "0193f2c0-0000-7000-8000-000000000012",
        "urn:oid:2.999.10.2",
        "GP network",
        "local",
    );
    let national = json!({ "domain": bsn, "last": "123" });
    let mut changes = vec![
        ("/id", json!(TWINS)),
        ("/score", json!(0.99)),
        ("/grade", json!("certain")),
        ("/evidence/score", json!(0.99)),
        ("/evidence/grade", json!("certain")),
        (
            "/evidence/conflicts",
            json!(["authoritative_identifier"]),
        ),
        ("/link/authoritative", json!([national, national])),
        (
            "/link/conflicts",
            json!([{ "domain": bsn, "first": ["123"], "second": ["123"] }]),
        ),
        (
            "/b/identifiers",
            json!([
                { "handle": { "record": "r-gp" }, "domain": gp, "last": "218", "state": "active", "last_fed": "2026-12-17T10:00:00Z" },
                { "handle": { "carried": "c-bsn-b" }, "domain": bsn, "last": "123", "state": "active", "last_fed": "2026-12-17T10:00:00Z" },
            ]),
        ),
    ]
    .into_iter()
    .map(|(pointer, value)| (pointer.to_owned(), value))
    .collect::<Vec<_>>();
    changes.extend(long_names("Wilhelmina Alexandra", "Wilhelmina Anastasia"));
    with(candidate(), changes)
}

/// One national number that 37 persons hold.
fn shared_numbers() -> serde_json::Value {
    json!({ "total": 1, "offset": 0, "rows": [{
        "id": "0193f2a4-7c1e-7000-8000-0000000000aa",
        "domain": domain(
            "0193f2c0-0000-7000-8000-000000000010",
            "urn:oid:2.999.10.0",
            "National ID (BSN)",
            "authoritative",
        ),
        "last": "000", "persons": 37, "noted_at": "2026-12-24T09:00:00Z"
    }] })
}

/// A person that holds two national numbers that end alike, one of them stated by
/// two sources.
fn person_of_two_numbers() -> serde_json::Value {
    let source = |id: &str, name: &str| {
        domain(
            &format!("0193f2c0-0000-7000-8000-0000000000{id}"),
            &format!("urn:oid:2.999.10.{id}"),
            name,
            "local",
        )
    };
    let national = domain(
        "0193f2c0-0000-7000-8000-000000000010",
        "urn:oid:2.999.10.0",
        "National ID (BSN)",
        "authoritative",
    );
    let conflicts = json!([{ "domain": national, "numbers": [
        { "last": "123", "stated_by": [
            source("11", "Hospital EHR"),
            source("14", "Regional exchange of the northern general practices")
        ] },
        { "last": "123", "stated_by": [source("13", "Laboratory")] }
    ] }]);
    let mut held = with(person(), [(String::from("/id"), json!(TWO_NUMBERS))]);
    if let Some(fields) = held.as_object_mut() {
        fields.insert(String::from("conflicts"), conflicts);
    }
    held
}

/// A deferred pair that is back, whose record changed meanwhile and whose other
/// record its source removed.
pub(super) fn changed() -> serde_json::Value {
    let changes = [
        ("/id", json!(CHANGED)),
        ("/status", json!("deferred")),
        ("/changed", json!(true)),
        ("/gone", json!(true)),
        ("/score", json!(0.12)),
        ("/grade", json!("possible")),
        ("/decided_by", json!("Ava Steward")),
        ("/decided_at", json!("2026-12-10T09:00:00Z")),
        ("/deferred_until", json!("2026-12-17T00:00:00Z")),
        (
            "/reason",
            json!("Asked the ward which of the two dates is right"),
        ),
    ];
    with(
        candidate(),
        changes.map(|(pointer, value)| (pointer.to_owned(), value)),
    )
}

/// The merges list.
pub(super) fn merges() -> serde_json::Value {
    let party = |id: &str, name: &str, born: &str| json!({ "id": id, "summary": { "name": name, "birth_date": born, "gender": "female" } });
    let rows = [
        (
            MERGE,
            "steward",
            "Ava Steward",
            "2026-12-16T10:12:00Z",
            "active",
            true,
        ),
        (
            "0193f2a5-0000-7000-8000-00000000000c",
            "deterministic",
            "ferropix",
            "2026-12-15T08:00:00Z",
            "active",
            true,
        ),
        (
            "0193f2a5-0000-7000-8000-00000000000d",
            "source",
            "hospital-ehr",
            "2026-12-14T13:20:00Z",
            "undone",
            false,
        ),
    ];
    let rows: Vec<serde_json::Value> = rows
        .iter()
        .map(|(id, kind, by, at, state, latest)| {
            json!({
                "id": id,
                "survivor": party(PERSON, "Jordan Sample", "1980-01-01"),
                "merged": (*kind != "source").then(|| party("0193f2a3-d740-7000-8000-000000000009", "Jordan Sample", "1980-01-01")),
                "kind": kind, "made_by": by, "made_at": at, "state": state, "latest": latest,
            })
        })
        .collect();
    json!({ "total": 214, "offset": 0, "next": 25, "rows": rows })
}

/// What undoing the merge would restore.
pub(super) fn undo_preview() -> serde_json::Value {
    let pharmacy = domain("d-rx", "urn:oid:2.999.10.4", "Pharmacy", "local");
    json!({
        "survivor": {
            "id": PERSON, "version": "7", "created_at": "2025-01-14T09:00:00Z",
            "summary": { "name": "Jordan Sample", "birth_date": "1980-01-01", "gender": "female" },
            "identifiers": [{ "domain": domain("d-ehr", "urn:oid:2.999.10.1", "Hospital EHR", "local"), "last": "471" }]
        },
        "merged": {
            "id": "0193f2a3-d740-7000-8000-000000000009", "version": "3", "created_at": "2025-11-03T09:00:00Z",
            "summary": { "name": "Jordan Sample", "birth_date": "1980-01-01", "gender": "female" },
            "identifiers": []
        },
        "conflicts": [],
        "revert": MERGE,
        "reason": "Same patient, confirmed by the ward",
        "identifiers": [{ "domain": pharmacy, "last": "339" }],
        "stays": [{ "domain": domain("d-lab", "urn:oid:2.999.10.2", "Laboratory", "local"), "last": "815" }],
        "pseudonyms": [{ "namespace": "urn:oid:2.999.40.1", "name": "Research cohort A", "last": "7f2" }],
        "subscriptions": 2,
        "candidates": []
    })
}

/// The merge its page shows.
pub(super) fn merge() -> serde_json::Value {
    let pharmacy = domain("d-rx", "urn:oid:2.999.10.4", "Pharmacy", "local");
    json!({
        "merge": {
            "id": MERGE,
            "survivor": { "id": PERSON, "summary": { "name": "Jordan Sample", "birth_date": "1980-01-01", "gender": "female" } },
            "merged": { "id": "0193f2a3-d740-7000-8000-000000000009", "summary": { "name": "Jordan Sample", "birth_date": "1980-01-01", "gender": "female" } },
            "kind": "steward", "made_by": "Ava Steward", "made_at": "2026-12-16T10:12:00Z", "state": "active", "latest": true
        },
        "reason": "Same patient, confirmed by the ward",
        "candidate": "0193f2b0-1a2b-7000-8000-000000010433", "score": 0.94,
        "request_id": "req-7d10a2",
        "moved": [{ "domain": pharmacy, "last": "339" }],
        "survivor_identifiers": 5,
        "pseudonyms": [{ "namespace": "urn:oid:2.999.40.1", "name": "Research cohort A", "last": "7f2" }],
        "notices": [
            { "channel": "pmir", "destination": "Pharmacy", "delivered_at": "2026-12-16T10:12:04Z" },
            { "channel": "hl7v2", "destination": "Hospital EHR", "delivered_at": "2026-12-16T10:12:04Z" }
        ],
        "closed": ["0193f2b0-1a2b-7000-8000-000000010431", "0193f2b0-1a2b-7000-8000-000000010432"]
    })
}

/// What the operator API answers with, by method and path.
fn answers() -> Vec<(&'static str, String, serde_json::Value)> {
    vec![
        (
            "GET",
            String::from("/operator/pseudonyms/questions"),
            pseudonym_questions(),
        ),
        (
            "POST",
            format!("/operator/persons/{PERSON}/separate"),
            json!({ "action": ANSWERED, "person": PERSON, "questions": [ANSWERED] }),
        ),
        ("GET", String::from("/operator/persons"), persons()),
        ("POST", String::from("/operator/persons/filter"), persons()),
        ("GET", format!("/operator/persons/{PERSON}"), person()),
        (
            "GET",
            format!("/operator/persons/{TWO_NUMBERS}"),
            person_of_two_numbers(),
        ),
        (
            "GET",
            String::from("/operator/persons/two-numbers"),
            json!({ "persons": 3 }),
        ),
        (
            "GET",
            String::from("/operator/persons/shared-numbers"),
            shared_numbers(),
        ),
        (
            "POST",
            String::from("/operator/search/demographics"),
            results(0),
        ),
        (
            "POST",
            String::from("/operator/search/identifier"),
            identified(),
        ),
        ("GET", String::from("/operator/candidates"), candidates()),
        ("GET", format!("/operator/candidates/{PAIR}"), candidate()),
        ("GET", format!("/operator/candidates/{TWINS}"), twins()),
        (
            "GET",
            format!("/operator/candidates/{NEWBORNS}"),
            newborns(),
        ),
        (
            "GET",
            format!("/operator/candidates/{WITHDRAWN}"),
            withdrawn(),
        ),
        ("GET", format!("/operator/candidates/{CHANGED}"), changed()),
        ("GET", String::from("/operator/questions"), questions()),
        (
            "GET",
            format!("/operator/questions/{QUESTION}"),
            question(QUESTION, "open"),
        ),
        ("GET", format!("/operator/questions/{LIVES}"), lives()),
        ("GET", format!("/operator/questions/{PASSED}"), passed()),
        ("GET", format!("/operator/questions/{WHOSE}"), whose()),
        (
            "GET",
            format!("/operator/questions/{ANSWERED}"),
            question(ANSWERED, "one-patient"),
        ),
        (
            "POST",
            format!("/operator/questions/{WHOSE}/answer"),
            json!({ "action": ANSWERED, "person": PERSON, "written": false }),
        ),
        ("GET", String::from("/operator/merges"), merges()),
        ("POST", String::from("/operator/merges/filter"), merges()),
        (
            "GET",
            String::from("/operator/merges/preview"),
            undo_preview(),
        ),
        ("GET", format!("/operator/merges/{MERGE}"), merge()),
    ]
}

/// Answers the person, queue and merge pages' reads on `pix`.
///
/// # Errors
///
/// Returns [`ProblemError`] for a problem type the server does not have.
pub(super) async fn mount(pix: &MockServer) -> Result<(), ProblemError> {
    Mock::given(method("POST"))
        .and(path("/operator/search/demographics"))
        .and(body_partial_json(json!({ "family": "Namealone" })))
        .respond_with(refusal("too-few-fields")?)
        .with_priority(1)
        .mount(pix)
        .await;
    Mock::given(method("POST"))
        .and(path("/operator/search/demographics"))
        .and(body_partial_json(json!({ "offset": 25 })))
        .respond_with(ResponseTemplate::new(200).set_body_json(results(25)))
        .mount(pix)
        .await;
    Mock::given(method("POST"))
        .and(path(format!("/operator/questions/{ANSWERED}/undo")))
        .respond_with(refusal("still-one-person")?)
        .mount(pix)
        .await;
    for (verb, at, body) in answers() {
        Mock::given(method(verb))
            .and(path(at))
            .respond_with(ResponseTemplate::new(200).set_body_json(body))
            .mount(pix)
            .await;
    }
    Ok(())
}
