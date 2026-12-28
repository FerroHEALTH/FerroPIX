// SPDX-FileCopyrightText: Cadasto B.V.
// SPDX-License-Identifier: BUSL-1.1

//! The operator API documents the audit trail, Matching, Settings and Help
//! read, as the wiremock server answers them. Every actor, address and
//! value is invented.

use ferropix_operator_api::actions::{Action, Actions, By};
use serde_json::json;
use stub_server::MockServer;
use wiremock::matchers::{method, path};
use wiremock::{Mock, ResponseTemplate};

use super::{MERGE, PAIR, PERSON};

/// One page of the trail: links, a merge, views, reveals and an export.
fn actions() -> serde_json::Value {
    let rows = [
        (
            "link",
            "sam.example",
            "15:50",
            Some(PERSON),
            Some("Same birth date and address"),
            Some("candidate"),
        ),
        ("view", "sam.example", "15:46", Some(PERSON), None, None),
        (
            "reveal",
            "sam.example",
            "14:42",
            Some(PERSON),
            Some("Phone call from the GP"),
            None,
        ),
        (
            "merge",
            "alex.example",
            "14:38",
            Some(PERSON),
            Some("Duplicate registration"),
            Some("merge"),
        ),
        (
            "not-a-match",
            "alex.example",
            "13:34",
            None,
            Some("Twins"),
            Some("candidate"),
        ),
        (
            "defer",
            "sam.example",
            "13:30",
            None,
            Some("Waiting for the lab"),
            Some("candidate"),
        ),
        ("auto-link", "system", "12:26", Some(PERSON), None, None),
        ("export", "alex.example", "12:22", None, None, None),
        ("domain-update", "admin.example", "11:18", None, None, None),
        (
            "pseudonym-mint",
            "research-portal",
            "11:14",
            Some(PERSON),
            None,
            None,
        ),
    ];
    let actions: Vec<Action> = rows
        .iter()
        .enumerate()
        .map(|(n, (kind, actor, at, person, reason, subject))| Action {
            id: format!("0193f2b1-0000-7000-8000-0000000001{n:02}"),
            kind: (*kind).to_owned(),
            actor: (*actor).to_owned(),
            by: if *actor == "system" {
                By::System
            } else {
                By::Person
            },
            at: format!("2026-12-18T{at}:04.000000Z"),
            person: person.map(str::to_owned),
            second_person: None,
            record: None,
            candidate: (*subject == Some("candidate")).then(|| PAIR.to_owned()),
            merge: (*subject == Some("merge")).then(|| MERGE.to_owned()),
            domain: None,
            pseudonym_domain: None,
            reason: reason.map(str::to_owned),
            request_id: Some(format!("0193f2b1-1111-7000-8000-0000000002{n:02}")),
        })
        .collect();
    json!(Actions {
        actions,
        total: 1284
    })
}

/// The matching configuration in effect.
fn matching() -> serde_json::Value {
    let field = |field: &str,
                 comparator: &str,
                 m: f64,
                 u: f64,
                 partial: serde_json::Value,
                 origin: &str| {
        json!({
            "field": field, "comparator": comparator, "m": m, "u": u,
            "agree": (m / u).log2(), "disagree": ((1.0 - m) / (1.0 - u)).log2(),
            "partial": partial, "origin": origin,
        })
    };
    json!({
        "link_at": 0.95, "review_at": 0.8, "possible_at": 0.6, "auto_link": true,
        "origins": {
            "link_at": "file", "review_at": "file", "possible_at": "default",
            "auto_link": "file", "blocking_keys": "file",
        },
        "blocking_keys": [
            { "key": "postal_code_birth_date", "pairs": 812 },
            { "key": "birth_year_family_phonetic", "pairs": 403 },
            { "key": "shared_identifier", "pairs": 97 },
        ],
        "fields": [
            field("family_name", "jaro-winkler", 0.95, 0.06, json!({ "kind": "similarity", "from": 0.88, "to": 0.94 }), "file"),
            field("given_names", "jaro-winkler", 0.9, 0.17, json!({ "kind": "similarity-or-initials", "from": 0.85, "to": 0.94 }), "file"),
            field("birth_date", "exact", 0.97, 0.015, json!({ "kind": "transposed" }), "file"),
            field("gender", "exact", 0.98, 0.5, json!(null), "default"),
            field("postal_code", "prefix", 0.9, 0.09, json!({ "kind": "prefix", "characters": 4 }), "default"),
            field("telephone", "exact", 0.7, 0.002, json!(null), "environment"),
        ],
    })
}

/// The running settings by table.
fn configuration() -> serde_json::Value {
    let setting = |key: &str, value: &str, origin: &str| json!({ "key": key, "value": value, "origin": origin });
    json!({
        "file": "ferropix.toml",
        "sections": [
            { "settings": [setting("public_base_url", "\"https://pix.acme.example\"", "file")] },
            { "table": "audit", "settings": [
                setting("audit.repository", "\"syslog+tls://audit.acme.example:6514\"", "file"),
                setting("audit.spool_limit_bytes", "1073741824", "file"),
            ] },
            { "table": "auth", "settings": [
                setting("auth.issuer", "\"https://smart.acme.example\"", "file"),
                setting("auth.audience", "\"https://pix.acme.example/fhir\"", "file"),
                setting("auth.steward_scope", "\"pix.steward\"", "default"),
            ] },
            { "table": "db", "settings": [
                setting("db.url", "\"postgres://***@db.acme.example:5432/ferropix\"", "environment"),
                setting("db.pool_size", "16", "default"),
            ] },
            { "table": "hl7v2", "settings": [
                setting("hl7v2.enabled", "true", "file"),
                setting("hl7v2.listen", "\"0.0.0.0:2575\"", "environment"),
            ] },
            { "table": "server", "settings": [
                setting("server.listen", "\"0.0.0.0:8080\"", "environment"),
            ] },
        ],
    })
}

/// The server's build, readiness and upstreams.
fn dependencies() -> serde_json::Value {
    json!({
        "server": {
            "version": "0.0.64",
            "commit": "a41c7e2f09d3",
            "built_at": "2026-12-11T08:00:00Z",
            "started_at": "2026-12-18T06:12:00Z",
        },
        "readiness": {
            "state": "degraded",
            "phase": "serving",
            "indicators": [
                { "name": "store", "state": "up" },
                { "name": "hl7v2_listener", "state": "up" },
                { "name": "outbox", "state": "degraded", "detail": "18 waiting" },
            ],
        },
        "upstreams": [
            {
                "kind": "audit_repository",
                "endpoint": "syslog+tls://audit.acme.example:6514",
                "last": { "state": "up" },
                "at": "2026-12-18T15:58:02Z",
            },
            {
                "kind": "subscriber",
                "endpoint": "https://pharmacy.acme.example/fhir",
                "last": { "state": "down", "detail": "connection refused" },
                "at": "2026-12-18T15:57:40Z",
            },
        ],
    })
}

/// The capability statement `GET /fhir/metadata` answers.
fn capability() -> serde_json::Value {
    json!({
        "resourceType": "CapabilityStatement",
        "status": "active",
        "kind": "instance",
        "software": { "name": "FerroPIX", "version": "0.0.64" },
        "fhirVersion": "4.0.1",
        "format": ["application/fhir+json"],
        "rest": [{
            "mode": "server",
            "resource": [
                { "type": "Patient", "interaction": [{ "code": "read" }, { "code": "search-type" }] },
                { "type": "Bundle", "interaction": [{ "code": "create" }] },
            ],
        }],
    })
}

pub(super) async fn mount(pix: &MockServer) {
    for (at, body) in [
        ("/operator/actions", actions()),
        ("/operator/matching", matching()),
        ("/operator/configuration", configuration()),
        ("/operator/dependencies", dependencies()),
        ("/fhir/metadata", capability()),
    ] {
        Mock::given(method("GET"))
            .and(path(at))
            .respond_with(ResponseTemplate::new(200).set_body_json(body))
            .mount(pix)
            .await;
    }
    Mock::given(method("POST"))
        .and(path("/operator/actions/export"))
        .respond_with(
            ResponseTemplate::new(200)
                .insert_header("content-type", "text/csv")
                .set_body_string("id,kind,actor,at,person,reason,request\n"),
        )
        .mount(pix)
        .await;
}
