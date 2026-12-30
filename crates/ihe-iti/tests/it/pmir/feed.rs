// SPDX-FileCopyrightText: Cadasto B.V.
// SPDX-License-Identifier: MIT OR Apache-2.0

//! The ITI-93 rules a message is held to, one refusal each, and the changes a
//! message that holds to them reads as (§2:3.93.4.1.2; the PMIR Bundle,
//! `MessageHeader`, history Bundle and merged Patient profiles).

use ihe_iti::outcome::IssueType;
use ihe_iti::pmir::demographics::{AdministrativeGender, NameUse};
use ihe_iti::pmir::error::FeedError;
use ihe_iti::pmir::feed::{Event, EventKind, Feed, LinkType, TypeCoding, refusal};
use secrecy::ExposeSecret;

use super::{ACTIVE, DOMAIN, FHIR_JSON, HEADER, entry, merged, message, message_with, patient};

/// A value that stands for a patient identifier.
const VALUE: &str = "SYNTHETIC-1001";

fn read(body: &str) -> Result<Feed, FeedError> {
    Feed::read(Some(FHIR_JSON), body.as_bytes())
}

fn update(id: &str) -> String {
    entry(
        "PUT",
        &format!("Patient/{id}"),
        Some(&patient(id, VALUE, ACTIVE)),
        "200",
    )
}

/// An update of `p-1` whose Patient has the JSON members `members`.
fn stating(members: &str) -> String {
    message(&[entry(
        "PUT",
        "Patient/p-1",
        Some(&format!(
            r#"{{"resourceType":"Patient","id":"p-1","active":true,{members}}}"#
        )),
        "200",
    )])
}

#[test]
fn a_patient_is_read_with_its_name_birth_date_gender_and_identifier_types() {
    let body = stating(
        r#""identifier":[{"system":"urn:oid:2.999.1.47","value":"SYNTHETIC-1001","type":{"coding":[{"system":"http://terminology.hl7.org/CodeSystem/v2-0203","code":"NI"}]}},{"value":"SYNTHETIC-1002"}],"name":[{"use":"official","family":"Proefsma","given":["Ada","Eva"],"prefix":["van"]},{"text":"Ada Voorbeeld"}],"birthDate":"1958-03","gender":"female","address":[{"city":"Synthetic"}]"#,
    );
    let feed = read(&body).expect("an update");
    let [Event::Updated(patient)] = feed.events() else {
        panic!("one update");
    };
    let [typed, untyped] = patient.identifiers() else {
        panic!("two identifiers");
    };
    assert_eq!(
        [TypeCoding {
            system: Some(String::from(
                "http://terminology.hl7.org/CodeSystem/v2-0203"
            )),
            code: String::from("NI"),
        }],
        typed.types()
    );
    assert!(untyped.types().is_empty(), "none is stated");
    let [official, written] = patient.demographics().names() else {
        panic!("two names");
    };
    assert_eq!(Some(NameUse::Official), official.usage());
    assert_eq!(
        Some("Proefsma"),
        official.family().map(ExposeSecret::expose_secret)
    );
    let given: Vec<&str> = official
        .given()
        .iter()
        .map(ExposeSecret::expose_secret)
        .collect();
    assert_eq!(["Ada", "Eva"], given.as_slice());
    assert_eq!(1, official.prefix().len());
    assert_eq!(
        Some("Ada Voorbeeld"),
        written.text().map(ExposeSecret::expose_secret)
    );
    assert_eq!(
        Some("1958-03"),
        patient
            .demographics()
            .birth_date()
            .map(ExposeSecret::expose_secret),
        "as precise as it is stated"
    );
    assert_eq!(
        Some(AdministrativeGender::Female),
        patient.demographics().gender()
    );
    let shown = format!("{feed:?}");
    for value in ["Proefsma", "Voorbeeld", "1958", "female", "Female"] {
        assert!(!shown.contains(value), "{value} in {shown}");
    }
}

#[test]
fn a_code_outside_a_required_value_set_is_refused() {
    for (members, element) in [
        (r#""gender":"f""#, "gender"),
        (
            r#""name":[{"use":"birth","family":"Proefsma"}]"#,
            "name.use",
        ),
    ] {
        assert_eq!(
            Some(FeedError::Code { index: 0, element }),
            read(&stating(members)).err()
        );
    }
}

#[test]
fn a_merge_reads_as_the_subsumed_identity_and_the_surviving_reference() {
    let body = message(&[entry(
        "PUT",
        "Patient/p-old",
        Some(&merged("p-old", VALUE, "p-new")),
        "200 OK",
    )]);
    let feed = read(&body).expect("a merge");
    let [
        Event::Merged {
            subsumed,
            surviving,
        },
    ] = feed.events()
    else {
        panic!("one merge");
    };
    assert_eq!("Patient/p-new", surviving.expose_secret());
    let [identifier] = subsumed.identifiers() else {
        panic!("one identifier");
    };
    assert_eq!(Some(DOMAIN), identifier.system());
    assert_eq!(VALUE, identifier.value().expose_secret());
    assert_eq!(1, feed.count(EventKind::Merge));
}

#[test]
fn a_merge_states_the_deprecated_patient_inactive_with_its_one_replaced_by_link() {
    let body = message(&[entry(
        "PUT",
        "Patient/p-old",
        Some(&merged("p-old", VALUE, "p-new")),
        "200",
    )]);
    let feed = read(&body).expect("a merge");
    let [Event::Merged { subsumed, .. }] = feed.events() else {
        panic!("one merge");
    };
    assert_eq!(Some(false), subsumed.active());
    let [link] = subsumed.links() else {
        panic!("one link");
    };
    assert_eq!(LinkType::ReplacedBy, link.kind());
    assert_eq!("Patient/p-new", link.other().expose_secret());
}

#[test]
fn an_update_of_a_deprecated_patient_restates_its_merge_and_is_never_an_unmerge() {
    let body = message(&[entry(
        "PUT",
        "Patient/p-old",
        Some(&merged("p-old", "SYNTHETIC-1003", "p-new")),
        "200",
    )]);
    let feed = read(&body).expect("an update of the deprecated patient");
    assert_eq!(0, feed.count(EventKind::Update), "never an unmerge");
    let [
        Event::Merged {
            subsumed,
            surviving,
        },
    ] = feed.events()
    else {
        panic!("the merge restated");
    };
    assert_eq!(Some(false), subsumed.active());
    assert_eq!("Patient/p-new", surviving.expose_secret());
}

#[test]
fn a_revert_reads_as_both_patients_reinstated_with_no_merge_link() {
    let body = message(&[
        entry(
            "PUT",
            "Patient/p-new",
            Some(&patient("p-new", VALUE, ACTIVE)),
            "200",
        ),
        entry(
            "PUT",
            "Patient/p-old",
            Some(&patient("p-old", "SYNTHETIC-1002", ACTIVE)),
            "200",
        ),
    ]);
    let feed = read(&body).expect("a revert");
    assert_eq!(2, feed.count(EventKind::Update));
    for event in feed.events() {
        let Event::Updated(identity) = event else {
            panic!("an update");
        };
        assert_eq!(Some(true), identity.active(), "{identity:?}");
        assert!(identity.links().is_empty(), "{identity:?}");
    }
}

#[test]
fn every_link_is_read_with_its_type_and_reference() {
    let body = message(&[entry(
        "PUT",
        "Patient/p-1",
        Some(&patient(
            "p-1",
            VALUE,
            r#","active":true,"link":[{"other":{"reference":"Patient/p-9"},"type":"replaces"},{"other":{"reference":"RelatedPerson/r-1"},"type":"seealso"},{"other":{"reference":"Patient/p-8"},"type":"refer"}]"#,
        )),
        "200",
    )]);
    let feed = read(&body).expect("an update");
    let [Event::Updated(identity)] = feed.events() else {
        panic!("one update");
    };
    let links: Vec<(LinkType, &str)> = identity
        .links()
        .iter()
        .map(|link| (link.kind(), link.other().expose_secret()))
        .collect();
    assert_eq!(
        vec![
            (LinkType::Replaces, "Patient/p-9"),
            // NOTE: FHIR R4 bundle.html, Resolving references in Bundles: the base of `fullUrl`.
            (
                LinkType::SeeAlso,
                "https://pmir.example.org/fhir/RelatedPerson/r-1"
            ),
            (LinkType::Refer, "Patient/p-8"),
        ],
        links
    );
    let shown = format!("{identity:?}");
    assert!(shown.contains("Replaces"), "{shown}");
    assert!(!shown.contains("p-9") && !shown.contains(VALUE), "{shown}");
}

#[test]
fn a_patient_that_omits_active_is_refused() {
    for (method, url) in [("POST", "Patient"), ("PUT", "Patient/p-1")] {
        let body = message(&[entry(method, url, Some(&patient("p-1", VALUE, "")), "200")]);
        assert_eq!(
            Err(FeedError::NoActive { index: 0 }),
            read(&body).map(|_| ()),
            "{method}"
        );
    }
    let delete = message(&[entry("DELETE", "Patient/p-1", None, "204")]);
    assert!(read(&delete).is_ok(), "a delete carries no state");
}

#[test]
fn a_link_with_no_known_type_or_no_reference_is_refused() {
    for link in [
        r#"{"other":{"reference":"Patient/p-2"},"type":"twin"}"#,
        r#"{"other":{"display":"elsewhere"},"type":"seealso"}"#,
    ] {
        let resource = patient("p-1", VALUE, &format!(r#","active":true,"link":[{link}]"#));
        assert_eq!(
            Err(FeedError::Link { index: 0 }),
            read(&message(&[entry(
                "PUT",
                "Patient/p-1",
                Some(&resource),
                "200"
            )]))
            .map(|_| ()),
            "{link}"
        );
    }
}

#[test]
fn creates_updates_and_deletes_read_in_history_order() {
    let body = message(&[
        entry(
            "POST",
            "Patient",
            Some(&patient("p-1", VALUE, ACTIVE)),
            "201 Created",
        ),
        update("p-2"),
        entry("DELETE", "Patient/p-3", None, "204"),
    ]);
    let feed = read(&body).expect("three changes");
    let kinds: Vec<EventKind> = feed.events().iter().map(Event::kind).collect();
    assert_eq!(
        vec![EventKind::Create, EventKind::Update, EventKind::Delete],
        kinds
    );
}

#[test]
fn a_delete_that_carries_its_patient_keeps_the_identifiers() {
    let body = message(&[entry(
        "DELETE",
        "Patient/p-3",
        Some(&patient("p-3", VALUE, ACTIVE)),
        "200",
    )]);
    let feed = read(&body).expect("a delete");
    let [Event::Deleted(deleted)] = feed.events() else {
        panic!("one delete");
    };
    assert_eq!(1, deleted.identifiers().len());
}

#[test]
fn a_message_that_is_not_fhir_json_is_refused() {
    let body = message(&[update("p-1")]);
    assert_eq!(
        Err(FeedError::NotFhirJson),
        Feed::read(Some("application/fhir+xml"), body.as_bytes()).map(|_| ())
    );
    assert_eq!(
        Err(FeedError::NotFhirJson),
        Feed::read(None, body.as_bytes()).map(|_| ())
    );
}

#[test]
fn text_that_is_not_a_bundle_is_refused() {
    assert!(matches!(read("{not json"), Err(FeedError::NotJson { .. })));
    assert_eq!(Err(FeedError::NotAResource), read("[]").map(|_| ()));
    assert_eq!(
        Err(FeedError::UnexpectedResource),
        read(r#"{"resourceType":"Patient"}"#).map(|_| ())
    );
    assert!(matches!(
        read(r#"{"resourceType":"Bundle","type":"message","unknown":1}"#),
        Err(FeedError::Decode { .. })
    ));
}

#[test]
fn a_bundle_that_is_not_a_message_is_refused() {
    let body =
        message(&[update("p-1")]).replacen(r#""type":"message""#, r#""type":"collection""#, 1);
    assert_eq!(
        Err(FeedError::BundleType {
            expected: "message"
        }),
        read(&body).map(|_| ())
    );
}

#[test]
fn a_message_with_other_than_two_entries_is_refused() {
    let one = r#"{"resourceType":"Bundle","type":"message","entry":[{"fullUrl":"urn:uuid:7f4b3c2a-0d1c-4b0f-9a52-5d3c1c0e2f11"}]}"#;
    assert_eq!(
        Err(FeedError::EntryCount { found: 1 }),
        read(one).map(|_| ())
    );
}

#[test]
fn an_entry_without_a_full_url_is_refused() {
    let body = message(&[update("p-1")]).replacen(
        r#""fullUrl":"https://pmir.example.org/fhir/Bundle/h-1","#,
        "",
        1,
    );
    assert_eq!(
        Err(FeedError::NoFullUrl { entry: 1 }),
        read(&body).map(|_| ())
    );
}

#[test]
fn a_header_off_the_profile_is_refused() {
    let entries = [update("p-1")];
    let cases = [
        (
            HEADER.replacen(r#""id":"m-1","#, "", 1),
            FeedError::NoMessageId,
        ),
        (
            HEADER.replacen("patient-feed", "patient-feed-response", 1),
            FeedError::Event,
        ),
        (
            format!(
                r#"{HEADER},"definition":"https://profiles.ihe.net/ITI/PMIR/MessageDefinition/Other""#
            ),
            FeedError::Definition,
        ),
        (
            HEADER.replacen(
                r#""destination":[{"endpoint":"https://gateway.example.org/pmir/feed"}],"#,
                "",
                1,
            ),
            FeedError::NoDestination,
        ),
        (
            HEADER.replacen("Bundle/h-1", "Bundle/h-2", 1),
            FeedError::Focus,
        ),
        (
            HEADER.replacen(
                r#"[{"reference":"Bundle/h-1"}]"#,
                r#"[{"reference":"Bundle/h-1"},{"reference":"Bundle/h-1"}]"#,
                1,
            ),
            FeedError::Focus,
        ),
    ];
    for (header, refusal) in cases {
        assert_eq!(
            Err(refusal.clone()),
            read(&message_with(&header, &entries)).map(|_| ()),
            "{refusal}"
        );
    }
    let defined = format!(
        r#"{HEADER},"definition":"https://profiles.ihe.net/ITI/PMIR/MessageDefinition/IHE.PMIR.MessageDefinition""#
    );
    assert!(
        read(&message_with(&defined, &entries)).is_ok(),
        "the PMIR definition"
    );
}

#[test]
fn a_header_that_is_not_first_is_refused() {
    let body = message(&[update("p-1")]).replacen(
        r#""resourceType":"MessageHeader""#,
        r#""resourceType":"Basic","code":{"text":"x"}"#,
        1,
    );
    let body = body.replacen(r#","eventUri":"urn:ihe:iti:pmir:2019:patient-feed""#, "", 1);
    assert!(read(&body).is_err(), "no MessageHeader first");
}

#[test]
fn an_empty_history_is_refused() {
    // FHIR R4 json.html: an empty array is never written, so the history leaves
    // `entry` out, and one that writes it empty does not decode.
    let empty = message(&[]).replacen(r#","entry":[]"#, "", 1);
    assert_eq!(Err(FeedError::EmptyHistory), read(&empty).map(|_| ()));
    assert!(matches!(read(&message(&[])), Err(FeedError::Decode { .. })));
}

#[test]
fn a_history_entry_off_the_profile_is_refused() {
    let resource = patient("p-1", VALUE, ACTIVE);
    let cases = [
        (
            entry("PATCH", "Patient/p-1", Some(&resource), "200"),
            FeedError::Method { index: 0 },
        ),
        (
            entry("PUT", "Patient/p-1", Some(&resource), "409 Conflict"),
            FeedError::Unsuccessful { index: 0 },
        ),
        (
            entry("PUT", "Patient/p-1", None, "200"),
            FeedError::NoResource { index: 0 },
        ),
        (
            entry(
                "PUT",
                "Patient/p-1",
                Some(r#"{"resourceType":"Basic","code":{"text":"x"}}"#),
                "200",
            ),
            FeedError::NotAPatient { index: 0 },
        ),
        (
            entry("PUT", "Patient/p-2", Some(&resource), "200"),
            FeedError::RequestUrl { index: 0 },
        ),
        (
            entry("DELETE", "Patient", None, "204"),
            FeedError::RequestUrl { index: 0 },
        ),
        (
            entry("POST", "Patient", Some(&merged("p-1", VALUE, "p-2")), "201"),
            FeedError::Merge { index: 0 },
        ),
    ];
    for (entry, refusal) in cases {
        assert_eq!(
            Err(refusal.clone()),
            read(&message(&[entry])).map(|_| ()),
            "{refusal}"
        );
    }
    let no_request =
        r#"{"fullUrl":"https://pmir.example.org/fhir/Patient/p-1","response":{"status":"200"}}"#;
    assert_eq!(
        Err(FeedError::NoRequest { index: 0 }),
        read(&message(&[no_request.to_owned()])).map(|_| ())
    );
    let no_response = r#"{"fullUrl":"https://pmir.example.org/fhir/Patient/p-1","request":{"method":"DELETE","url":"Patient/p-1"}}"#;
    assert_eq!(
        Err(FeedError::NoResponse { index: 0 }),
        read(&message(&[no_response.to_owned()])).map(|_| ())
    );
}

#[test]
fn a_merge_off_the_merged_patient_profile_is_refused() {
    let active = patient(
        "p-1",
        VALUE,
        r#","active":true,"link":[{"other":{"reference":"Patient/p-2"},"type":"replaced-by"}]"#,
    );
    let two_links = patient(
        "p-1",
        VALUE,
        r#","active":false,"link":[{"other":{"reference":"Patient/p-2"},"type":"replaced-by"},{"other":{"reference":"Patient/p-3"},"type":"seealso"}]"#,
    );
    let no_reference = patient(
        "p-1",
        VALUE,
        r#","active":false,"link":[{"other":{"display":"elsewhere"},"type":"replaced-by"}]"#,
    );
    for resource in [active, two_links, no_reference] {
        assert_eq!(
            Err(FeedError::Merge { index: 0 }),
            read(&message(&[entry(
                "PUT",
                "Patient/p-1",
                Some(&resource),
                "200"
            )]))
            .map(|_| ())
        );
    }
}

#[test]
fn two_entries_changing_one_patient_are_refused() {
    assert_eq!(
        Err(FeedError::Duplicate { index: 1 }),
        read(&message(&[update("p-1"), update("p-1")])).map(|_| ())
    );
}

#[test]
fn a_refusal_is_an_operation_outcome_of_the_errors_issue_type() {
    let error = FeedError::Merge { index: 2 };
    assert_eq!(IssueType::Invalid, error.issue());
    assert_eq!(IssueType::NotSupported, FeedError::NotFhirJson.issue());
    let body = String::from_utf8(refusal(&error).expect("an outcome")).expect("UTF-8");
    assert!(
        body.contains(r#""resourceType":"OperationOutcome""#),
        "{body}"
    );
    assert!(body.contains(r#""code":"invalid""#), "{body}");
}
