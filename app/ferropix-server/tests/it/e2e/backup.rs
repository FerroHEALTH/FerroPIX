// SPDX-FileCopyrightText: Cadasto B.V.
// SPDX-License-Identifier: BUSL-1.1

//! The commands of the book's page "Back up and restore", over the
//! PostgreSQL release the lane runs (#1281).
//!
//! Behind `FERROPIX_E2E`: a store is backed up with the page's own command,
//! its database is dropped, the page's commands restore it into a new and
//! empty one, and FerroPIX starts on it as the role `serve` runs as and
//! finds the patient by number and by name, with the pseudonym they had. The
//! command older releases told operators to use does not restore by itself,
//! and does once the two extensions exist. No specification governs a
//! backup: our own design.
//!
//! Every name, date and identifier is synthetic.

use clap::Parser;
use ferropix_server::cli::{Cli, Command, ErasureCommand, PseudonymCommand};
use ferropix_server::config::section::db::SealingKey;
use ferropix_server::config::section::pseudonym::{Clients, PseudonymSeed};
use ferropix_server::store::{Job, Store, pseudonym};
use ferropix_testkit::book;
use ferropix_testkit::containers::{Postgres, e2e_enabled, postgres};
use ferropix_testkit::synthetic::HOSPITAL_DOMAIN;
use http::{Method, StatusCode};
use sqlx::PgPool;

use super::decisions::{fed, patient};
use super::pixm::{Harness, carrying, synthetic_seeds};
use super::pseudonyms::{EHR, NAMESPACE, ask, pseudonyms};
use super::{BSN_SYSTEM, admin, bsn, fresh_key, server_role, settings};

/// The commands of the page, in its order.
pub(super) struct Page {
    pub whole: String,
    pub shared: String,
    pub create: String,
    pub restore: String,
    pub give_back: String,
    pub replay: String,
    pub anew: String,
    pub older: String,
}

/// Reads the page's eight `sh` blocks.
pub(super) fn page() -> Page {
    let mut blocks = book::blocks("sh")
        .expect("the book is read")
        .into_iter()
        .filter(|block| block.page.ends_with("operate/backup.md"))
        .map(|block| block.body);
    let mut next = || blocks.next().expect("the page has eight commands");
    let page = Page {
        whole: next(),
        shared: next(),
        create: next(),
        restore: next(),
        replay: next(),
        anew: next(),
        give_back: next(),
        older: next(),
    };
    assert_eq!(None, blocks.next(), "a new command needs a case");
    page
}

#[test]
fn the_book_s_command_that_gives_pseudonyms_back_only_checks() {
    let Command::Pseudonym {
        command: PseudonymCommand::Return { apply, .. },
    } = parsed(&page().give_back)
    else {
        panic!("the page names the return");
    };
    assert!(!apply, "the page checks before it writes");
}

#[test]
fn the_book_s_commands_on_the_journal_of_erasures_only_look() {
    let page = page();
    for command in [&page.replay, &page.anew] {
        let Command::Erasure { command } = parsed(command) else {
            panic!("the page names an erasure job");
        };
        let (ErasureCommand::Replay { apply, .. } | ErasureCommand::NewJournal { apply, .. }) =
            command;
        assert!(!apply, "the page looks before it writes");
    }
}

/// The job a command of the page names.
fn parsed(command: &str) -> Command {
    let command = command.replace("\\\n", " ");
    let mut words = Vec::new();
    for (place, part) in command.trim().split('\'').enumerate() {
        if place % 2 == 0 {
            words.extend(part.split_whitespace().map(str::to_owned));
        } else {
            words.push(part.to_owned());
        }
    }
    Cli::try_parse_from(words)
        .expect("the command line reads")
        .command
}

/// The value of the patient at the hospital.
pub(super) const NUMBER: &str = "H-1281";

/// A store with one patient in it, and what a restore has to bring back.
pub(super) struct Kept {
    pub harness: Harness,
    pub key: SealingKey,
    pub url: String,
    pseudonym: Vec<String>,
}

/// Starts FerroPIX over the database at `url` as `serve` does.
async fn serving(postgres: Postgres, url: &str, key: &SealingKey) -> Harness {
    let store = Store::start(&settings(url, key, true), &synthetic_seeds(), Job::Serve)
        .await
        .expect("serve starts on the store");
    let seeds = synthetic_seeds();
    Box::pin(Harness::serving(
        (postgres, None),
        (store, false),
        seeds,
        |_settings| {},
    ))
    .await
}

impl Kept {
    /// Starts FerroPIX as the role the quickstart makes, and feeds it one
    /// patient with a sealed number and a pseudonym.
    pub(super) async fn start() -> Self {
        let postgres = postgres().await.expect("PostgreSQL starts");
        let url = server_role(&postgres).await;
        let pool = admin(&postgres).await;
        sqlx::query("GRANT CREATE ON DATABASE ferropix TO ferropix")
            .execute(&pool)
            .await
            .expect("the role may create the schema");
        pool.close().await;
        let key = fresh_key();
        let harness = serving(postgres, &url, &key).await;
        let clients = Clients {
            consumers: vec![EHR.to_owned()],
            readers: Vec::new(),
        };
        let domain = PseudonymSeed {
            namespace: NAMESPACE.to_owned(),
            name: String::from("Clinical domain"),
            clients,
            subscribers: Vec::new(),
        };
        pseudonym::seed(&harness.store, &[domain])
            .await
            .expect("the domain is seeded");
        let body = patient(HOSPITAL_DOMAIN, NUMBER, "Wolderínk", "Sanne", "1966-08-17");
        let body = carrying(&body, BSN_SYSTEM, bsn(0).expose());
        fed(&harness, HOSPITAL_DOMAIN, NUMBER, &body).await;
        let pseudonym = pseudonyms(&ask(&harness, EHR, NUMBER, &[NAMESPACE]).await);
        assert_eq!(1, pseudonym.len(), "the patient has a pseudonym");
        let kept = Self {
            harness,
            key,
            url,
            pseudonym,
        };
        kept.finds_the_patient().await;
        kept
    }

    /// Runs `script` where the client programs are, and returns whether it
    /// succeeded with what it said.
    pub(super) async fn run(&self, script: &str) -> (bool, String) {
        let (code, said) = shell(self.harness.postgres(), script).await;
        (code == Some(0), said)
    }

    /// Stops FerroPIX, drops its database and makes the empty one of the
    /// page.
    pub(super) async fn thrown_away(self, create: &str) -> Lost {
        let postgres = self.harness.stopped().await;
        let pool = PgPool::connect(&postgres.url().replacen("/ferropix?", "/postgres?", 1))
            .await
            .expect("the superuser connects");
        sqlx::query("DROP DATABASE ferropix WITH (FORCE)")
            .execute(&pool)
            .await
            .expect("the database is dropped");
        pool.close().await;
        let (code, said) = shell(&postgres, create).await;
        assert_eq!(Some(0), code, "the page's empty database: {said}");
        Lost {
            postgres,
            key: self.key,
            url: self.url,
            pseudonym: self.pseudonym,
        }
    }

    /// Asserts that the patient is found by their sealed number and by name,
    /// and keeps their pseudonym.
    async fn finds_the_patient(&self) {
        let found = self
            .harness
            .pix_get(BSN_SYSTEM, bsn(0).expose(), &[HOSPITAL_DOMAIN])
            .await;
        assert_eq!(StatusCode::OK, found.status, "{}", found.body);
        assert!(
            found
                .identifiers()
                .contains(&format!("{HOSPITAL_DOMAIN}|{NUMBER}")),
            "the patient is found by number: {}",
            found.body
        );
        let named = self
            .harness
            .send(
                Method::GET,
                "/fhir/Patient?family=wolderink",
                Some(&self.harness.consumer()),
                &[],
                None,
            )
            .await;
        assert_eq!(StatusCode::OK, named.status, "{}", named.body);
        assert!(
            named.body.contains("Wolderínk"),
            "the search folds accents with the extension: {}",
            named.body
        );
        let answer = ask(&self.harness, EHR, NUMBER, &[NAMESPACE]).await;
        assert_eq!(self.pseudonym, pseudonyms(&answer), "the pseudonym stays");
    }
}

/// A store whose database was dropped, an empty one in its place.
pub(super) struct Lost {
    pub postgres: Postgres,
    pub key: SealingKey,
    pub url: String,
    pseudonym: Vec<String>,
}

impl Lost {
    /// Runs `script` and holds that it succeeds, then starts FerroPIX on what
    /// it restored and finds the patient.
    async fn restored(self, script: &str) {
        let (code, said) = shell(&self.postgres, script).await;
        assert_eq!(Some(0), code, "the restore: {said}");
        let kept = Kept {
            harness: serving(self.postgres, &self.url, &self.key).await,
            key: self.key,
            url: self.url,
            pseudonym: self.pseudonym,
        };
        kept.finds_the_patient().await;
    }
}

/// Runs `script` in the container of `postgres` with the page's two URLs.
pub(super) async fn shell(postgres: &Postgres, script: &str) -> (Option<i64>, String) {
    let env = [
        (
            "DB_URL",
            "postgres://ferropix:ferropix@127.0.0.1:5432/ferropix",
        ),
        (
            "ADMIN_URL",
            "postgres://pix_super:pix_super@127.0.0.1:5432/postgres",
        ),
    ];
    postgres
        .shell(script, &env)
        .await
        .expect("the command runs")
}

#[tokio::test]
async fn the_book_s_backup_restores_into_an_empty_database() {
    if !e2e_enabled() {
        return;
    }
    let page = page();
    let kept = Kept::start().await;
    let (dumped, said) = kept.run(&page.whole).await;
    assert!(dumped, "the backup: {said}");
    kept.thrown_away(&page.create)
        .await
        .restored(&page.restore)
        .await;
}

#[tokio::test]
async fn a_backup_of_the_schema_and_its_extensions_restores_too() {
    if !e2e_enabled() {
        return;
    }
    let page = page();
    let kept = Kept::start().await;
    let pool = admin(kept.harness.postgres()).await;
    sqlx::raw_sql("CREATE SCHEMA other; CREATE TABLE other.private (id integer)")
        .execute(&pool)
        .await
        .expect("another application shares the database");
    pool.close().await;
    let (whole, _said) = kept.run(&page.whole).await;
    assert!(!whole, "the role cannot read another application's table");
    let (dumped, said) = kept.run(&page.shared).await;
    assert!(dumped, "the backup: {said}");
    kept.thrown_away(&page.create)
        .await
        .restored(&page.restore)
        .await;
}

#[tokio::test]
async fn an_older_backup_restores_once_its_two_extensions_exist() {
    if !e2e_enabled() {
        return;
    }
    let page = page();
    let kept = Kept::start().await;
    let (dumped, said) = kept
        .run(r#"pg_dump --schema=pix "$DB_URL" > ferropix.sql"#)
        .await;
    assert!(dumped, "the backup of an older release: {said}");
    let lost = kept.thrown_away(&page.create).await;
    let (code, said) = shell(
        &lost.postgres,
        r#"psql "$DB_URL" -v ON_ERROR_STOP=1 --quiet --single-transaction < ferropix.sql"#,
    )
    .await;
    assert!(
        code != Some(0) && (said.contains("unaccent") || said.contains("gist")),
        "without the extensions it does not restore: {code:?} {said}"
    );
    lost.restored(&page.older).await;
}
