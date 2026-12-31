// SPDX-FileCopyrightText: Cadasto B.V.
// SPDX-License-Identifier: BUSL-1.1

//! The FHIR definitions the site serves at the addresses the server writes, and the codes
//! the book names (#1453). No specification governs them: our own design.
#![expect(
    clippy::disallowed_types,
    reason = "the test seam: the definitions are read as JSON values"
)]

use ihe_iti::pixm::refusal::{FEED_REFUSAL, FeedRefusal, NUMBER_HOLDER_KEPT};
use serde_json::Value;

/// The text of `file` under the website.
fn website(file: &str) -> String {
    let path = format!("{}/../../website/{file}", env!("CARGO_MANIFEST_DIR"));
    std::fs::read_to_string(&path).unwrap_or_else(|error| panic!("{path}: {error}"))
}

/// The definition the site serves at `canonical`, which has a page there as well.
fn served(canonical: &str) -> Value {
    let place = canonical
        .strip_prefix("https://ferropix.eu/")
        .expect("an address of the site");
    let page = website(&format!("landing/{place}.html"));
    assert!(page.contains(&format!("/{place}.json")), "{place}");
    let definition: Value =
        serde_json::from_str(&website(&format!("landing/{place}.json"))).expect("JSON");
    assert_eq!(canonical, definition["url"]);
    definition
}

#[test]
fn the_code_system_and_the_book_hold_each_code_the_server_writes() {
    let system = served(FEED_REFUSAL);
    let concepts = system["concept"].as_array().expect("concepts");
    let codes: Vec<&str> = concepts
        .iter()
        .filter_map(|concept| concept["code"].as_str())
        .collect();
    let written: Vec<&str> = FeedRefusal::ALL.iter().map(|one| one.code()).collect();
    assert_eq!(written, codes);
    assert_eq!(
        Some(codes.len()),
        system["count"]
            .as_u64()
            .and_then(|count| usize::try_from(count).ok())
    );
    let page = website("book/src/integrate/pixm-manager.md");
    for code in codes {
        assert!(page.contains(&format!("\n| `{code}` | ")), "{code}");
    }
}

#[test]
fn the_extension_is_one_of_a_capability_statement_with_a_boolean() {
    let extension = served(NUMBER_HOLDER_KEPT);
    assert_eq!("CapabilityStatement", extension["context"][0]["expression"]);
    let elements = extension["differential"]["element"]
        .as_array()
        .expect("elements");
    let fixed = |element: &&Value| element["fixedUri"] == NUMBER_HOLDER_KEPT;
    assert_eq!(1, elements.iter().filter(fixed).count());
    let value = |element: &&Value| element["type"][0]["code"] == "boolean";
    assert_eq!(1, elements.iter().filter(value).count());
}
