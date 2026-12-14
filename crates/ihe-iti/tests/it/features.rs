// SPDX-FileCopyrightText: Cadasto B.V.
// SPDX-License-Identifier: MIT OR Apache-2.0

//! The feature boundaries, read from the crate graph one feature at a time
//! (no specification governs them: our own design).
//!
//! Only `xcpd` carries the SOAP 1.2, HL7 v3 and XUA stack: a build of any
//! other feature compiles none of the crates `xcpd` adds and names none of
//! them as a dependency of its own. `quick-xml` itself is in every FHIR
//! feature's graph already, through `fhir-types`, which depends on it
//! unconditionally; what `xcpd` adds is the crate's own use of it, its
//! message ids and its own use of the clock. `balp` stamps each record with
//! its time, so it shares the clock, and never the message ids; every client
//! feature reaches the clock and a JSON reader through `ferrohealth-smart`'s
//! outbound client (`outbound`), never the message ids or a FHIR model of
//! the crate's own; `atna` writes the ITI-55 message with `xcpd` and
//! compiles no FHIR model. No feature
//! reaches another member of this workspace or an application of the
//! family, so any caller can use the crate as it is, and the server sides
//! compile no HTTP server, store or database.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::process::Command;

/// Every feature of the crate.
const FEATURES: &[&str] = &[
    "atna",
    "balp",
    "pixm",
    "pdqm",
    "mcsd",
    "pmir",
    "xcpd",
    "pixm-source",
    "pixm-server",
    "pdqm-server",
    "pmir-server",
    "soap",
    "outbound",
];

/// The server sides are typed readers and writers: no HTTP server, store or
/// database crate is in their graph, so any server can take them.
const SERVER_FEATURES: &[&str] = &["pixm-server", "pdqm-server", "pmir-server"];

/// The HTTP server frameworks, stores and database clients a server side
/// must not compile.
const NO_SERVER_SIDE: &[&str] = &[
    "actix-web",
    "axum",
    "axum-core",
    "deadpool-postgres",
    "diesel",
    "hyper-server",
    "poem",
    "postgres",
    "redb",
    "rusqlite",
    "sled",
    "sqlx",
    "tokio-postgres",
    "warp",
];

/// The crates only `xcpd` compiles.
const XCPD_ONLY: &[&str] = &["uuid"];

/// The crates `xcpd` names as dependencies of its own for its stack.
const XCPD_DIRECT: &[&str] = &["jiff", "quick-xml", "uuid"];

/// The workspace root, two levels above this crate's manifest.
const ROOT: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../..");

/// A cargo home of its own for a child cargo, in a temporary directory whose
/// `registry` and `git` link to the real home's.
///
/// The child resolves offline from the lockfile and the registry already on
/// disk (`--frozen`), which only reads those caches, yet cargo still takes
/// the package cache lock of its home, and a cargo building elsewhere on the
/// machine holds that lock for its whole build. No other cargo takes the lock
/// of this home (the Cargo book, "Cargo Home"). The engine's architecture
/// tests do the same; this crate keeps its own copy because the testkit
/// depends on it, and a dev-dependency back on the testkit would unify the
/// testkit's features of this crate into every test build of it.
#[expect(
    clippy::disallowed_methods,
    reason = "a test-run switch is an environment variable of the test runner, which is no configuration"
)]
fn private_cargo_home() -> tempfile::TempDir {
    let home = tempfile::tempdir().expect("a temporary cargo home");
    let shared = std::env::var_os("CARGO_HOME").map_or_else(
        || {
            std::env::home_dir()
                .expect("CARGO_HOME or a home directory names the cargo home")
                .join(".cargo")
        },
        PathBuf::from,
    );
    for cache in ["registry", "git"] {
        let source = shared.join(cache);
        if source.exists() {
            std::os::unix::fs::symlink(&source, home.path().join(cache))
                .expect("the shared cache links into the private home");
        }
    }
    home
}

/// The packages one build of the crate with only `feature` on compiles,
/// through normal dependencies: the whole closure, and the crate with the
/// dependencies it names itself.
struct Graph {
    closure: BTreeSet<String>,
    direct: BTreeSet<String>,
}

/// The [`Graph`] of `feature`, read from one `cargo tree` with each line
/// prefixed by its depth, so the closure and the direct dependencies come
/// from the same child cargo.
fn tree(feature: &str) -> Graph {
    let home = private_cargo_home();
    let output = Command::new(env!("CARGO"))
        .env("CARGO_HOME", home.path())
        .env("CARGO_CACHE_AUTO_CLEAN_FREQUENCY", "never")
        .arg("tree")
        .arg("--manifest-path")
        .arg(Path::new(ROOT).join("Cargo.toml"))
        .args(["--package", "ihe-iti"])
        .args(["--edges", "normal"])
        .args(["--prefix", "depth", "--format", "{p}"])
        .args(["--no-default-features", "--features", feature, "--frozen"])
        .output()
        .expect("cargo tree runs");
    assert!(
        output.status.success(),
        "cargo tree failed for {feature}: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let mut graph = Graph {
        closure: BTreeSet::new(),
        direct: BTreeSet::new(),
    };
    for line in String::from_utf8(output.stdout)
        .expect("UTF-8 output")
        .lines()
    {
        let name_at = line
            .find(|c: char| !c.is_ascii_digit())
            .expect("a cargo tree line names a package after its depth");
        let (depth, rest) = line.split_at(name_at);
        let depth: u32 = depth
            .parse()
            .expect("each cargo tree line opens with its depth");
        let name = rest
            .split_whitespace()
            .next()
            .expect("a cargo tree line names a package")
            .to_owned();
        if depth <= 1 {
            graph.direct.insert(name.clone());
        }
        graph.closure.insert(name);
    }
    assert!(
        graph.direct.contains("ihe-iti"),
        "cargo tree for {feature} did not list the crate itself, so its output was not read"
    );
    graph
}

/// The package names of the members under one workspace directory.
fn members(directory: &str) -> BTreeSet<String> {
    std::fs::read_dir(Path::new(ROOT).join(directory))
        .expect("a workspace directory")
        .filter_map(Result::ok)
        .filter(|entry| entry.path().join("Cargo.toml").is_file())
        .map(|entry| entry.file_name().to_string_lossy().into_owned())
        .collect()
}

#[test]
fn only_xcpd_compiles_the_hl7_v3_and_xua_stack_and_soap_only_the_envelope() {
    let xcpd = tree("xcpd");
    for name in XCPD_ONLY {
        assert!(
            xcpd.closure.contains(*name),
            "xcpd lost {name}: {:?}",
            xcpd.closure
        );
    }
    for name in XCPD_DIRECT {
        assert!(xcpd.direct.contains(*name), "xcpd names {name}");
    }
    let mut soap = None;
    for feature in FEATURES.iter().filter(|feature| **feature != "xcpd") {
        let graph = tree(feature);
        let closure = &graph.closure;
        let leaked: Vec<&&str> = XCPD_ONLY
            .iter()
            .filter(|name| closure.contains(**name))
            .collect();
        assert!(leaked.is_empty(), "{feature} compiles {leaked:?}");
        if ["soap", "atna", "balp"].contains(feature) {
            if *feature == "soap" {
                soap = Some(graph.direct);
            }
            continue;
        }
        let named: Vec<&&str> = XCPD_DIRECT
            .iter()
            .filter(|name| graph.direct.contains(**name))
            .collect();
        assert!(named.is_empty(), "{feature} names {named:?} itself");
    }
    let soap = soap.expect("FEATURES lists soap");
    assert!(
        soap.contains("quick-xml"),
        "soap reads with quick-xml: {soap:?}"
    );
}

/// Whether the build of `features` compiles no FHIR model and names no JSON
/// reader of its own; `ferrohealth-smart` reads its token answers with one.
fn compiles_no_fhir_model(features: &str) {
    let Graph { closure, direct } = tree(features);
    assert!(
        !closure.contains("fhir-types"),
        "{features} compiles fhir-types: {closure:?}"
    );
    assert!(
        !direct.contains("serde_json"),
        "{features} names serde_json itself: {direct:?}"
    );
}

#[test]
fn the_outbound_client_and_the_envelope_compile_no_fhir_model() {
    for feature in ["outbound", "soap"] {
        compiles_no_fhir_model(feature);
    }
}

#[test]
fn the_iti_55_audit_message_compiles_no_fhir_model() {
    compiles_no_fhir_model("xcpd,atna");
}

#[test]
fn no_feature_depends_on_another_member_or_an_application() {
    let mut internal = members("crates");
    if Path::new(ROOT).join("app").is_dir() {
        internal.extend(members("app"));
    }
    assert!(internal.remove("ihe-iti"), "the crate map lost ihe-iti");
    for feature in FEATURES {
        let closure = tree(feature).closure;
        let reached: Vec<&String> = closure
            .iter()
            .filter(|name| {
                internal.contains(*name)
                    || ["ferropix-", "ferrofed-", "ferroehr-"]
                        .iter()
                        .any(|application| name.starts_with(application))
            })
            .collect();
        assert!(reached.is_empty(), "{feature} depends on {reached:?}");
    }
}

#[test]
fn the_server_sides_compile_no_http_server_store_or_database() {
    for feature in SERVER_FEATURES {
        let closure = tree(feature).closure;
        let reached: Vec<&&str> = NO_SERVER_SIDE
            .iter()
            .filter(|name| closure.contains(**name))
            .collect();
        assert!(reached.is_empty(), "{feature} compiles {reached:?}");
    }
}

/// The fhir-types features R4 needs: `fhir-types` gates the resources of
/// every release it compiles behind `resources`, so a feature that turned it
/// on would compile them all in a product that enables another release.
const R4_ONLY: &[&str] = &["r4", "r4-resources", "terminology"];

/// The features of `fhir-types` the build of `feature` turns on itself.
fn fhir_types_features(feature: &str) -> BTreeSet<String> {
    let home = private_cargo_home();
    let output = Command::new(env!("CARGO"))
        .env("CARGO_HOME", home.path())
        .env("CARGO_CACHE_AUTO_CLEAN_FREQUENCY", "never")
        .arg("tree")
        .arg("--manifest-path")
        .arg(Path::new(ROOT).join("Cargo.toml"))
        .args(["--package", "ihe-iti"])
        .args(["--edges", "features,normal", "--invert", "fhir-types"])
        .args(["--depth", "1", "--prefix", "none"])
        .args(["--no-default-features", "--features", feature, "--frozen"])
        .output()
        .expect("cargo tree runs");
    assert!(
        output.status.success(),
        "cargo tree failed for {feature}: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8(output.stdout)
        .expect("UTF-8 output")
        .lines()
        .filter_map(|line| line.strip_prefix("fhir-types feature \""))
        .filter_map(|rest| rest.split('"').next())
        .map(str::to_owned)
        .collect()
}

#[test]
fn every_fhir_feature_asks_fhir_types_for_r4_only() {
    for feature in FEATURES {
        if !tree(feature).closure.contains("fhir-types") {
            continue;
        }
        let enabled = fhir_types_features(feature);
        assert!(
            enabled.contains("r4"),
            "{feature} lists no fhir-types feature, so its output was not read: {enabled:?}"
        );
        let beyond: Vec<&String> = enabled
            .iter()
            .filter(|name| !R4_ONLY.contains(&name.as_str()))
            .collect();
        assert!(
            beyond.is_empty(),
            "{feature} turns on fhir-types {beyond:?}"
        );
    }
}
