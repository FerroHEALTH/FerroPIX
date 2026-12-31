// SPDX-FileCopyrightText: Cadasto B.V.
// SPDX-License-Identifier: BUSL-1.1

//! The packing of the evidence the store held as JSON into the layout of
//! `store::evidence` (#752), behind `FERROPIX_E2E`: over a store set back
//! to where 0044 left it, a server that does not migrate refuses to start,
//! the candidates' JSON column and the links' JSON bytes are packed a batch
//! at a time and read back as the evidence they held, and the rest of the
//! set then drops the JSON.
//!
//! Every name, date and identifier is synthetic.

use ferropix_server::matching::scorer::Evidence;
use ferropix_server::store::{StoreError, evidence, schema};
use ferropix_testkit::containers::e2e_enabled;
use ferropix_testkit::synthetic::{HOSPITAL_DOMAIN, LABORATORY_DOMAIN, PRACTICE_DOMAIN};
use fhir_types::codec::Value as Document;
use sqlx::PgPool;
use uuid::Uuid;

use super::admin;
use super::decisions::{fed, patient};
use super::pixm::{Harness, synthetic_seeds};

/// Each row of `statement` with its packed evidence read back.
async fn evidence_of(pool: &PgPool, statement: &str) -> Vec<(Uuid, Evidence)> {
    let rows: Vec<(Uuid, Vec<u8>)> = sqlx::query_as(sqlx::AssertSqlSafe(statement.to_owned()))
        .fetch_all(pool)
        .await
        .expect("the rows read");
    rows.into_iter()
        .map(|(id, stored)| (id, evidence::unpack(&stored).expect("the evidence reads")))
        .collect()
}

/// Feeds two records the scorer links and two near records it holds as
/// candidates against them.
async fn feed(harness: &Harness) {
    for (system, value) in [(HOSPITAL_DOMAIN, "H-1"), (LABORATORY_DOMAIN, "L-1")] {
        fed(
            harness,
            system,
            value,
            &patient(system, value, "Wolderink", "Sanne", "1966-08-17"),
        )
        .await;
    }
    // Another given name and no address: about 12.6 bits, probable, a candidate.
    for (value, given) in [("P-1", "Bram"), ("P-2", "Cato")] {
        let near: Document = serde_json::from_str(&format!(
            r#"{{"resourceType":"Patient","identifier":[{{"system":"{PRACTICE_DOMAIN}","value":"{value}"}}],"name":[{{"family":"Wolderink","given":["{given}"]}}],"gender":"female","birthDate":"1966-08-17"}}"#
        ))
        .expect("a patient");
        fed(harness, PRACTICE_DOMAIN, value, &near).await;
    }
}

/// The record trigger function as 0032 made it, before 0063 had it touch
/// each person it serves.
const SERVE_RECORDS_CHANGED: &str = r"CREATE OR REPLACE FUNCTION pix.serve_records_changed() RETURNS trigger
    LANGUAGE plpgsql
    SET search_path = pg_catalog
AS $$
DECLARE
    persons uuid[];
BEGIN
    SELECT ARRAY(
        SELECT DISTINCT l.person_id
        FROM after_change n
        JOIN before_change o ON o.id = n.id
        JOIN pix.link l ON l.record_id = n.id AND upper_inf(l.valid)
        LEFT JOIN pix.person_served s ON s.person_id = l.person_id
        LEFT JOIN pix.source_record_version ov
            ON ov.record_id = o.id AND ov.version = o.head_version
        LEFT JOIN pix.source_record_version nv
            ON nv.record_id = n.id AND nv.version = n.head_version
        WHERE (o.head_version, o.active, o.removed_at)
              IS DISTINCT FROM (n.head_version, n.active, n.removed_at)
          AND NOT coalesce(
              s.record_id = n.id
              AND o.active = n.active AND o.removed_at IS NOT DISTINCT FROM n.removed_at
              AND pix.searched(ov.demographics) = pix.searched(nv.demographics),
              false
          )
    ) INTO persons;
    IF cardinality(persons) > 0 THEN
        PERFORM pix.serve(persons);
    END IF;
    RETURN NULL;
END
$$";

/// Sets the store back to where 0044 left it, with `candidates` and `links`
/// holding their evidence as JSON again.
async fn hold_json(harness: &Harness, candidates: &[(Uuid, Evidence)], links: &[(Uuid, Evidence)]) {
    let pool = harness.store.pool();
    let owner = admin(harness.postgres()).await;
    for statement in [
        "ALTER TABLE pix.link DROP CONSTRAINT link_evidence_packed",
        "ALTER TABLE pix.candidate DROP CONSTRAINT candidate_evidence_packed, ADD COLUMN evidence_json jsonb",
        "ALTER TABLE pix.identifier_domain DROP COLUMN identifier_type,
             DROP COLUMN answered_by",
        "ALTER TABLE pix.record_block DROP COLUMN active, DROP COLUMN removed,
             DROP COLUMN person_id, DROP COLUMN carried, DROP COLUMN domain_id,
             DROP COLUMN features, ADD COLUMN features text,
             DROP COLUMN block_month, DROP COLUMN block_initial",
        "CREATE INDEX record_block_phonetic_idx ON pix.record_block (block_phonetic)
             WHERE block_phonetic IS NOT NULL",
        "DROP INDEX pix.candidate_not_a_match_pair_idx",
        "ALTER TABLE pix.candidate DROP COLUMN evidence_hash",
        "CREATE UNIQUE INDEX candidate_one_open_per_pair ON pix.candidate (record_a, record_b)
             WHERE status IN ('open', 'deferred')",
        "DROP TRIGGER link_opened_touched ON pix.link",
        "DROP TRIGGER link_changed_touched ON pix.link",
        "DROP TRIGGER person_status_touched ON pix.person",
        "DROP FUNCTION pix.touch_links_opened(), pix.touch_links_changed(), pix.touch_person()",
        SERVE_RECORDS_CHANGED,
        "DROP FUNCTION pix.touch(uuid[])",
        "ALTER TABLE pix.person DROP COLUMN changed_at",
        "ALTER TABLE pix.merge DROP COLUMN xact",
        "ALTER TABLE pix.outbox DROP COLUMN xact",
        "ALTER TABLE pix.v2_receipt DROP COLUMN lag_seconds, DROP COLUMN event,
             DROP COLUMN person_id, DROP COLUMN error_code",
        "ALTER TABLE pix.steward_action DROP COLUMN second_person_id",
        "ALTER TABLE pix.pseudonym_domain DROP COLUMN consumer_client_ids,
             DROP COLUMN reader_client_ids,
             ADD COLUMN consumer_client_id text",
        "DROP INDEX pix.outbox_answer_waiting_idx, pix.outbox_subscription_waiting_idx,
             pix.outbox_consumer_waiting_idx",
        "CREATE INDEX outbox_due_idx ON pix.outbox (next_at)",
        "CREATE INDEX outbox_subscription_pending_idx ON pix.outbox (subscription_id)",
        "CREATE INDEX outbox_consumer_pending_idx ON pix.outbox (consumer)",
        "DROP INDEX pix.merge_effect_record_idx, pix.person_merged_into_idx",
        "ALTER TABLE pix.source_record DROP CONSTRAINT source_record_confidentiality_check",
        "DROP TABLE pix.record_confidentiality, pix.record_hold, pix.erasure, pix.erasure_journal,
             pix.erased_number",
        "DROP TABLE pix.pseudonym_load",
        "ALTER TABLE pix.outbox DROP COLUMN pseudonym_domain_id, DROP COLUMN without_sealed,
             DROP COLUMN erasure, DROP COLUMN news",
        "ALTER TABLE pix.pseudonym_domain DROP COLUMN subscriber_client_ids",
        "ALTER TABLE pix.subscription DROP COLUMN client_id, DROP COLUMN headers_sealed,
             DROP COLUMN key_id, DROP COLUMN ending_until",
        "ALTER TABLE pix.merge_effect DROP COLUMN replaced_by, DROP COLUMN version_before",
        "DROP TABLE pix.shared_number",
        "DROP TABLE pix.waiting_message, pix.holder_question",
        "ALTER TABLE pix.source_record DROP COLUMN standing",
        "ALTER TABLE pix.source_record DROP CONSTRAINT source_record_former_check",
        "DROP FUNCTION pix.still_ahead(uuid, integer, integer)",
        "ALTER TABLE pix.source_record_version DROP COLUMN stated",
        "DROP TABLE pix.identifier_given, pix.identifier_period, pix.identifier_ahead",
        "DROP TRIGGER outbox_settled_empty ON pix.outbox",
        "DROP FUNCTION pix.empty_settled()",
        "ALTER TABLE pix.outbox DROP CONSTRAINT outbox_payload_check,
             ALTER COLUMN payload_sealed SET NOT NULL",
        "DROP TABLE pix.pseudonym_question_other, pix.pseudonym_question",
        "DROP FUNCTION pix.question_stated()",
        "ALTER TABLE pix.outbox DROP COLUMN decides",
        "DROP FUNCTION pix.hand_over(uuid, uuid, boolean)",
        "ALTER TABLE pix.pseudonym DROP COLUMN returned, DROP COLUMN minted_for",
        "DELETE FROM pix._sqlx_migrations WHERE version >= 45",
    ] {
        sqlx::query(statement)
            .execute(&owner)
            .await
            .expect("the store is set back to where 0044 left it");
    }
    for (id, held) in candidates {
        let json = serde_json::to_string(held).expect("JSON");
        sqlx::query(
            "UPDATE pix.candidate SET evidence_json = $2::jsonb, evidence = NULL WHERE id = $1",
        )
        .bind(id)
        .bind(json)
        .execute(pool)
        .await
        .expect("the candidate holds JSON again");
    }
    for (id, held) in links {
        let json = serde_json::to_string(held).expect("JSON");
        sqlx::query("UPDATE pix.link SET evidence = convert_to($2, 'UTF8') WHERE id = $1")
            .bind(id)
            .bind(json)
            .execute(pool)
            .await
            .expect("the link holds JSON bytes again");
    }
    sqlx::query(
        "ALTER TABLE pix.candidate
             ADD CONSTRAINT candidate_evidence_packed CHECK (evidence IS NOT NULL) NOT VALID",
    )
    .execute(&owner)
    .await
    .expect("the constraint of 0044 holds the rows written from now on");
}

#[tokio::test]
async fn the_evidence_held_as_json_is_packed_a_batch_at_a_time_and_reads_as_it_was() {
    if !e2e_enabled() {
        return;
    }
    let harness = Harness::start_with(synthetic_seeds(), |settings| {
        settings.matching.auto_link = true;
    })
    .await;
    feed(&harness).await;
    let pool = harness.store.pool();
    let candidates = evidence_of(pool, "SELECT id, evidence FROM pix.candidate ORDER BY id").await;
    let links = evidence_of(
        pool,
        "SELECT id, evidence FROM pix.link WHERE evidence IS NOT NULL ORDER BY id",
    )
    .await;
    assert!(candidates.len() >= 2, "candidates to move");
    assert_eq!(1, links.len(), "one probabilistic link");
    hold_json(&harness, &candidates, &links).await;
    let since = schema::migrator()
        .iter()
        .filter(|file| file.version >= 45)
        .count();
    assert!(
        matches!(
            schema::check(&harness.store).await,
            Err(StoreError::MigrationsPending { missing }) if missing == since
        ),
        "a server that does not migrate refuses to start"
    );
    let moved = evidence::refill(pool, 1).await.expect("the refill runs");
    assert_eq!(
        u64::try_from(candidates.len() + links.len()).expect("a count"),
        moved,
        "every row moves, one at a time"
    );
    assert_eq!(0, evidence::refill(pool, 1).await.expect("the refill runs"));
    schema::apply(&harness.store)
        .await
        .expect("the rest of the set applies");
    schema::check(&harness.store)
        .await
        .expect("every migration is applied");
    assert_eq!(
        candidates,
        evidence_of(pool, "SELECT id, evidence FROM pix.candidate ORDER BY id").await,
        "each candidate reads the evidence it held"
    );
    assert_eq!(
        links,
        evidence_of(
            pool,
            "SELECT id, evidence FROM pix.link WHERE evidence IS NOT NULL ORDER BY id"
        )
        .await,
        "the link reads the evidence it held"
    );
    let json: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM information_schema.columns
         WHERE table_schema = 'pix' AND column_name = 'evidence_json'",
    )
    .fetch_one(pool)
    .await
    .expect("the columns read");
    assert_eq!(0, json, "the JSON column is gone");
}
