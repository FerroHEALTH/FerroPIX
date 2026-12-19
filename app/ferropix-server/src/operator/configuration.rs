// SPDX-FileCopyrightText: Cadasto B.V.
// SPDX-License-Identifier: BUSL-1.1

//! `GET {base}/operator/configuration`: the server's running settings, read
//! only, each key with where its value came from.
//!
//! FerroPIX keeps no configuration store: the tree is read from the file
//! and the environment at start, and a change takes effect at the next
//! start. The document is the tree `ferropix config check` renders, grouped
//! by its top-level tables: each value is written as TOML from the tree's
//! own serialization, whose secret types write `***` in place of a secret
//! and mask a URL's credentials. The tables another document carries are
//! left out: `[matching]` (`GET /operator/matching`) and `[[domain]]` and
//! `[[pseudonym_domain]]` (the domain documents). No specification governs
//! the API: our own design.

use std::collections::BTreeMap;

use crate::outcome::body;
use axum::response::Response;
use ferropix_operator_api::configuration::{Configuration, Origin, Section, Setting};
use http::StatusCode;

use ferrohealth_config::provenance::{Provenance, Source};

use crate::operator::{Operator, wire};

/// The top-level tables another operator document carries.
const SHOWN_ELSEWHERE: [&str; 3] = ["matching", "domain", "pseudonym_domain"];

/// Answers the running settings.
#[must_use]
pub fn answer(operator: &Operator) -> Response {
    body(
        StatusCode::OK,
        &document(
            &operator.configured.running,
            &operator.configured.provenance,
        ),
        wire::JSON,
    )
}

/// Returns the configuration document of the serialized tree `running`,
/// each key marked by `provenance`.
#[must_use]
pub fn document(running: &toml::Table, provenance: &Provenance) -> Configuration {
    let setting = |key: String, value: &toml::Value| Setting {
        value: value.to_string(),
        origin: origin_of(provenance.source(&key)),
        key,
    };
    let mut top = Vec::new();
    let mut tables: BTreeMap<&str, Vec<Setting>> = BTreeMap::new();
    for (name, value) in running {
        if SHOWN_ELSEWHERE.contains(&name.as_str()) {
            continue;
        }
        match value {
            toml::Value::Table(table) => {
                let mut settings = Vec::new();
                leaves(name, table, &mut |key, value| {
                    settings.push(setting(key, value));
                });
                tables.insert(name, settings);
            }
            other => top.push(setting(name.clone(), other)),
        }
    }
    let mut sections = Vec::with_capacity(tables.len() + 1);
    if !top.is_empty() {
        sections.push(Section {
            table: None,
            settings: top,
        });
    }
    sections.extend(tables.into_iter().map(|(name, settings)| Section {
        table: Some(name.to_owned()),
        settings,
    }));
    Configuration {
        file: file_name(provenance),
        sections,
    }
}

/// Hands every leaf below the table `prefix` holds to `visit`, by its
/// dotted key, in key order; an array of tables is one leaf.
fn leaves(prefix: &str, table: &toml::Table, visit: &mut impl FnMut(String, &toml::Value)) {
    for (name, value) in table {
        let key = format!("{prefix}.{name}");
        match value {
            toml::Value::Table(inner) => leaves(&key, inner, visit),
            other => visit(key, other),
        }
    }
}

/// The name of the configuration file the load read, without its
/// directory, when it read one.
#[must_use]
pub fn file_name(provenance: &Provenance) -> Option<String> {
    provenance
        .file()
        .and_then(std::path::Path::file_name)
        .map(|name| name.to_string_lossy().into_owned())
}

/// The wire origin of the layer a key's value came from.
#[must_use]
pub const fn origin_of(source: Source) -> Origin {
    match source {
        Source::File => Origin::File,
        // NOTE: no specification governs this: our own design; FerroUI draws no
        // source for a `--set` value, which overrides the start as a variable does.
        Source::Environment | Source::Set => Origin::Environment,
        Source::Default => Origin::Default,
    }
}

#[cfg(test)]
mod tests {
    use ferropix_operator_api::configuration::{Configuration, Origin};

    use std::collections::BTreeMap;
    use std::path::Path;

    use super::document;
    use crate::config::{Config, loader};

    /// Returns the document of the tree `file` and `environment` load.
    fn loaded(file: &str, environment: &[(&str, &str)]) -> Configuration {
        let environment = environment
            .iter()
            .map(|(name, value)| ((*name).to_owned(), (*value).to_owned()))
            .collect::<BTreeMap<_, _>>();
        let loaded = loader()
            .expect("the namespace is valid")
            .load_sources::<Config>(
                Some(file),
                Some(Path::new("/etc/ferropix/ferropix.toml")),
                &environment,
            )
            .expect("the tree loads");
        let running = toml::Table::try_from(loaded.settings()).expect("the tree serializes");
        document(&running, loaded.provenance())
    }

    #[test]
    fn every_key_is_grouped_by_its_table_with_its_origin() {
        let read = loaded(
            "public_base_url = \"https://pix.example.org\"\n[server]\nlisten = \"0.0.0.0:8080\"\n",
            &[("FERROPIX__OPERATOR__ENABLED", "false")],
        );
        assert_eq!(read.file.as_deref(), Some("ferropix.toml"));
        let top = read.sections.first().expect("the top of the file");
        assert_eq!(None, top.table, "the top-level keys come first");
        let tables: Vec<&str> = read
            .sections
            .iter()
            .filter_map(|section| section.table.as_deref())
            .collect();
        let mut sorted = tables.clone();
        sorted.sort_unstable();
        assert_eq!(sorted, tables, "the tables follow by name");
        let origin = |key: &str| {
            read.sections
                .iter()
                .flat_map(|section| &section.settings)
                .find(|setting| setting.key == key)
                .map(|setting| (setting.origin, setting.value.as_str()))
        };
        assert_eq!(
            Some((Origin::File, "\"https://pix.example.org\"")),
            origin("public_base_url")
        );
        assert_eq!(
            Some((Origin::File, "\"0.0.0.0:8080\"")),
            origin("server.listen")
        );
        assert_eq!(
            Some((Origin::Environment, "false")),
            origin("operator.enabled")
        );
        assert_eq!(
            Some(Origin::Default),
            origin("db.pool_size").map(|(o, _)| o)
        );
    }

    #[test]
    fn the_tables_other_documents_carry_are_left_out() {
        let read = loaded(
            "[matching]\nlink_at = 0.95\n[[domain]]\nsystem = \"urn:oid:2.999.1\"\nname = \"East\"\nkind = \"local\"\n",
            &[],
        );
        for table in ["matching", "domain", "pseudonym_domain"] {
            assert!(
                read.sections
                    .iter()
                    .all(|section| section.table.as_deref() != Some(table)),
                "[{table}] has its own document"
            );
        }
    }

    #[test]
    fn a_secret_from_the_file_or_the_environment_is_never_shown() {
        let read = loaded(
            "[auth.issuer.idp]\nissuer = \"https://user:Qz7file@idp.example.org\"\n",
            &[(
                "FERROPIX__DB__URL",
                "postgres://ferropix:Qz7environment@db.example.org/ferropix",
            )],
        );
        let text = serde_json::to_string(&read).expect("the document writes");
        assert!(!text.contains("Qz7file"), "the file's secret stays out");
        assert!(
            !text.contains("Qz7environment"),
            "the environment's secret stays out"
        );
        let value = |key: &str| {
            read.sections
                .iter()
                .flat_map(|section| &section.settings)
                .find(|setting| setting.key == key)
                .map(|setting| (setting.origin, setting.value.clone()))
        };
        assert_eq!(
            Some((
                Origin::Environment,
                String::from("\"postgres://***@db.example.org/ferropix\"")
            )),
            value("db.url")
        );
        let issuer = value("auth.issuer.idp.issuer").expect("the issuer");
        assert_eq!(Origin::File, issuer.0);
        assert!(issuer.1.contains("***"), "the userinfo is masked");
    }
}
