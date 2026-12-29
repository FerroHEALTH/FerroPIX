// SPDX-FileCopyrightText: Cadasto B.V.
// SPDX-License-Identifier: BUSL-1.1

//! The command line: one binary, one subcommand per job.
//!
//! `serve` runs the server, `config check` reads and resolves the
//! configuration the way `serve` would and exits, `healthcheck` asks the
//! server beside it for its readiness, `db migrate` applies the pending
//! migrations and the domain seed, `db reseal` rotates the sealing key, and
//! `matching estimate` estimates each field's `u` from the store, and
//! `matching unconfirmed` lists the persons a number alone joined,
//! `pseudonym return` gives pseudonyms back after a restore, and
//! `erasure replay` and `erasure new-journal` work on the journal of erasures. No
//! specification governs the command line: our own design.

use std::path::PathBuf;

use clap::{Parser, Subcommand};
use ferrohealth_server::cli::{Common, ConfigArgs, ConfigCommand};

/// The `ferropix` command line.
#[derive(Debug, Parser, PartialEq, Eq)]
#[command(
    name = "ferropix",
    version,
    about = "The FerroPIX Master Patient Index over IHE PIXm, PDQm, PMIR, XCPD and the HL7 v2 PIX and PDQ transactions"
)]
pub struct Cli {
    /// `--config`, the file to read in place of the one `FERROPIX_CONFIG`
    /// names, and the `--set key=value` pairs applied last.
    #[command(flatten)]
    pub config: ConfigArgs,
    /// The job to run.
    #[command(subcommand)]
    pub command: Command,
}

/// What the binary does.
#[derive(Debug, Subcommand, PartialEq, Eq)]
pub enum Command {
    /// `serve`, `config check` and `healthcheck`, the jobs every FerroHEALTH
    /// binary shares.
    #[command(flatten)]
    Common(Common),
    /// Works on the database.
    Db {
        /// The job to run.
        #[command(subcommand)]
        command: DbCommand,
    },
    /// Works on the matching.
    Matching {
        /// The job to run.
        #[command(subcommand)]
        command: MatchingCommand,
    },
    /// Works on the pseudonyms.
    Pseudonym {
        /// The job to run.
        #[command(subcommand)]
        command: PseudonymCommand,
    },
    /// Works on the journal of erasures.
    Erasure {
        /// The job to run.
        #[command(subcommand)]
        command: ErasureCommand,
    },
}

/// The `erasure` jobs.
#[derive(Debug, Subcommand, PartialEq, Eq)]
pub enum ErasureCommand {
    /// Erases again what a restored store brought back, and only says what it
    /// would do unless `--apply` is given.
    Replay {
        /// The administrator who does it, for the audit trail.
        #[arg(long, value_name = "NAME")]
        administrator: String,
        /// Does it; without it nothing is written.
        #[arg(long)]
        apply: bool,
        /// Erases a line that is `by hand` because something was done since the
        /// restore; repeatable.
        #[arg(long = "do", value_name = "LINE")]
        again: Vec<u64>,
        /// Leaves the records of a line that is `by hand` in the store;
        /// repeatable, with `--reason`.
        #[arg(long, value_name = "LINE")]
        leave: Vec<u64>,
        /// Why the lines of `--leave` stay, for the audit trail.
        #[arg(long, value_name = "TEXT")]
        reason: Option<String>,
    },
    /// Has the store begin a new journal in the empty directory `[erasure]`
    /// names, or keep none when there is no such table, and only says what
    /// that means unless `--apply` is given.
    NewJournal {
        /// The administrator who decides it, for the audit trail.
        #[arg(long, value_name = "NAME")]
        administrator: String,
        /// Why, for the audit trail.
        #[arg(long, value_name = "TEXT")]
        reason: String,
        /// Does it; without it nothing is written.
        #[arg(long)]
        apply: bool,
    },
}

/// The `pseudonym` jobs.
#[derive(Debug, Subcommand, PartialEq, Eq)]
pub enum PseudonymCommand {
    /// Gives patients the pseudonyms back that a restored store no longer
    /// holds, and only says what it would do unless `--apply` is given.
    Return {
        /// The list: one JSON object to a line, with `namespace` and
        /// `pseudonym`, and `system` and `value` of the patient's identifier.
        #[arg(long, value_name = "PATH")]
        file: PathBuf,
        /// The steward who gives them back, for the audit trail.
        #[arg(long, value_name = "NAME")]
        steward: String,
        /// Why, for the audit trail.
        #[arg(long, value_name = "TEXT")]
        reason: String,
        /// Writes the changes; without it nothing is written.
        #[arg(long)]
        apply: bool,
    },
}

/// The `matching` jobs.
#[derive(Debug, Subcommand, PartialEq, Eq)]
pub enum MatchingCommand {
    /// Estimates each field's `u` from how often its values occur in the
    /// store, and prints them as `[matching.fields]` tables.
    Estimate,
    /// Prints the persons whose records a shared number joined while their
    /// names or birth dates do not agree, for a steward to look at.
    Unconfirmed,
}

/// The `db` jobs.
#[derive(Debug, Subcommand, PartialEq, Eq)]
pub enum DbCommand {
    /// Applies the pending migrations and the `[[domain]]` seed, and exits.
    Migrate,
    /// Rewrites every sealed identifier column under the key
    /// `[db] data_key_file` names, reading the old key from its own file.
    Reseal {
        /// The file holding the key the store is written under now.
        #[arg(long, value_name = "PATH")]
        old_key_file: PathBuf,
    },
}

impl Command {
    /// Returns the job as it is spelled on the command line.
    #[must_use]
    pub const fn spelling(&self) -> &'static str {
        match self {
            Self::Common(Common::Serve) => "serve",
            Self::Common(Common::Config {
                command: ConfigCommand::Check,
            }) => "config check",
            Self::Common(Common::Healthcheck) => "healthcheck",
            Self::Db {
                command: DbCommand::Migrate,
            } => "db migrate",
            Self::Db {
                command: DbCommand::Reseal { .. },
            } => "db reseal",
            Self::Matching {
                command: MatchingCommand::Estimate,
            } => "matching estimate",
            Self::Matching {
                command: MatchingCommand::Unconfirmed,
            } => "matching unconfirmed",
            Self::Pseudonym {
                command: PseudonymCommand::Return { .. },
            } => "pseudonym return",
            Self::Erasure {
                command: ErasureCommand::Replay { .. },
            } => "erasure replay",
            Self::Erasure {
                command: ErasureCommand::NewJournal { .. },
            } => "erasure new-journal",
        }
    }
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use clap::{CommandFactory, Parser};

    use ferrohealth_server::cli::{Common, ConfigCommand};

    use super::{Cli, Command, DbCommand, ErasureCommand, MatchingCommand, PseudonymCommand};

    #[test]
    fn the_command_line_is_well_formed() {
        Cli::command().debug_assert();
    }

    #[test]
    fn every_job_parses_with_and_without_a_configuration_file() {
        for (args, command) in [
            (vec!["ferropix", "serve"], Command::Common(Common::Serve)),
            (
                vec!["ferropix", "config", "check"],
                Command::Common(Common::Config {
                    command: ConfigCommand::Check,
                }),
            ),
            (
                vec!["ferropix", "healthcheck"],
                Command::Common(Common::Healthcheck),
            ),
            (
                vec!["ferropix", "db", "migrate"],
                Command::Db {
                    command: DbCommand::Migrate,
                },
            ),
            (
                vec!["ferropix", "matching", "estimate"],
                Command::Matching {
                    command: MatchingCommand::Estimate,
                },
            ),
            (
                vec!["ferropix", "matching", "unconfirmed"],
                Command::Matching {
                    command: MatchingCommand::Unconfirmed,
                },
            ),
        ] {
            let parsed = Cli::try_parse_from(&args).expect("the job parses");
            assert_eq!(command, parsed.command, "{args:?}");
            assert_eq!(None, parsed.config.config, "{args:?}");
        }
        let parsed = Cli::try_parse_from(["ferropix", "serve", "--config", "/etc/ferropix.toml"])
            .expect("--config parses after the job");
        assert_eq!(
            Some(PathBuf::from("/etc/ferropix.toml")),
            parsed.config.config
        );
    }

    #[test]
    fn a_job_is_required_and_an_unknown_one_is_refused() {
        for args in [
            vec!["ferropix"],
            vec!["ferropix", "run"],
            vec!["ferropix", "db"],
            vec!["ferropix", "config"],
            vec!["ferropix", "matching"],
            vec!["ferropix", "pseudonym"],
            vec!["ferropix", "pseudonym", "return", "--file", "list"],
            vec!["ferropix", "erasure"],
            vec!["ferropix", "erasure", "replay"],
            vec!["ferropix", "erasure", "new-journal", "--administrator", "a"],
        ] {
            assert!(Cli::try_parse_from(&args).is_err(), "{args:?}");
        }
    }

    #[test]
    fn db_reseal_takes_the_old_key_file() {
        let parsed =
            Cli::try_parse_from(["ferropix", "db", "reseal", "--old-key-file", "/run/old"])
                .expect("db reseal parses");
        assert_eq!(
            Command::Db {
                command: DbCommand::Reseal {
                    old_key_file: PathBuf::from("/run/old")
                }
            },
            parsed.command
        );
        assert_eq!("db reseal", parsed.command.spelling());
        assert!(
            Cli::try_parse_from(["ferropix", "db", "reseal"]).is_err(),
            "the old key file is required"
        );
    }

    #[test]
    fn pseudonym_return_writes_only_when_it_is_told_to() {
        let args = [
            "ferropix",
            "pseudonym",
            "return",
            "--file",
            "list.jsonl",
            "--steward",
            "synthetic-steward",
            "--reason",
            "restored",
        ];
        for (extra, applied) in [(None, false), (Some("--apply"), true)] {
            let parsed = Cli::try_parse_from(args.into_iter().chain(extra)).expect("it parses");
            assert_eq!("pseudonym return", parsed.command.spelling());
            assert_eq!(
                Command::Pseudonym {
                    command: PseudonymCommand::Return {
                        file: PathBuf::from("list.jsonl"),
                        steward: String::from("synthetic-steward"),
                        reason: String::from("restored"),
                        apply: applied,
                    }
                },
                parsed.command
            );
        }
    }

    #[test]
    fn erasure_replay_takes_an_answer_for_each_line() {
        let args =
            "ferropix erasure replay --administrator a --do 3 --leave 4 --leave 6 --reason claim";
        let parsed = Cli::try_parse_from(args.split(' ')).expect("it parses");
        assert_eq!("erasure replay", parsed.command.spelling());
        assert_eq!(
            Command::Erasure {
                command: ErasureCommand::Replay {
                    administrator: String::from("a"),
                    apply: false,
                    again: vec![3],
                    leave: vec![4, 6],
                    reason: Some(String::from("claim")),
                }
            },
            parsed.command
        );
    }

    #[test]
    fn db_migrate_is_spelled_as_on_the_command_line() {
        assert_eq!(
            "db migrate",
            Command::Db {
                command: DbCommand::Migrate
            }
            .spelling()
        );
    }
}
