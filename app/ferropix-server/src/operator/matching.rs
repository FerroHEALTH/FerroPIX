// SPDX-FileCopyrightText: Cadasto B.V.
// SPDX-License-Identifier: BUSL-1.1

//! `GET {base}/operator/matching`: the `[matching]` section in effect.
//!
//! Every field's comparator and weights, where each value came from, and the
//! pairs each blocking key found in the last 30 days.

use std::collections::BTreeMap;

use crate::outcome;
use axum::response::Response;
use ferrohealth_config::provenance::Provenance;
use ferropix_operator_api::matching::{
    BlockingKey as KeyFacts, FieldWeights, Matching, Origins, PAIRS_DAYS, Partial,
};
use http::StatusCode;
use sqlx::PgConnection;

use crate::config::section::matching::{BlockingKey, Field};
use crate::matching::compare::{self, NAME_AGREES, NAME_PARTIAL, POSTAL_PREFIX};
use crate::matching::scorer::{FIELDS, default_weights};
use crate::operator::configuration::origin_of;
use crate::operator::{Operator, OperatorError, count, snapshot, wire};

/// Answers the matching configuration in effect with the pairs each
/// blocking key found.
pub async fn answer(operator: &Operator) -> Response {
    let read = async {
        let mut snapshot = snapshot(&operator.store).await?;
        let pairs = pairs(&mut snapshot).await?;
        snapshot.commit().await?;
        Ok::<_, OperatorError>(pairs)
    };
    match read.await {
        Ok(pairs) => outcome::body(
            StatusCode::OK,
            &document(&operator.matching, &operator.configured.provenance, &pairs),
            wire::JSON,
        ),
        Err(error) => wire::failed(&error),
    }
}

/// Returns the pairs each blocking key produced in the last
/// [`PAIRS_DAYS`] days, queued for review or linked on their score.
///
/// # Errors
/// Returns [`OperatorError`] when the store cannot be read.
pub async fn pairs(connection: &mut PgConnection) -> Result<BTreeMap<String, u64>, OperatorError> {
    let rows: Vec<(String, i64)> = sqlx::query_as(
        "SELECT key, count(*) FROM (
             SELECT evidence->>'blocking_key' AS key FROM pix.candidate
              WHERE created_at > now() - make_interval(days => $1)
             UNION ALL
             SELECT evidence->>'blocking_key' FROM pix.link
              WHERE kind = 'probabilistic' AND lower(valid) > now() - make_interval(days => $1)
         ) AS found
         WHERE key IS NOT NULL
         GROUP BY key",
    )
    .bind(PAIRS_DAYS.cast_signed())
    .fetch_all(&mut *connection)
    .await?;
    Ok(rows
        .into_iter()
        .map(|(key, pairs)| (key, count(pairs)))
        .collect())
}

/// Returns the document of `matching`, each value marked by `provenance`,
/// each blocking key with its `pairs`.
#[must_use]
pub fn document(
    matching: &crate::config::section::matching::Matching,
    provenance: &Provenance,
    pairs: &BTreeMap<String, u64>,
) -> Matching {
    let origin = |key: &str| origin_of(provenance.source(key));
    Matching {
        link_at: matching.link_at,
        review_at: matching.review_at,
        possible_at: matching.possible_at,
        auto_link: matching.auto_link,
        origins: Origins {
            link_at: origin("matching.link_at"),
            review_at: origin("matching.review_at"),
            possible_at: origin("matching.possible_at"),
            auto_link: origin("matching.auto_link"),
            blocking_keys: origin("matching.blocking_keys"),
        },
        blocking_keys: matching
            .blocking_keys
            .iter()
            .map(|key| {
                let key = blocking_key(*key);
                KeyFacts {
                    key: key.to_owned(),
                    pairs: pairs.get(key).copied().unwrap_or(0),
                }
            })
            .collect(),
        fields: FIELDS
            .into_iter()
            .map(|field| {
                let weights = matching
                    .fields
                    .get(&field)
                    .copied()
                    .unwrap_or_else(|| default_weights(field));
                FieldWeights {
                    field: field.key().to_owned(),
                    comparator: compare::comparator(field).name().to_owned(),
                    m: weights.m,
                    u: weights.u,
                    partial: partial(field),
                    origin: origin(&format!("matching.fields.{}.m", field.key())),
                }
            })
            .collect(),
    }
}

/// What makes `field` agree in part, as [`compare::compare`] reads it.
const fn partial(field: Field) -> Option<Partial> {
    match field {
        Field::FamilyName => Some(Partial::Similarity {
            from: NAME_PARTIAL,
            to: NAME_AGREES,
        }),
        Field::GivenNames => Some(Partial::SimilarityOrInitials {
            from: NAME_PARTIAL,
            to: NAME_AGREES,
        }),
        Field::BirthDate => Some(Partial::Transposed),
        Field::PostalCode => Some(Partial::Prefix {
            characters: POSTAL_PREFIX,
        }),
        Field::Gender
        | Field::Address
        | Field::Telephone
        | Field::Email
        | Field::MothersMaidenName
        | Field::LocalIdentifier => None,
    }
}

/// Returns the name `[matching] blocking_keys` gives `key`.
#[must_use]
pub const fn blocking_key(key: BlockingKey) -> &'static str {
    match key {
        BlockingKey::BirthYearFamilyPhonetic => "birth_year_family_phonetic",
        BlockingKey::PostalCodeBirthDate => "postal_code_birth_date",
        BlockingKey::SharedIdentifier => "shared_identifier",
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use ferrohealth_config::provenance::Provenance;
    use ferropix_operator_api::configuration::Origin;
    use ferropix_operator_api::matching::Partial;

    use super::document;
    use crate::config::section::matching::{BlockingKey, Field, Matching, Weights};

    #[test]
    fn every_field_is_listed_with_its_comparator_weights_and_partial() {
        let matching = Matching {
            fields: BTreeMap::from([(Field::Gender, Weights { m: 0.9, u: 0.4 })]),
            blocking_keys: vec![BlockingKey::SharedIdentifier],
            ..Matching::default()
        };
        let pairs = BTreeMap::from([(String::from("shared_identifier"), 7)]);
        let read = document(&matching, &Provenance::default(), &pairs);
        assert_eq!(10, read.fields.len());
        let field = |name: &str| {
            read.fields
                .iter()
                .find(|field| field.field == name)
                .expect("the field is listed")
        };
        assert!((field("gender").u - 0.4).abs() < f64::EPSILON);
        assert_eq!("jaro-winkler", field("family_name").comparator);
        assert_eq!("prefix", field("postal_code").comparator);
        assert_eq!(Some(Partial::Transposed), field("birth_date").partial);
        assert_eq!(None, field("gender").partial);
        assert!(
            read.fields
                .iter()
                .all(|field| field.origin == Origin::Default)
        );
        assert_eq!(1, read.blocking_keys.len());
        assert_eq!(7, read.blocking_keys[0].pairs);
        assert_eq!(Origin::Default, read.origins.auto_link);
    }

    #[test]
    fn a_key_that_found_nothing_counts_zero() {
        let matching = Matching {
            blocking_keys: vec![BlockingKey::PostalCodeBirthDate],
            ..Matching::default()
        };
        let read = document(&matching, &Provenance::default(), &BTreeMap::new());
        assert_eq!("postal_code_birth_date", read.blocking_keys[0].key);
        assert_eq!(0, read.blocking_keys[0].pairs);
    }
}
