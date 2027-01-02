// SPDX-FileCopyrightText: Cadasto B.V.
// SPDX-License-Identifier: BUSL-1.1

//! The store against PostgreSQL 19, behind `FERROPIX_E2E`.
//!
//! Each case starts its own container with the testkit, connects as a role
//! made for it that owns nothing but what it creates, and returns at once
//! when the gate is unset. Every identifier and name is synthetic, and every
//! key is generated when the case runs.

mod apart;
mod audit_outbox;
mod autolink;
mod backup;
mod birthday;
mod blocking;
mod book_tutorial;
mod budget;
mod cli;
mod corrected_number;
mod corrected_pseudonym;
mod death_kept;
mod death_returned;
mod death_stays;
mod decisions;
mod ended;
mod erase;
mod evidence;
mod fed_message;
mod feed;
mod feed_auth;
mod feed_sender;
pub(crate) mod feeds;
mod former_pseudonym;
mod gate;
mod gender;
mod given_back;
mod handed_on;
mod hl7v2;
mod identifier_conflicts;
mod indicator;
mod labels;
mod leak;
mod lists;
mod local_number;
mod match_identifiers;
mod merges;
mod mistyped_number;
mod mixed_before;
mod new_year;
mod notify;
mod number_ahead;
mod number_holder;
mod number_kept;
mod number_lifted;
mod number_order;
mod number_past;
mod numbers_at_upgrade;
mod one_number;
mod operator;
mod operator_writes;
mod outbox;
mod own_number;
mod pairs_close;
mod pdqm_match;
mod pdqm_search;
mod periods;
mod person_page;
mod pixm;
mod placed;
mod pseudo_bsn;
mod pseudonym_source;
mod pseudonyms;
mod questions;
mod quickstart;
mod refusal_codes;
mod registry;
mod related;
mod renamed_twin;
mod renamed_twin_asked;
mod renamed_twin_gone;
mod renamed_twin_shown;
mod reseal;
mod returned;
mod rewritten;
mod said_little;
mod schema;
mod sealing;
mod settled;
mod several_records;
mod shared_number;
mod silent;
mod stand_in_kept;
mod subscriber_told;
mod subscription_owner;
mod subscriptions;
pub(crate) mod supplier;
mod survival;
mod taken_out;
mod third_record;
mod told;
mod twins;
mod two_numbers;
mod undone;
mod unnamed_twin_gone;
mod unread;
mod waiting_death;
mod waiting_kept;
mod waiting_number;
mod waiting_pairs;
mod waiting_person;
mod whose_asked;
mod whose_number;
mod whose_waits;
mod wire;
mod xcpd;
mod xcpd_examples;
mod xcpd_mtls;

use ferropix_operator_api::patient::IdentifierType;

use base64::Engine as _;
use ferrohealth_secret::secret_url::SecretUrl;
use ferropix_server::config::section::db::DbSettings;
use ferropix_server::config::section::db::SealingKey;
use ferropix_server::config::section::domain::{DomainKind, DomainSeed};
use ferropix_server::matching::subject::Subject;
use ferropix_server::store::Store;
use ferropix_server::store::record::{self, Blocks, Channel, Demographics, Domain, RecordId};
use ferropix_server::store::seal::IdentifierValue;
use ferropix_testkit::containers::Postgres;
use ferropix_testkit::synthetic::{FAMILY_NAMES, GIVEN_NAMES, HOSPITAL_DOMAIN};
use sqlx::PgPool;

/// The BSN naming system, which the Dutch Generic Functions name (the
/// Identification page).
pub(crate) const BSN_SYSTEM: &str = "http://fhir.nl/fhir/NamingSystem/bsn";

/// The login role each case connects as: no superuser, `CREATE` on the
/// database and nothing else.
pub(crate) const APP_ROLE: &str = "pix_app";

/// The records the audit outbox of `audit` holds, oldest first: the writes'.
pub(crate) async fn outbox_records(audit: &ferropix_server::audit::Audit) -> Vec<Vec<u8>> {
    use ihe_atna::atna::forwarder::Outbox as _;
    use secrecy::ExposeSecret as _;
    let Some(outbox) = audit.outbox() else {
        return Vec::new();
    };
    outbox
        .oldest_batch(usize::MAX)
        .await
        .expect("the audit outbox reads")
        .into_iter()
        .map(|stored| stored.message.expose_secret().to_vec())
        .collect()
}

/// Asserts that every record's head block row holds what it copies: the
/// head version, the flags, the open link's person and the head's
/// identifiers (#1021); `after` names the write it follows.
pub(crate) async fn assert_blocks_mirror(pool: &PgPool, after: &str) {
    let stale: Vec<uuid::Uuid> = sqlx::query_scalar(ferropix_server::store::blocking::STALE_BLOCKS)
        .fetch_all(pool)
        .await
        .expect("the block rows read");
    assert!(
        stale.is_empty(),
        "after {after}, {} records' block rows disagree with the record, its link or its head",
        stale.len()
    );
}

/// Returns the one sealing key of every budget run, so with
/// [`fix_domain_ids`] every identifier's HMAC, and with it the index leaf
/// it lands on, is the same in every run (#1021).
pub(crate) fn fixed_key() -> SealingKey {
    SealingKey::from_base64(&base64::engine::general_purpose::STANDARD.encode([7_u8; 32]))
        .expect("a fixed key reads")
}

/// Gives each domain of `seeds` a fixed id, in seed order, before the store
/// holds anything that references one: an identifier's HMAC covers its
/// domain's id, which `uuidv7()` draws at random, so the fixed key alone
/// left the HMAC leaves moving from run to run (#1081).
pub(crate) async fn fix_domain_ids(postgres: &Postgres, seeds: &[DomainSeed]) {
    let admin = admin(postgres).await;
    for (index, seed) in (1_u64..).zip(seeds) {
        let id = uuid::Uuid::from_u64_pair(0x0190_0000_0000_7000, 0x8000_0000_0000_0000 | index);
        let fixed = sqlx::query("UPDATE pix.identifier_domain SET id = $1 WHERE system = $2")
            .bind(id)
            .bind(&seed.system)
            .execute(&admin)
            .await
            .expect("the domain's id is fixed")
            .rows_affected();
        assert_eq!(fixed, 1, "the seeded domain {} has one row", seed.system);
    }
    admin.close().await;
}

/// Returns a sealing key generated for this run.
pub(crate) fn fresh_key() -> SealingKey {
    let mut bytes = [0_u8; 32];
    aws_lc_rs::rand::fill(&mut bytes).expect("random bytes");
    SealingKey::from_base64(&base64::engine::general_purpose::STANDARD.encode(bytes))
        .expect("a generated key reads")
}

/// Returns a superuser pool on the container.
pub(crate) async fn admin(postgres: &Postgres) -> PgPool {
    PgPool::connect(postgres.url())
        .await
        .expect("the superuser connects")
}

/// Creates [`APP_ROLE`] with `CREATE` on the database and returns its URL.
pub(crate) async fn app_role(postgres: &Postgres) -> String {
    let admin = admin(postgres).await;
    sqlx::query("CREATE ROLE pix_app LOGIN PASSWORD 'pix_app'")
        .execute(&admin)
        .await
        .expect("the role is created");
    sqlx::query("GRANT CREATE ON DATABASE ferropix TO pix_app")
        .execute(&admin)
        .await
        .expect("the role may create a schema");
    admin.close().await;
    postgres.url().replacen(
        "pix_super:pix_super@",
        &format!("{APP_ROLE}:{APP_ROLE}@"),
        1,
    )
}

/// The role the store's grants name: the server's own, which neither owns
/// nor creates anything.
pub(crate) const SERVER_ROLE: &str = "ferropix";

/// Creates [`SERVER_ROLE`] as a login role and returns its URL. Call it
/// before the migrations run, so the grants find it.
pub(crate) async fn server_role(postgres: &Postgres) -> String {
    let admin = admin(postgres).await;
    sqlx::query("CREATE ROLE ferropix LOGIN PASSWORD 'ferropix'")
        .execute(&admin)
        .await
        .expect("the server's role is created");
    admin.close().await;
    postgres.url().replacen(
        "pix_super:pix_super@",
        &format!("{SERVER_ROLE}:{SERVER_ROLE}@"),
        1,
    )
}

/// Returns the `[db]` settings for `url` under `key`.
pub(crate) fn settings(url: &str, key: &SealingKey, migrate: bool) -> DbSettings {
    DbSettings {
        url: SecretUrl::new(url),
        pool_size: 4,
        migrate,
        data_key: key.clone(),
        unverified: None,
    }
}

/// The domains every case seeds: the BSN, sealed, and the synthetic
/// hospital's numbers, plain.
pub(crate) fn seeds() -> Vec<DomainSeed> {
    vec![
        DomainSeed {
            system: BSN_SYSTEM.to_owned(),
            name: String::from("BSN"),
            kind: DomainKind::Authoritative,
            identifier_type: IdentifierType::Ni,
            source_client_id: String::from("synthetic-source"),
            sensitive: true,
            time_zone: None,
        },
        DomainSeed {
            system: HOSPITAL_DOMAIN.to_owned(),
            name: String::from("Synthetic hospital"),
            kind: DomainKind::Local,
            identifier_type: IdentifierType::Pi,
            source_client_id: String::from("synthetic-source"),
            sensitive: false,
            time_zone: None,
        },
    ]
}

/// Returns the stored domain `system` names.
pub(crate) async fn domain(store: &Store, system: &str) -> Domain {
    record::domain(store.pool(), system)
        .await
        .expect("the domain reads")
        .expect("the domain is seeded")
}

/// Returns the synthetic BSN at `index` as an identifier value.
pub(crate) fn bsn(index: usize) -> IdentifierValue {
    IdentifierValue::new(
        ferropix_testkit::synthetic::bsn(index)
            .expect("a synthetic BSN")
            .digits(),
    )
    .expect("nine digits")
}

/// Returns demographics carrying the synthetic name at `index`.
pub(crate) fn demographics(index: usize) -> Demographics {
    let family = FAMILY_NAMES[index % FAMILY_NAMES.len()];
    let given = GIVEN_NAMES[index % GIVEN_NAMES.len()];
    Demographics::from_json(format!(
        r#"{{"name":[{{"family":"{family}","given":["{given}"]}}],"birthDate":"1970-01-01"}}"#
    ))
    .expect("the demographics are JSON")
}

/// The head keys and scoring features the demographics `demographics` give.
pub(crate) fn blocks(demographics: &Demographics) -> Blocks {
    let patient = ferropix_server::store::demographics::patient(demographics.expose())
        .expect("the demographics are a Patient");
    Blocks::of(&Subject::from_patient(
        &patient,
        std::collections::BTreeSet::new(),
    ))
    .expect("the features are written")
}

/// Creates a record of `value` in `domain`, committed.
pub(crate) async fn create(
    store: &Store,
    domain: &Domain,
    value: &IdentifierValue,
    index: usize,
) -> RecordId {
    let mut transaction = store.pool().begin().await.expect("a transaction");
    let id = record::create(
        &mut transaction,
        store.sealer(),
        domain,
        value,
        &demographics(index),
        &blocks(&demographics(index)),
        Channel::Fhir,
        Some("e2e"),
    )
    .await
    .expect("the record is created");
    transaction.commit().await.expect("the record commits");
    id
}
