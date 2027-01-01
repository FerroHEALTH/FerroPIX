// SPDX-FileCopyrightText: Cadasto B.V.
// SPDX-License-Identifier: BUSL-1.1

//! The operator API documents the page of the messages that wait reads, and the page of one of
//! them, as the wiremock server answers them.

use serde_json::json;

use super::PERSON;
use super::fixtures::{candidate, domain, with};

/// The question that waits, and the one that was answered.
const QUESTION: &str = "0193f2b7-0000-7000-8000-000000000001";
pub(super) const ANSWERED: &str = "0193f2b7-0000-7000-8000-000000000003";
/// The question whether a patient lives whose death an answer kept.
const LIVES: &str = "0193f2b7-0000-7000-8000-000000000006";

/// The question whose number passed on to another patient.
const PASSED: &str = "0193f2b7-0000-7000-8000-000000000007";

/// The question whose the number of a nameless child is.
const WHOSE: &str = "0193f2b7-0000-7000-8000-000000000008";

/// The same question where the word that the patient lives is older than the death.
const WHOSE_DIED: &str = "0193f2b7-0000-7000-8000-000000000009";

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
                String::from("/stores"),
                json!({ "one": { "date": "2026-12-17" } }),
            ),
            (
                String::from("/joins"),
                json!({ "sources": ["City registry", "GP practice"], "records": 2, "pseudonyms": true }),
            ),
            (
                String::from("/messages"),
                json!([
                    { "id": "0193f2b7-0000-7000-8000-000000000011", "received_at": "2026-12-16T09:12:00Z", "channel": "v2", "kinds": ["correction", "address"], "demographics": sent() },
                    { "id": "0193f2b7-0000-7000-8000-000000000012", "received_at": "2026-12-18T07:40:00Z", "channel": "fhir", "kinds": ["death", "correction", "address"], "death": { "date": "2026-12-17" }, "demographics": sent() }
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
/// name, a death and a word that the patient lives came since, each in a message of its own. Both
/// answers store `stores`.
fn whose(id: &str, stores: &serde_json::Value) -> serde_json::Value {
    let child = json!({
        "names": [{ "family": "van Voorbeeld-Verzonnen tot Nergenshuizen" }], "birth_date": "2026-12-12", "gender": "female"
    });
    let named = with(
        child.clone(),
        vec![(
            String::from("/names/0/given"),
            json!(["Wilhelmina Theodora", "Alexandrina"]),
        )],
    );
    with(
        question(id, "open"),
        vec![
            (
                String::from("/stores"),
                json!({ "one": stores, "another": stores }),
            ),
            (String::from("/passes_on"), json!(true)),
            (String::from("/record/demographics"), child.clone()),
            (String::from("/said"), named.clone()),
            (String::from("/numbers"), json!([])),
            (String::from("/joins"), json!(null)),
            (String::from("/times"), json!(3)),
            (
                String::from("/messages"),
                json!([
                    { "id": "0193f2b7-0000-7000-8000-000000000015", "received_at": "2026-12-16T09:12:00Z", "channel": "v2", "kinds": ["correction"], "demographics": named },
                    { "id": "0193f2b7-0000-7000-8000-000000000016", "received_at": "2026-12-18T07:40:00Z", "channel": "v2", "kinds": ["death", "correction"], "death": { "date": "2026-12-17" }, "demographics": child },
                    { "id": "0193f2b7-0000-7000-8000-000000000017", "received_at": "2026-12-18T09:05:00Z", "channel": "v2", "kinds": ["lives", "correction"], "demographics": child }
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
            "van Voorbeeld-Verzonnen tot Nergenshuizen",
            long,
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

/// What the server answers the reads of both pages with, and the answer "neither".
pub(super) fn answers() -> [(&'static str, String, serde_json::Value); 8] {
    let at = |id: &str| format!("/operator/questions/{id}");
    [
        ("GET", String::from("/operator/questions"), questions()),
        ("GET", at(QUESTION), question(QUESTION, "open")),
        ("GET", at(LIVES), lives()),
        ("GET", at(PASSED), passed()),
        ("GET", at(WHOSE), whose(WHOSE, &json!(null))),
        (
            "GET",
            at(WHOSE_DIED),
            whose(WHOSE_DIED, &json!({ "date": "2026-12-17" })),
        ),
        ("GET", at(ANSWERED), question(ANSWERED, "one-patient")),
        (
            "POST",
            format!("{}/answer", at(WHOSE)),
            json!({ "action": ANSWERED, "person": PERSON, "written": false }),
        ),
    ]
}
