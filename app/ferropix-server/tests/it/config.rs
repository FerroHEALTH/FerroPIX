// SPDX-FileCopyrightText: Cadasto B.V.
// SPDX-License-Identifier: BUSL-1.1

//! Every section of the configuration tree loads, and every refusal the
//! tree names is its own case.

use std::collections::BTreeMap;

use ferrohealth_server::cli::ConfigArgs;
use ferropix_server::config::Config;
use ferropix_server::config::error::Error;
use ferropix_server::config::section::domain::DomainKind;
use ferropix_server::config::section::profiles::Deprecated;
use nl_generic_functions::identification::{BSN_SYSTEMS, PSEUDO_BSN_SYSTEM};

use crate::support::{FULL, PASSWORD, PHC, Secrets};

/// Reads `text` with the secret files of `secrets` and resolves it.
fn resolve(
    text: &str,
    secrets: &Secrets,
) -> Result<ferropix_server::config::settings::Settings, Error> {
    Config::from_sources(Some(text), &secrets.environment())?.resolve()
}

#[test]
fn every_section_loads_and_resolves() {
    let secrets = Secrets::new();
    let settings = resolve(FULL, &secrets).expect("the full configuration resolves");
    assert_eq!("/pix", settings.server.base_path.as_str());
    assert_eq!(
        "https://pix.example.org/pix",
        settings.public_base_url.as_str()
    );
    assert_eq!(1000, settings.server.drain_delay.as_millis());
    assert_eq!(5000, settings.server.shutdown_timeout.as_millis());
    assert_eq!(8080, settings.server.listen.port());
    assert!(
        settings
            .telemetry
            .otlp
            .as_ref()
            .is_some_and(|otlp| !otlp.endpoint.is_empty())
    );
    assert_eq!(20, settings.db.pool_size);
    assert!(!settings.db.migrate);
    assert_eq!(1, settings.auth.resolved.issuers.len());
    assert!(settings.auth.admits("west-lab"));
    assert_eq!(2, settings.domains.len());
    assert_eq!(
        Some(DomainKind::Authoritative),
        settings.domains.get(1).map(|domain| domain.kind)
    );
    assert!(
        settings
            .domains
            .get(1)
            .is_some_and(|domain| domain.sensitive),
        "a domain is sealed unless it says otherwise"
    );
    assert_eq!(1, settings.matching.fields.len());
    assert!(settings.pixm.remove_patient);
    assert_eq!(Deprecated::Omit, settings.pdqm.deprecated);
    assert_eq!(5, settings.pmir.max_attempts);
    assert_eq!(
        vec!["https://ehr.example.org/pmir"],
        settings
            .pmir
            .consumers
            .iter()
            .map(|consumer| consumer.base.as_str())
            .collect::<Vec<_>>()
    );
    assert_eq!(
        Some(1),
        settings.hl7v2.as_ref().map(|hl7v2| hl7v2.senders.len())
    );
    assert_eq!(
        Some(32),
        settings
            .hl7v2
            .as_ref()
            .map(|hl7v2| hl7v2.max_connections.get())
    );
    assert_eq!(
        Some("urn:oid:2.999.60.1"),
        settings
            .xcpd
            .as_ref()
            .map(|xcpd| xcpd.community.to_string())
            .as_deref()
    );
    assert_eq!(200, settings.outbox.batch);
    assert!(settings.audit.repository.is_some());
    assert!(settings.operator.enabled);
    assert!(settings.usage_report.enabled);
}

#[test]
fn an_unknown_key_is_refused_in_every_table_and_named() {
    let secrets = Secrets::new();
    for (table, anchor) in [
        ("top level", "profile = \"production\"\n"),
        ("[server]", "[server]\n"),
        ("[telemetry]", "[telemetry]\n"),
        ("[db]", "[db]\n"),
        ("[auth]", "[auth]\n"),
        ("[auth.issuer.idp]", "[auth.issuer.idp]\n"),
        ("[auth.issuer.idp.profile]", "[auth.issuer.idp.profile]\n"),
        ("[[trust.issuer]]", "[[trust.issuer]]\n"),
        ("[[domain]]", "[[domain]]\n"),
        ("[matching]", "[matching]\n"),
        (
            "[matching.fields.family_name]",
            "[matching.fields.family_name]\n",
        ),
        ("[pixm]", "[pixm]\n"),
        ("[pdqm]", "[pdqm]\n"),
        ("[pmir]", "[pmir]\n"),
        ("[pmir.feed]", "[pmir.feed]\n"),
        ("[[pmir.feed.consumers]]", "[[pmir.feed.consumers]]\n"),
        ("[hl7v2]", "[hl7v2]\n"),
        ("[[hl7v2.senders]]", "[[hl7v2.senders]]\n"),
        ("[terminology.endpoint]", "[terminology.endpoint]\n"),
        (
            "[terminology.endpoint.retry]",
            "[terminology.endpoint.retry]\n",
        ),
        ("[xcpd]", "[xcpd]\n"),
        ("[outbox]", "[outbox]\n"),
        ("[audit]", "[audit]\n"),
        ("[audit.endpoint]", "[audit.endpoint]\n"),
        ("[operator]", "[operator]\n"),
        ("[usage_report]", "[usage_report]\n"),
    ] {
        let text = FULL.replacen(anchor, &format!("{anchor}misspelt_key = 1\n"), 1);
        assert_ne!(FULL, text, "{table} is in the full configuration");
        let error = resolve(&text, &secrets).expect_err("an unknown key is refused");
        assert!(
            matches!(error, Error::Load(_)),
            "{table}: a load refusal, not {error:?}"
        );
        assert!(
            error.to_string().contains("misspelt_key"),
            "{table}: the refusal names the key: {error}"
        );
    }
    for (table, text) in [
        (
            "[dev]",
            "profile = \"development\"\n[dev]\nmisspelt_key = 1\n",
        ),
        ("[auth.basic]", "[auth.basic]\nmisspelt_key = 1\n"),
    ] {
        let error = Config::from_sources(Some(text), &BTreeMap::new())
            .expect_err("an unknown key is refused");
        assert!(
            error.to_string().contains("misspelt_key"),
            "{table}: {error}"
        );
    }
}

#[test]
fn a_bare_secret_is_refused_under_production_where_its_file_is_required() {
    let secrets = Secrets::new();
    let mut environment = secrets.environment();
    environment.remove("FERROPIX__DB__URL_FILE");
    environment.insert(
        String::from("FERROPIX__DB__URL"),
        format!("postgres://ferropix:{PASSWORD}@db.invalid/pix"),
    );
    let error = Config::from_sources(Some(FULL), &environment)
        .expect("the tree reads")
        .resolve()
        .expect_err("production takes the URL from url_file");
    assert!(
        matches!(&error, Error::InlineSecret { key } if key == "db.url"),
        "{error:?}"
    );
    assert!(!error.to_string().contains(PASSWORD), "{error}");
    let development = FULL
        .replacen("profile = \"production\"", "profile = \"development\"", 1)
        .replacen(
            "[db]\n",
            &format!("[db]\nurl = \"postgres://ferropix:{PASSWORD}@db.invalid/pix\"\n"),
            1,
        );
    let mut environment = secrets.environment();
    environment.remove("FERROPIX__DB__URL_FILE");
    Config::from_sources(Some(&development), &environment)
        .expect("the tree reads")
        .resolve()
        .expect("development admits the bare URL");
}

#[test]
fn a_domain_whose_source_client_no_issuer_admits_is_refused() {
    let secrets = Secrets::new();
    let text = FULL.replacen(
        "source_client_id = \"west-lab\"",
        "source_client_id = \"north-lab\"",
        1,
    );
    let error = resolve(&text, &secrets).expect_err("no issuer lists north-lab");
    assert!(
        matches!(&error, Error::ClientNotAdmitted { index: 1, client } if client == "north-lab"),
        "{error:?}"
    );
}

#[test]
fn a_system_seeded_twice_is_refused() {
    let secrets = Secrets::new();
    let text = FULL.replacen(
        "system = \"https://example.org/fhir/sid/national\"",
        "system = \"urn:oid:2.999.1.1\"",
        1,
    );
    let error = resolve(&text, &secrets).expect_err("one entry per system");
    assert!(
        matches!(&error, Error::DuplicateSystem { index: 1, system } if system == "urn:oid:2.999.1.1"),
        "{error:?}"
    );
}

#[test]
fn a_domain_without_its_kind_or_with_a_system_that_is_no_uri_is_refused() {
    let secrets = Secrets::new();
    let kindless = FULL.replacen("kind = \"local\"\n", "", 1);
    assert!(matches!(
        resolve(&kindless, &secrets),
        Err(Error::Missing { key }) if key == "domain[0].kind"
    ));
    let bad = FULL.replacen("urn:oid:2.999.1.1\"\nname", "east\"\nname", 1);
    assert!(matches!(
        resolve(&bad, &secrets),
        Err(Error::Value { key, .. }) if key == "domain[0].system"
    ));
}

#[test]
fn a_domain_without_its_identifier_type_or_with_one_outside_the_value_set_is_refused() {
    let secrets = Secrets::new();
    let typeless = FULL.replacen("identifier_type = \"PI\"\n", "", 1);
    assert!(matches!(
        resolve(&typeless, &secrets),
        Err(Error::Missing { key }) if key == "domain[0].identifier_type"
    ));
    let unknown = FULL.replacen("identifier_type = \"PI\"", "identifier_type = \"XX\"", 1);
    assert!(
        resolve(&unknown, &secrets).is_err(),
        "XX is no identifier type"
    );
    let ehds = FULL.replacen(
        "identifier_type = \"PI\"",
        "identifier_type = \"REGPID\"",
        1,
    );
    assert!(resolve(&ehds, &secrets).is_ok(), "an EHDS code of Table 26");
}

#[test]
fn a_domain_names_its_time_zone_as_the_iana_database_does() {
    let secrets = Secrets::new();
    let with = |zone: &str| {
        let named = format!("identifier_type = \"PI\"\ntime_zone = \"{zone}\"");
        resolve(
            &FULL.replacen("identifier_type = \"PI\"", &named, 1),
            &secrets,
        )
    };
    let settings = with("Europe/Amsterdam").expect("a zone");
    assert_eq!(
        Some("Europe/Amsterdam"),
        settings.domains[0].time_zone.as_deref()
    );
    for none in ["Amsterdam", "europe/amsterdam", "+01:00", "Etc/Unknown", ""] {
        assert!(
            matches!(with(none), Err(Error::Value { key, .. }) if key == "domain[0].time_zone"),
            "{none}"
        );
    }
}

#[test]
fn the_dev_table_is_refused_under_production() {
    let secrets = Secrets::new();
    let text = format!("{FULL}\n[dev]\nloopback = false\n");
    let error = resolve(&text, &secrets).expect_err("production refuses [dev]");
    assert!(matches!(error, Error::DevUnderProduction), "{error:?}");
}

#[test]
fn a_basic_user_is_refused_under_production() {
    let secrets = Secrets::new();
    let text = format!(
        "{FULL}\n[[auth.basic.users]]\nuser = \"dev-steward\"\npassword_hash = \"{PHC}\"\n\n[basic_grants.dev-steward]\nscopes = [\"__ferropix.steward\"]\n"
    );
    let error = resolve(&text, &secrets).expect_err("production refuses Basic");
    assert!(
        matches!(&error, Error::DevelopmentOnly { key, .. } if key == "auth.basic"),
        "{error:?}"
    );
}

#[test]
fn the_dev_profile_runs_on_loopback_with_basic_users_and_refuses_another_address() {
    let secrets = Secrets::new();
    let development = format!(
        r#"
profile = "development"
public_base_url = "http://localhost:8080"

[server]
listen = "127.0.0.1:8080"

[auth.issuer.dev]
issuer = "http://127.0.0.1:8180/dev"

[[trust.issuer]]
issuer = "dev"
clients = ["dev-source"]

[[auth.basic.users]]
user = "dev-steward"
password_hash = "{PHC}"

[basic_grants.dev-steward]
scopes = ["__ferropix.steward"]

[[domain]]
system = "urn:oid:2.999.1.1"
name = "Development hospital"
kind = "local"
identifier_type = "PI"
source_client_id = "dev-source"

[dev]
"#
    );
    let settings = resolve(&development, &secrets).expect("the development profile resolves");
    assert!(settings.dev.is_some_and(|dev| dev.loopback));
    let wide = development.replacen("127.0.0.1:8080", "0.0.0.0:8080", 1);
    let error = resolve(&wide, &secrets).expect_err("[dev] loopback holds by default");
    assert!(
        matches!(&error, Error::NotLoopback { key } if key == "server.listen"),
        "{error:?}"
    );
    let opened = wide.replacen("[dev]\n", "[dev]\nloopback = false\n", 1);
    resolve(&opened, &secrets).expect("loopback = false admits any address");
    let undeclared = development.replacen("[dev]\n", "", 1);
    let error = resolve(&undeclared, &secrets).expect_err("Basic users ride with [dev] only");
    assert!(
        matches!(&error, Error::DevTableRequired { key } if key == "auth.basic"),
        "{error:?}"
    );
    assert!(
        !error.to_string().contains("dev-steward"),
        "the refusal names the key and never the value"
    );
}

#[test]
fn a_basic_user_granted_a_system_scope_fails_at_boot_naming_the_user() {
    let secrets = Secrets::new();
    let text = format!(
        r#"
profile = "development"
public_base_url = "http://localhost:8080"

[server]
listen = "127.0.0.1:8080"

[[auth.basic.users]]
user = "dev-steward"
password_hash = "{PHC}"

[[auth.basic.users]]
user = "east-lab"
password_hash = "{PHC}"

[basic_grants.dev-steward]
scopes = ["__ferropix.steward"]

[basic_grants.east-lab]
scopes = ["system/Patient.cud"]

[dev]
"#
    );
    let error = resolve(&text, &secrets).expect_err("a Basic user is a person");
    assert!(
        matches!(&error, Error::BasicSystemScope { user } if user == "east-lab"),
        "{error:?}"
    );
    assert!(error.to_string().contains("east-lab"), "{error}");
}

#[test]
fn a_basic_users_scopes_or_roles_key_is_refused_as_unknown() {
    for line in ["scopes = [\"__ferropix.steward\"]", "roles = [\"steward\"]"] {
        let text = format!(
            "[[auth.basic.users]]\nuser = \"dev-steward\"\npassword_hash = \"{PHC}\"\n{line}\n"
        );
        Config::from_sources(Some(&text), &BTreeMap::new())
            .expect_err("a Basic user holds the credential alone");
    }
}

#[test]
fn a_grant_naming_a_user_auth_does_not_list_fails_at_boot_naming_the_user() {
    let secrets = Secrets::new();
    let text = format!(
        r#"
profile = "development"
public_base_url = "http://localhost:8080"

[server]
listen = "127.0.0.1:8080"

[[auth.basic.users]]
user = "dev-steward"
password_hash = "{PHC}"

[basic_grants.dev-stewart]
scopes = ["__ferropix.steward"]

[dev]
"#
    );
    let error = resolve(&text, &secrets).expect_err("a misspelt user-id never grants");
    assert!(matches!(error, Error::BasicGrants { .. }), "{error:?}");
    let cause = std::error::Error::source(&error).map(ToString::to_string);
    assert!(
        cause
            .as_deref()
            .is_some_and(|cause| cause.contains("dev-stewart")),
        "{cause:?}"
    );
}

#[test]
fn a_basic_user_is_never_the_source_of_a_domain() {
    let secrets = Secrets::new();
    let text = format!(
        r#"
profile = "development"
public_base_url = "http://localhost:8080"

[server]
listen = "127.0.0.1:8080"

[[auth.basic.users]]
user = "dev-source"
password_hash = "{PHC}"

[basic_grants.dev-source]
scopes = ["__ferropix.steward"]

[[domain]]
system = "urn:oid:2.999.1.1"
name = "Development hospital"
kind = "local"
identifier_type = "PI"
source_client_id = "dev-source"

[dev]
"#
    );
    let error = resolve(&text, &secrets).expect_err("no issuer lists dev-source");
    assert!(
        matches!(&error, Error::ClientNotAdmitted { index: 0, client } if client == "dev-source"),
        "{error:?}"
    );
}

/// Walks the cause chain of `error` into one line, as `config check` prints
/// it.
fn chain(error: &Error) -> String {
    let mut text = error.to_string();
    let mut cause = std::error::Error::source(error);
    while let Some(inner) = cause {
        text.push_str(": ");
        text.push_str(&inner.to_string());
        cause = inner.source();
    }
    text
}

/// Reads `text` as the file `--config` names, with the `--set` pairs of
/// `sets`, as the run path does.
fn load(text: &str, sets: &[(&str, &str)]) -> Result<(), Error> {
    let directory = tempfile::tempdir().expect("a temporary directory");
    let path = directory.path().join("ferropix.toml");
    std::fs::write(&path, text).expect("the file is written");
    let args = ConfigArgs {
        config: Some(path),
        sets: sets
            .iter()
            .map(|(key, value)| ((*key).to_owned(), (*value).to_owned()))
            .collect(),
    };
    Config::load(&args).map(drop)
}

#[test]
fn every_key_v0_0_24_renamed_fails_as_an_unknown_key() {
    let issuer = "[auth.issuer.idp]\nissuer = \"https://idp.example.org/realms/pix\"\n";
    for (key, text, sets) in [
        (
            "outbox.retention_days",
            String::from("[outbox]\nretention_days = 14\n"),
            &[][..],
        ),
        (
            "audit.timeout_ms",
            String::from("[audit]\ntimeout_ms = 3000\n"),
            &[],
        ),
        (
            "audit.url",
            String::from("[audit]\nurl = \"https://arr.example.org/fhir\"\n"),
            &[],
        ),
        (
            "terminology.base_url",
            String::from("[terminology]\nbase_url = \"https://tx.example.org/fhir/r4\"\n"),
            &[],
        ),
        (
            "terminology.retry",
            String::from("[terminology.retry]\nmax_backoff_ms = 1000\n"),
            &[],
        ),
        (
            "terminology.credentials",
            String::from("[terminology.credentials]\nuser = \"ferropix\"\n"),
            &[],
        ),
        (
            "terminology.tls",
            String::from("[terminology.tls]\ntrust_roots_file = \"/run/tx-ca.pem\"\n"),
            &[],
        ),
        (
            "reply_timeout_ms",
            String::from(
                "[[hl7v2.consumers]]\nname = \"east\"\naddress = \"consumer.example.org:2575\"\napplication = \"PIX\"\nfacility = \"EAST\"\nreply_timeout_ms = 2000\n",
            ),
            &[],
        ),
        (
            "server.request_timeout_ms",
            String::from("[server]\nrequest_timeout_ms = 30000\n"),
            &[],
        ),
        (
            "auth.ca_file",
            String::from("[auth]\nca_file = \"/run/ca.pem\"\n"),
            &[],
        ),
        (
            "clock_skew_seconds",
            format!("{issuer}clock_skew_seconds = 30\n"),
            &[],
        ),
        (
            "client_certificate_file",
            format!(
                "{issuer}\n[auth.issuer.idp.introspection.client]\nclient_certificate_file = \"/run/client.pem\"\n"
            ),
            &[],
        ),
        (
            "telemetry.otlp.trust_roots_file",
            String::new(),
            &[("telemetry.otlp.trust_roots_file", "/run/otlp-ca.pem")],
        ),
    ] {
        let error = load(&text, sets).expect_err("a key v0.0.24 renamed is unknown");
        assert!(matches!(error, Error::Load(_)), "{key}: {error:?}");
        let said = chain(&error);
        assert!(said.contains(key), "{key}: {said}");
    }
}

// NOTE: `ferrohealth-smart` 0.15 dropped the named refusal of each removed key one release
// after it removed them (FerroHEALTH/FerroSMART#388), so each fails as an unknown key.
#[test]
fn every_removed_auth_key_fails_at_boot_as_an_unknown_key() {
    let secrets = Secrets::new();
    for (key, line) in [
        (
            "audience",
            "audience = [\"https://pix.example.org/pix/fhir\"]",
        ),
        ("algorithms", "algorithms = [\"RS256\"]"),
        ("token_profile", "token_profile = \"rfc9068\""),
        ("clock_skew_seconds", "clock_skew_seconds = 30"),
        ("jwks_max_age_seconds", "jwks_max_age_seconds = 300"),
        (
            "jwks_refresh_interval_seconds",
            "jwks_refresh_interval_seconds = 30",
        ),
        ("jwks_file", "jwks_file = \"\""),
        ("timeout_ms", "timeout_ms = 5000"),
        ("role_claims", "role_claims = [\"roles\"]"),
        ("mode", "mode = \"jwt\""),
    ] {
        let text = FULL.replacen("[auth]\n", &format!("[auth]\n{line}\n"), 1);
        let error = resolve(&text, &secrets).expect_err("a section-level issuer key is removed");
        assert!(matches!(error, Error::Load(_)), "{key}: {error:?}");
        let said = chain(&error);
        assert!(said.contains(&format!("auth.{key}")), "{key}: {said}");
    }
}

#[test]
fn the_old_issuer_shapes_fail_at_boot_naming_their_key() {
    let secrets = Secrets::new();
    let issuer = "issuer = \"https://idp.example.org/realms/pix\"\n";
    let table = FULL
        .find("[auth.issuer.idp]\n")
        .zip(FULL.find("[[trust.issuer]]"))
        .and_then(|(from, to)| FULL.get(from..to))
        .expect("the full configuration has an issuer table");
    for (case, text, names) in [
        (
            "the flat issuer",
            FULL.replacen(table, "", 1)
                .replacen("[auth]\n", &format!("[auth]\n{issuer}"), 1),
            "auth.issuer",
        ),
        (
            "token_profile on an issuer",
            FULL.replacen(
                &format!("[auth.issuer.idp]\n{issuer}"),
                &format!("[auth.issuer.idp]\n{issuer}token_profile = \"jwt\"\n"),
                1,
            ),
            "token_profile",
        ),
        (
            "an issuer array",
            FULL.replacen("[auth.issuer.idp]\n", "[[auth.issuer]]\n", 1),
            "auth.issuer",
        ),
        (
            "a profile named as a string",
            FULL.replacen(
                &format!("[auth.issuer.idp]\n{issuer}"),
                &format!("[auth.issuer.idp]\n{issuer}profile = \"rfc9068\"\n"),
                1,
            )
            .replacen("[auth.issuer.idp.profile]\nmax_actor_chain = 1\n", "", 1),
            "profile",
        ),
        (
            "a profile key on the issuer table",
            FULL.replacen(
                &format!("[auth.issuer.idp]\n{issuer}"),
                &format!("[auth.issuer.idp]\n{issuer}token_types = [\"JWT\"]\n"),
                1,
            ),
            "token_types",
        ),
        (
            "a string scopeless subject",
            FULL.replacen(
                "[auth]\n",
                "[auth]\nscopeless_subjects = [\"https://idp.example.org/realms/pix#east-lab\"]\n",
                1,
            ),
            "auth.scopeless_subjects",
        ),
    ] {
        assert_ne!(FULL, text, "{case}");
        let error = resolve(&text, &secrets).expect_err("the old shape is refused");
        assert!(matches!(error, Error::Load(_)), "{case}: {error:?}");
        let said = chain(&error);
        assert!(said.contains(names), "{case}: {said}");
    }
}

#[test]
fn the_hl7v2_face_refuses_no_connections() {
    let secrets = Secrets::new();
    let text = FULL.replacen("max_connections = 32\n", "max_connections = 0\n", 1);
    assert_ne!(FULL, text);
    let error = resolve(&text, &secrets).expect_err("a listener takes a connection");
    assert!(
        matches!(&error, Error::Value { key, .. } if key == "hl7v2.max_connections"),
        "{error:?}"
    );
}

#[test]
fn the_hl7v2_face_needs_a_terminology_server() {
    let secrets = Secrets::new();
    let text = FULL.replacen("url = \"https://tx.example.org/fhir/r4\"\n", "", 1);
    assert_ne!(FULL, text);
    let error = resolve(&text, &secrets).expect_err("the face translates on the server");
    assert!(
        matches!(&error, Error::Value { key, .. } if key == "terminology.endpoint.url"),
        "{error:?}"
    );
}

#[test]
fn an_issuer_needs_no_kind_and_a_removed_kind_or_client_list_fails_at_boot() {
    let secrets = Secrets::new();
    resolve(FULL, &secrets).expect("an issuer table names only its issuer");
    let issuer = "issuer = \"https://idp.example.org/realms/pix\"\n";
    for (key, added) in [
        ("kind", "kind = \"persons\"\n"),
        ("preset", "preset = \"rfc9068\"\n"),
        (
            "profile_file",
            "profile_file = \"/etc/ferropix/idp.toml\"\n",
        ),
        (
            "scopeless_subjects",
            "scopeless_subjects = [\"east-lab\"]\n",
        ),
    ] {
        let text = FULL.replacen(
            &format!("[auth.issuer.idp]\n{issuer}"),
            &format!("[auth.issuer.idp]\n{issuer}{added}"),
            1,
        );
        assert_ne!(FULL, text, "{key}");
        let error = resolve(&text, &secrets).expect_err("the key is no longer read");
        assert!(matches!(error, Error::Load(_)), "{key}: {error:?}");
        assert!(chain(&error).contains(key), "{key}: {}", chain(&error));
    }
    for key in [
        "first_party_clients",
        "delegates",
        "audience_delegates",
        "issuer_client_is_person",
        "patient_context",
        "fhir_user_patient",
        "representation",
        "act_represents_patient",
        "guest",
    ] {
        let text = FULL.replacen(
            "[auth.issuer.idp.profile]\n",
            &format!("[auth.issuer.idp.profile]\n{key} = []\n"),
            1,
        );
        assert_ne!(FULL, text, "{key}");
        let error = resolve(&text, &secrets).expect_err("the profile key is no longer read");
        assert!(matches!(error, Error::Load(_)), "{key}: {error:?}");
        assert!(chain(&error).contains(key), "{key}: {}", chain(&error));
    }
    let text = format!("{FULL}\n[auth.idp]\n");
    let error = resolve(&text, &secrets).expect_err("the idp table is no longer read");
    assert!(chain(&error).contains("idp"), "{}", chain(&error));
}

#[test]
fn an_empty_configuration_names_the_first_missing_key() {
    let error = Config::from_sources(None, &BTreeMap::new())
        .expect("the defaults read")
        .resolve()
        .expect_err("the public base URL has no default");
    assert!(
        matches!(&error, Error::Missing { key } if key == "public_base_url"),
        "{error:?}"
    );
}

#[test]
fn the_quickstart_configuration_resolves_with_its_two_secret_files() {
    let secrets = Secrets::new();
    let quickstart = std::fs::read_to_string(
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("quickstart.toml"),
    )
    .expect("the quickstart file is read");
    let settings = resolve(&quickstart, &secrets).expect("the quickstart resolves");
    let systems: Vec<(&str, DomainKind, bool)> = settings
        .domains
        .iter()
        .map(|domain| (domain.system.as_str(), domain.kind, domain.sensitive))
        .collect();
    assert_eq!(
        vec![
            ("urn:oid:2.999.1.1", DomainKind::Local, true),
            (BSN_SYSTEMS[0], DomainKind::Authoritative, true),
            (PSEUDO_BSN_SYSTEM, DomainKind::Authoritative, true),
        ],
        systems,
        "the hospital, the BSN and the pseudonymised BSN, both sealed and authoritative"
    );
}

#[test]
fn a_journal_of_erasures_has_its_key_and_its_time_beside_it() {
    let secrets = Secrets::new();
    let environment = secrets.environment();
    let key = environment
        .get("FERROPIX__DB__DATA_KEY_FILE")
        .expect("a key file");
    let dir = tempfile::tempdir().expect("a directory");
    let (lines, numbers) = (dir.path().join("lines.key"), dir.path().join("numbers.key"));
    std::fs::write(&lines, "Hx4dHBsaGRgXFhUUExIREA8ODQwLCgkIBwYFBAMCAQA=\n").expect("a key");
    std::fs::write(&numbers, "AAECAwQFBgcICQoLDA0ODxAREhMUFRYXGBkaGxwdHh8=\n").expect("a key");
    let (lines, numbers) = (lines.display().to_string(), numbers.display().to_string());
    let whole = format!(
        "{FULL}\n[erasure]\njournal = \"/journal\"\nkey_file = \"{lines}\"\nnumber_key_file = \"{numbers}\"\nkeep_numbers = \"400d\"\n"
    );
    for (own, name) in [
        (&lines, "erasure.key_file"),
        (&numbers, "erasure.number_key_file"),
    ] {
        let refused = resolve(&whole.replacen(own, key, 1), &secrets)
            .expect_err("the key of the database is refused");
        assert!(refused.to_string().contains(name), "{refused}");
    }
    let one_key = whole.replacen(&numbers, &lines, 1);
    let refused = resolve(&one_key, &secrets).expect_err("one key for both is refused");
    assert!(
        refused.to_string().contains("erasure.number_key_file"),
        "{refused}"
    );
    let settings = resolve(&whole, &secrets).expect("the section resolves");
    let erasure = settings.erasure.expect("a journal of erasures");
    assert_eq!(std::time::Duration::from_hours(400 * 24), erasure.keep);
    let settings = resolve(FULL, &secrets).expect("the section may be left out");
    assert!(settings.erasure.is_none());
    let misspelt = whole.replacen("keep_numbers", "keep_number", 1);
    let refused = resolve(&misspelt, &secrets).expect_err("an unknown key is refused");
    assert!(refused.to_string().contains("keep_number"), "{refused}");
}
