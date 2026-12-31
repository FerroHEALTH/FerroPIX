// SPDX-FileCopyrightText: Cadasto B.V.
// SPDX-License-Identifier: BUSL-1.1

//! The FerroPIX server library: the run path the `ferropix` binary and its
//! integration tests share.
//!
//! [`cli`] parses the command line, [`config`] reads the file and the
//! environment into one [`config::settings::Settings`],
//! `ferrohealth-telemetry` installs the console, the export and the panic
//! hook, and [`http`] builds the routes under `{base}` and serves them until
//! the process is asked to stop. `main.rs` only hands in the arguments and
//! returns the exit code.

pub mod audit;
pub mod auth;
pub mod cli;
pub mod config;
pub mod feed;
pub mod fhir;
pub mod give_back;
pub mod hl7v2;
pub mod http;
pub mod matching;
pub mod mount;
pub mod operator;
pub mod outbox;
pub mod outcome;
pub mod pdqm;
pub mod problem;
pub mod serve;
pub mod store;
#[cfg(test)]
mod testing;
pub mod usage_report;
pub mod v2;
pub mod xcpd;

use std::fmt::Write as _;
use std::process::ExitCode;
use std::sync::Arc;

use ferrohealth_config::loader::Loaded;
use ferrohealth_server::cli::{Common, ConfigCommand};
use ferrohealth_server::healthcheck::Outcome;
use ferrohealth_server::run::{EXIT_CONFIG, Failure, Run, chain};
use ferrohealth_server::section::ServerSection;
use ferrohealth_server::telemetry::{Installed, TelemetryBuildError};
use ferrohealth_telemetry::section::TelemetrySection;
use ferrohealth_telemetry::telemetry::Service;

use crate::cli::{Cli, Command, DbCommand, ErasureCommand, MatchingCommand, PseudonymCommand};
use crate::config::Config;
use crate::config::section::pseudonym::unfed;
use crate::config::settings::Settings;
use crate::feed::erase::journal::{Journal, JournalError};
use crate::feed::erase::{replay, standing};

/// The scope of the meter the request log records
/// `http.server.request.duration` in.
pub const METER: &str = "ferropix_server";

/// The run path of the `ferropix` binary, which names it in every line it
/// writes.
pub const RUN: Run = Run::new("ferropix");

/// Runs the job `cli` names on the runtime of [`RUN`] and returns its exit
/// code.
///
/// # Errors
///
/// Returns the [`Failure`] of a configuration that does not resolve (with
/// [`EXIT_CONFIG`], or exit 1 for `healthcheck`) and of a job that fails.
pub async fn dispatch(cli: Cli) -> Result<ExitCode, Failure> {
    let loaded = Config::load(&cli.config).and_then(|loaded| {
        let mut settings = loaded.settings().resolve()?;
        settings.provenance = loaded.provenance().clone();
        Ok((loaded, settings))
    });
    let (loaded, settings) = loaded.map_err(|error| match &cli.command {
        Command::Common(common) => common.refused(error),
        Command::Db { .. }
        | Command::Matching { .. }
        | Command::Pseudonym { .. }
        | Command::Erasure { .. } => Failure::refused_configuration(error),
    })?;
    match cli.command {
        Command::Common(Common::Config {
            command: ConfigCommand::Check,
        }) => config_check(&loaded, &settings),
        Command::Common(Common::Healthcheck) => Ok(healthcheck(settings).await),
        Command::Common(Common::Serve) => Box::pin(serve(settings)).await,
        Command::Db { command } => db(settings, &command).await,
        Command::Erasure { command } => Box::pin(erasure(settings, command)).await,
        Command::Matching {
            command: MatchingCommand::Estimate,
        } => estimate(settings).await,
        Command::Matching {
            command: MatchingCommand::Unconfirmed,
        } => unconfirmed(settings).await,
        Command::Pseudonym {
            command:
                PseudonymCommand::Return {
                    file,
                    steward,
                    reason,
                    apply,
                },
        } => {
            let order = give_back::Order::new(&steward, &reason, apply)
                .and_then(|order| Ok((give_back::List::read(&file)?, order)))
                .map_err(Failure::from)?;
            Box::pin(pseudonym_return(settings, order)).await
        }
    }
}

/// Runs `matching estimate`: the `u` of every field enough records state,
/// printed as the `[matching.fields]` tables that would set it, each beside
/// the `m` the configuration holds.
#[expect(
    clippy::print_stdout,
    reason = "the job prints its tables on standard output"
)]
async fn estimate(settings: Settings) -> Result<ExitCode, Failure> {
    let estimates = over_store(&settings, "the estimate failed", store::estimate::estimate).await?;
    println!("{}", estimate_tables(&settings.matching, &estimates));
    Ok(ExitCode::SUCCESS)
}

/// Runs `matching unconfirmed`: the persons a shared number joined whose
/// records may be of two patients, one to a line with why, by id.
#[expect(
    clippy::print_stdout,
    reason = "the job prints its list on standard output"
)]
async fn unconfirmed(settings: Settings) -> Result<ExitCode, Failure> {
    let found = over_store(
        &settings,
        "the list failed",
        store::unconfirmed::unconfirmed,
    )
    .await?;
    println!("{}", unconfirmed_list(&found));
    Ok(ExitCode::SUCCESS)
}

/// Runs `pseudonym return`: one line for each of the list, by its place in it
/// and the person's id, and exit 1 when one was refused.
#[expect(
    clippy::print_stdout,
    reason = "the job prints what it did with each line on standard output"
)]
async fn pseudonym_return(
    settings: Settings,
    (list, order): (give_back::List, give_back::Order),
) -> Result<ExitCode, Failure> {
    let refused = over_store(&settings, "the return stopped", async |store| {
        let journal = settings.erasure.as_ref().map(Journal::open).transpose()?;
        standing::admitted(store, journal.as_ref()).await?;
        let store = serve::announcing(store.clone(), &settings, &store::outbox::Wake::default());
        give_back::run(
            &store,
            &settings.public_base_url,
            list,
            &order,
            &mut |line| println!("{line}"),
        )
        .await
    })
    .await?;
    Ok(if refused == 0 {
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    })
}

/// Runs an `erasure` job over the store as `serve` starts it, so that a restored one has
/// its migrations: one line for each answer, and exit 1 while something is owed.
#[expect(
    clippy::print_stdout,
    reason = "the job prints what it did with each line on standard output"
)]
async fn erasure(settings: Settings, command: ErasureCommand) -> Result<ExitCode, Failure> {
    let installed = telemetry(&settings.telemetry).map_err(Failure::refused_configuration)?;
    let mut say = |line: String| println!("{line}");
    let outcome = async {
        let journal = settings.erasure.as_ref().map(Journal::open).transpose()?;
        let store = store::Store::start(&settings.db, &settings.domains, store::Job::Serve).await?;
        let store = serve::announcing(store, &settings, &store::outbox::Wake::default());
        let base = &settings.public_base_url;
        let owed = match command {
            ErasureCommand::Replay {
                administrator,
                apply,
                again,
                leave,
                reason,
            } => {
                let (again, leave) = (again.into_iter().collect(), leave.into_iter().collect());
                let order =
                    replay::Order::new(&administrator, apply, again, leave, reason.as_deref())?;
                let journal = journal.ok_or(JournalError::NotNamed)?;
                replay::run(&store, &journal, base, &order, &mut say).await?
            }
            ErasureCommand::NewJournal {
                administrator,
                reason,
                apply,
            } => {
                let by = (administrator.as_str(), reason.as_str());
                standing::anew((&store, journal.as_ref()), base, by, apply, &mut say)
                    .await
                    .map_err(ErasureError::Anew)?;
                0
            }
        };
        store.close().await;
        Ok::<_, ErasureError>(owed)
    }
    .await;
    installed.shutdown();
    let owed =
        outcome.map_err(|error| Failure::from(error).with_context("the erasure job stopped"))?;
    Ok(if owed == 0 {
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    })
}

/// Why an `erasure` job stopped.
#[derive(Debug, thiserror::Error)]
enum ErasureError {
    /// The replay stopped.
    #[error(transparent)]
    Replay(#[from] replay::ReplayError),
    /// No new journal was begun.
    #[error(transparent)]
    Anew(standing::AnewError),
    /// The journal cannot be used.
    #[error(transparent)]
    Journal(#[from] JournalError),
    /// The store refused to start.
    #[error(transparent)]
    Store(#[from] store::StoreError),
}

/// Runs `job` over the store of `settings`, with its telemetry installed and
/// its key checked, and names a failure `failed`.
async fn over_store<T, E>(
    settings: &Settings,
    failed: &'static str,
    job: impl AsyncFnOnce(&store::Store) -> Result<T, E>,
) -> Result<T, Failure>
where
    E: From<store::StoreError> + std::error::Error + Send + Sync + 'static,
{
    let installed = telemetry(&settings.telemetry).map_err(Failure::refused_configuration)?;
    let outcome = async {
        let store = store::Store::connect(&settings.db).await?;
        store::key::verify(&store).await?;
        let done = job(&store).await;
        store.close().await;
        done
    }
    .await;
    installed.shutdown();
    outcome.map_err(|error| Failure::from(error).with_context(failed))
}

/// Writes `found` as tab-separated lines under a heading: the person, its
/// records, the merge a steward undoes, `-` when there is none, and why it is listed.
#[must_use]
pub fn unconfirmed_list(found: &[store::unconfirmed::Unconfirmed]) -> String {
    let mut lines = vec![String::from("person\trecords\tmerge\treasons")];
    lines.extend(found.iter().map(|person| {
        let merge = person
            .merge
            .map_or_else(|| String::from("-"), |merge| merge.to_string());
        let reasons: Vec<&str> = person
            .reasons
            .iter()
            .map(|reason| reason.as_str())
            .collect();
        format!(
            "{}\t{}\t{merge}\t{}",
            person.person,
            person.records,
            reasons.join(",")
        )
    }));
    lines.join("\n")
}

/// Installs the telemetry `section` asks for, described as the `ferropix`
/// service: its console, its span export over `[telemetry.otlp.tls]` and
/// the panic hook.
///
/// With `[telemetry.otlp]` the exporters speak gRPC, so this runs inside the
/// Tokio runtime that carries the export.
///
/// # Errors
/// Returns every [`TelemetryBuildError`] of `ferrohealth-server`'s
/// installer.
pub fn telemetry(section: &TelemetrySection) -> Result<Installed, TelemetryBuildError> {
    ferrohealth_server::telemetry::install(
        section,
        Service::new("ferropix", env!("CARGO_PKG_VERSION")),
    )
}

/// Writes `estimates` as `[matching.fields]` tables, each with the `m` of
/// `matching`; a field whose `u` reaches its `m` is named in a comment and
/// left out, since `[matching]` refuses it.
#[must_use]
pub fn estimate_tables(
    matching: &config::section::matching::Matching,
    estimates: &store::estimate::Estimates,
) -> String {
    let mut text = String::from("# Estimated by `ferropix matching estimate`.\n");
    for (field, (u, records)) in estimates {
        let m = matching
            .fields
            .get(field)
            .copied()
            .unwrap_or_else(|| matching::scorer::default_weights(*field))
            .m;
        if *u >= m {
            let _written = writeln!(
                text,
                "# {}: u {u:.6} from {records} records reaches m {m}; left out",
                field.key()
            );
            continue;
        }
        let _written = writeln!(
            text,
            "\n# from {records} records\n[matching.fields.{}]\nm = {m}\nu = {u:.6}",
            field.key()
        );
    }
    text
}

/// Runs `config check`: the settings resolved, every key printed with where
/// it came from and every secret masked, and nothing bound.
#[expect(
    clippy::print_stdout,
    reason = "the job's report goes to standard output"
)]
fn config_check(loaded: &Loaded<Config>, settings: &Settings) -> Result<ExitCode, Failure> {
    let code = ferrohealth_server::run::config_check(loaded)?;
    println!(
        "ferropix: the configuration is accepted ({} profile, {} seeded domain(s))",
        match settings.profile {
            config::Profile::Production => "production",
            config::Profile::Development => "development",
        },
        settings.domains.len()
    );
    if !settings.pseudonym_domains.is_empty() {
        println!(
            "ferropix: a [[pseudonym_domain]] of the file is stored once, when the store lacks it; a later change of it in the file does nothing: change the domain on its page in the console or with PATCH /operator/pseudonym-domains/{{id}}"
        );
    }
    if settings.pmir.enabled {
        for (client, namespace) in unfed(&settings.pseudonym_domains) {
            println!(
                "ferropix: warning: {client} may read the pseudonyms of {namespace} and is in no subscriber_client_ids: if it subscribes to the feed, it gets no pseudonyms there"
            );
        }
    }
    Ok(code)
}

/// Runs `healthcheck` and reports the outcome as one line.
#[expect(
    clippy::print_stdout,
    reason = "the job's one answer goes to standard output"
)]
async fn healthcheck(settings: Settings) -> ExitCode {
    let outcome = probe(&settings.server).await;
    println!("ferropix: {outcome}");
    if outcome.exit_code() == 0 {
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    }
}

/// How long `healthcheck` waits for the readiness answer, shorter than the
/// five seconds a container `HEALTHCHECK` commonly allows.
pub const HEALTHCHECK_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(3);

/// Asks the server `section` configures for `{base}/health/readiness`, over
/// the TLS `[server.tls]` configures, on the loopback when it listens on
/// every interface: the container's `HEALTHCHECK`.
pub async fn probe(section: &ServerSection) -> Outcome {
    use ferrohealth_server::healthcheck::{check, check_tls, target};

    let address = target(section.listen);
    let base = section.base_path.as_str();
    match &section.tls {
        None => check(address, base, HEALTHCHECK_TIMEOUT).await,
        Some(tls) => match ferrohealth_server::tls::HealthcheckTls::read_of(
            tls,
            ferrohealth_server::tls::TlsKeys::SERVER,
        ) {
            Ok(pinned) => check_tls(address, base, HEALTHCHECK_TIMEOUT, &pinned).await,
            Err(error) => Outcome::Failed(format!("the TLS files do not read: {error}")),
        },
    }
}

/// Runs `serve`: the subscriber installed, the listener bound, and the
/// routes served until `SIGTERM` or `SIGINT` and the bounded drain.
async fn serve(settings: Settings) -> Result<ExitCode, Failure> {
    let installed = telemetry(&settings.telemetry).map_err(Failure::refused_configuration)?;
    let code = match Box::pin(serve::serve_settings(
        settings,
        Arc::clone(installed.telemetry()),
    ))
    .await
    {
        Ok(()) => {
            tracing::info!("ferropix stopped");
            ExitCode::SUCCESS
        }
        Err(error) => {
            tracing::error!(error = %chain(&error), "cannot serve");
            ExitCode::FAILURE
        }
    };
    installed.shutdown();
    Ok(code)
}

/// Runs a `db` job: the subscriber installed, then the job against the
/// store, its outcome one line on standard output.
///
/// `db migrate` applies the pending migrations, checks the sealing key and
/// applies the domain seed; `db reseal` rewrites every identifier column
/// under the configured key, reading the old one from `--old-key-file`.
#[expect(
    clippy::print_stdout,
    reason = "a db job reports its one answer on standard output"
)]
async fn db(settings: Settings, command: &DbCommand) -> Result<ExitCode, Failure> {
    let old_key = match command {
        DbCommand::Migrate => None,
        DbCommand::Reseal { old_key_file } => {
            Some(read_old_key(old_key_file).map_err(|error| {
                Failure::from(error)
                    .with_context("the old key is refused")
                    .with_code(EXIT_CONFIG)
            })?)
        }
    };
    let installed = telemetry(&settings.telemetry).map_err(Failure::refused_configuration)?;
    let outcome = match old_key {
        None => {
            match store::Store::start(&settings.db, &settings.domains, store::Job::Migrate).await {
                Ok(store) => store::pseudonym::seed(&store, &settings.pseudonym_domains)
                    .await
                    .map(|_inserted| store),
                Err(error) => Err(error),
            }
            .map(|store| {
                (
                    store,
                    String::from("the migrations and the domain seed are applied"),
                )
            })
        }
        Some(old) => reseal(&settings, &old).await,
    };
    let answer = match outcome {
        Ok((store, line)) => {
            store.close().await;
            println!("ferropix: {line}");
            Ok(ExitCode::SUCCESS)
        }
        Err(error) => Err(Failure::from(error).with_context("the db job failed")),
    };
    installed.shutdown();
    answer
}

/// Reads the old sealing key of `db reseal` from `path`.
fn read_old_key(
    path: &std::path::Path,
) -> Result<config::section::db::SealingKey, config::error::Error> {
    let text = ferrohealth_secret::file::read_secret_file("old_key", path)?;
    config::section::db::SealingKey::from_base64(secrecy::ExposeSecret::expose_secret(&text))
        .map_err(
            |config::section::db::KeyFormatError| config::error::Error::Value {
                key: String::from("old_key_file"),
                rule: "the file holds the base64 of exactly 32 bytes",
            },
        )
}

/// Connects to the store and rewrites every identifier column from `old` to
/// the configured key.
async fn reseal(
    settings: &Settings,
    old: &config::section::db::SealingKey,
) -> Result<(store::Store, String), store::StoreError> {
    let old = store::seal::Sealer::new(old)?;
    let store = store::Store::connect(&settings.db).await?;
    let report = store::reseal::run(&store, &old, store::reseal::BATCH).await?;
    let line = format!(
        "{} record(s) resealed from key {} to key {}",
        report.records, report.from, report.to
    );
    Ok((store, line))
}
