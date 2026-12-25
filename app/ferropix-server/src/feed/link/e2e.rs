// SPDX-FileCopyrightText: Cadasto B.V.
// SPDX-License-Identifier: BUSL-1.1

//! The candidates statement against a revision of the other record that
//! commits between the blocking read and the write (#1021), behind
//! `FERROPIX_E2E`: a pair scored on the other's block row as it was is not
//! written, and one scored on the row as it is takes the other's head
//! version.

use std::collections::BTreeSet;

use ferropix_testkit::containers::e2e_enabled;
use ferropix_testkit::synthetic::HOSPITAL_DOMAIN;
use uuid::Uuid;

use super::candidates::read;
use super::merge::candidates;
use super::{Other, score_pair};
use crate::feed::attempt;
use crate::matching::features;
use crate::matching::scorer::Scored;
use crate::matching::subject::Subject;
use crate::store::record::{self, RecordId};
use crate::store::shared_number::Numbers;
use crate::testing::{Fed, Started, context, feed, identifiers, start};

/// The records [`read`] finds sharing a blocking key with `me` in another
/// person than `survivor`, each read whole.
async fn blocked(
    connection: &mut sqlx::PgConnection,
    started: &Started,
    me: &super::Me<'_>,
    survivor: record::PersonId,
) -> Vec<Other> {
    read(connection, &started.feeder, me, Some(survivor))
        .await
        .expect("the blocking read runs")
        .blocked
        .iter()
        .map(|row| {
            let mut subject = Subject::default();
            row.read_into(&mut subject, me).expect("the features read");
            row.other(subject, me).expect("the identifiers read")
        })
        .collect()
}

/// A hospital patient born on 1961-04-12, female, of the family the
/// suite's block shares.
struct Patient {
    value: &'static str,
    given: &'static str,
}

impl Fed for Patient {
    fn body(&self, _link: Option<&str>) -> String {
        format!(
            r#"{{"resourceType":"Patient",{},"name":[{{"family":"Proefsma","given":["{}"]}}],"gender":"female","birthDate":"1961-04-12"}}"#,
            identifiers(HOSPITAL_DOMAIN, self.value, None),
            self.given
        )
    }

    fn system(&self) -> &str {
        HOSPITAL_DOMAIN
    }

    fn value(&self) -> &str {
        self.value
    }
}

/// The record of the hospital identifier fed `n`th, and its head version.
async fn head(started: &Started, n: usize) -> (Uuid, i32) {
    let rows: Vec<(Uuid, i32)> =
        sqlx::query_as("SELECT id, head_version FROM pix.source_record ORDER BY id")
            .fetch_all(started.store.pool())
            .await
            .expect("the records read");
    *rows.get(n).expect("the record was fed")
}

#[tokio::test]
async fn a_pair_is_written_only_for_the_block_row_it_was_scored_on() {
    if !e2e_enabled() {
        return;
    }
    let started = start().await;
    let survivor = feed(
        &started,
        &Patient {
            value: "H-1",
            given: "Ada",
        },
    )
    .await;
    feed(
        &started,
        &Patient {
            value: "H-2",
            given: "Bram",
        },
    )
    .await;
    let (mine, version) = head(&started, 0).await;
    let features: (Option<Vec<u8>>, Option<i16>) = sqlx::query_as(
        "SELECT features, features_version FROM pix.record_block WHERE record_id = $1",
    )
    .bind(mine)
    .fetch_one(started.store.pool())
    .await
    .expect("the block row reads");
    let subject = features::decode(features.0.as_deref(), features.1, BTreeSet::new())
        .expect("the features read");
    let domains = vec![
        record::domain(started.store.pool(), HOSPITAL_DOMAIN)
            .await
            .expect("the domain reads")
            .expect("the domain is seeded"),
    ];
    let local_domains = record::local_domains(&domains);
    let numbers = Numbers::new(record::single_domains(&domains), BTreeSet::new());
    let me = attempt::me(
        RecordId::from_uuid(mine),
        version,
        &subject,
        &[],
        (&local_domains, &numbers),
        false,
    );

    let mut connection = started.store.pool().acquire().await.expect("a connection");
    let stale = blocked(&mut connection, &started, &me, survivor).await;
    assert_eq!(1, stale.len(), "the other record shares the block");
    feed(
        &started,
        &Patient {
            value: "H-2",
            given: "Cato",
        },
    )
    .await;
    let pairs: Vec<(&Other, Scored)> = stale
        .iter()
        .map(|other| (other, score_pair(&started.feeder, &me, other)))
        .collect();
    let written = candidates(&mut connection, &me, &pairs, &context())
        .await
        .expect("the candidates statement runs");
    assert!(
        written.is_empty(),
        "a pair scored on a block row the other's revision replaced is left to that revision"
    );

    let fresh = blocked(&mut connection, &started, &me, survivor).await;
    let pairs: Vec<(&Other, Scored)> = fresh
        .iter()
        .map(|other| (other, score_pair(&started.feeder, &me, other)))
        .collect();
    let written = candidates(&mut connection, &me, &pairs, &context())
        .await
        .expect("the candidates statement runs");
    assert_eq!(
        1,
        written.len(),
        "a pair scored on the row as it is is written"
    );
    let (other, other_version) = head(&started, 1).await;
    let versions: (Uuid, i32, Uuid, i32) = sqlx::query_as(
        "SELECT record_a, a_version, record_b, b_version FROM pix.candidate WHERE id = $1",
    )
    .bind(written.first().expect("one").0)
    .fetch_one(started.store.pool())
    .await
    .expect("the candidate reads");
    assert_eq!((mine, version, other, other_version), versions);
}
