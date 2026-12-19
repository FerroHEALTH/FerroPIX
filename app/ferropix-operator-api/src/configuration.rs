// SPDX-FileCopyrightText: Cadasto B.V.
// SPDX-License-Identifier: BUSL-1.1

//! The server's running settings, `GET {base}/operator/configuration`.
//!
//! FerroPIX keeps no configuration store: the settings are read from the
//! file and the environment at start, so they are shown read-only, each key
//! with its value and where the value came from, the file named once. A
//! change is made in the file or the environment and takes effect at the
//! next start. No specification governs this document: our own design.

use serde::{Deserialize, Serialize};

/// Where a setting's value came from.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Origin {
    /// The configuration file.
    File,
    /// An environment variable or a `--set` argument, which win over the
    /// file.
    Environment,
    /// Nothing sets it: the built-in default.
    Default,
}

/// One setting.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Setting {
    /// Its key, a dotted path from the top of the file.
    pub key: String,
    /// Its value, written as TOML writes it, a secret as `***` and a URL
    /// with its credentials masked.
    pub value: String,
    /// Where the value came from.
    pub origin: Origin,
}

/// The settings of one top-level table.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Section {
    /// The table, such as `server` or `audit`; absent for the keys at the
    /// top of the file.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub table: Option<String>,
    /// Its settings, ordered by key.
    pub settings: Vec<Setting>,
}

/// What `GET {base}/operator/configuration` answers with.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Configuration {
    /// The configuration file, by its name, when the server read one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub file: Option<String>,
    /// The keys at the top of the file first, then each table by its name.
    pub sections: Vec<Section>,
}
