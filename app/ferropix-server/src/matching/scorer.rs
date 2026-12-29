// SPDX-FileCopyrightText: Cadasto B.V.
// SPDX-License-Identifier: BUSL-1.1

//! The Fellegi-Sunter scorer: a weight per field, a total, a score in
//! `[0, 1]` and a grade, with the evidence of every field.
//!
//! For each field, agreement adds `log2(m / u)`, disagreement adds
//! `log2((1 - m) / (1 - u))`, a partial agreement half the agreement weight
//! and an absent field nothing. The total maps to `[0, 1]` by the logistic
//! `1 / (1 + 2^-(total - MIDPOINT_BITS))`, and the grade follows the
//! `[matching]` thresholds. PDQm asks for a score in `[0, 1]` and a grade
//! (PDQm 3.2.0 §2:3.119.4.2.2.4); the weights, the mapping and the grades
//! are our own design (`docs/architecture.md` §5.2).

use std::collections::BTreeMap;
use std::fmt;

use ferropix_operator_api::patient::Masked;
use serde::{Deserialize, Serialize};

use crate::config::section::matching::{BlockingKey, Field, Matching, Weights};
use crate::matching::compare::{self, Agreement, Comparator};
use crate::matching::conflict::{self, Conflict};
use crate::matching::subject::Subject;

/// The total, in bits, that scores `0.5`.
///
/// A pair scores above it only when the evidence for it outweighs prior
/// odds of one in 1,024 that two blocked records are one patient.
pub const MIDPOINT_BITS: f64 = 10.0;

/// The share of the agreement weight a partial agreement adds.
pub const PARTIAL_SHARE: f64 = 0.5;

/// Every field the scorer compares, in the order the evidence lists them.
pub const FIELDS: [Field; 10] = [
    Field::FamilyName,
    Field::GivenNames,
    Field::BirthDate,
    Field::Gender,
    Field::PostalCode,
    Field::Address,
    Field::Telephone,
    Field::Email,
    Field::MothersMaidenName,
    Field::LocalIdentifier,
];

/// Returns the default `m` and `u` of `field`, which `[matching.fields]`
/// overrides.
#[must_use]
pub const fn default_weights(field: Field) -> Weights {
    let (m, u) = match field {
        Field::FamilyName => (0.95, 0.01),
        Field::GivenNames => (0.90, 0.02),
        Field::BirthDate => (0.97, 0.003),
        Field::Gender => (0.98, 0.5),
        Field::PostalCode => (0.85, 0.001),
        Field::Address => (0.80, 0.001),
        Field::Telephone | Field::Email => (0.60, 0.0001),
        Field::MothersMaidenName => (0.90, 0.01),
        Field::LocalIdentifier => (0.50, 0.000_01),
    };
    Weights { m, u }
}

/// Returns what a field with `weights` adds to a score when it agrees,
/// `log2(m / u)`, and when it differs, `log2((1 - m) / (1 - u))`.
#[must_use]
pub fn log_weights(weights: Weights) -> (f64, f64) {
    let Weights { m, u } = weights;
    ((m / u).log2(), ((1.0 - m) / (1.0 - u)).log2())
}

/// The grade of a score against the thresholds (PDQm 3.2.0
/// §2:3.119.4.2.2.4, the `match-grade` codes).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Deserialize, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum Grade {
    /// Below `possible_at`: not queued.
    CertainlyNot,
    /// At or above `possible_at`: a candidate below the probable ones.
    Possible,
    /// At or above `review_at`: a candidate in the review queue.
    Probable,
    /// At or above `link_at`: linked alone only with `auto_link = true`, and
    /// only as far as [`crate::matching::conflict`] allows.
    Certain,
}

impl Grade {
    /// Returns the `match-grade` code.
    #[must_use]
    pub const fn code(self) -> &'static str {
        match self {
            Self::CertainlyNot => "certainly-not",
            Self::Possible => "possible",
            Self::Probable => "probable",
            Self::Certain => "certain",
        }
    }
}

/// The weights of one field, derived once from its `m` and `u`.
#[derive(Debug, Clone, Copy, PartialEq)]
struct FieldWeights {
    /// What agreement adds.
    agree: f64,
    /// What disagreement adds.
    disagree: f64,
}

impl FieldWeights {
    /// Returns the weight a field adds for `agreement`.
    fn of(&self, agreement: Agreement) -> f64 {
        match agreement {
            Agreement::Agree => self.agree,
            Agreement::Partial => self.agree * PARTIAL_SHARE,
            Agreement::Disagree => self.disagree,
            Agreement::Absent => 0.0,
        }
    }
}

/// The score of a pair whose fields added `total` bits.
fn probability(total: f64) -> f64 {
    1.0 / (1.0 + (MIDPOINT_BITS - total).exp2())
}

/// The scorer of one `[matching]` section.
#[derive(Debug, Clone, PartialEq)]
pub struct Scorer {
    /// The weights of each field.
    weights: BTreeMap<Field, FieldWeights>,
    /// The score at or above which a pair grades `certain`.
    link_at: f64,
    /// The score at or above which a pair grades `probable`.
    review_at: f64,
    /// The score at or above which a pair grades `possible`.
    possible_at: f64,
}

impl Scorer {
    /// Returns the scorer of `matching`, a section [`Matching::resolve`]
    /// accepted: each field's override, or its default.
    #[must_use]
    pub fn new(matching: &Matching) -> Self {
        let weights = FIELDS
            .into_iter()
            .map(|field| {
                let (agree, disagree) = log_weights(
                    matching
                        .fields
                        .get(&field)
                        .copied()
                        .unwrap_or_else(|| default_weights(field)),
                );
                let weights = FieldWeights { agree, disagree };
                (field, weights)
            })
            .collect();
        Self {
            weights,
            link_at: matching.link_at,
            review_at: matching.review_at,
            possible_at: matching.possible_at,
        }
    }

    /// Returns the agreement and disagreement weight of `field`.
    #[must_use]
    pub fn weights(&self, field: Field) -> Option<(f64, f64)> {
        self.weights.get(&field).map(|w| (w.agree, w.disagree))
    }

    /// Scores the pair `a`, `b` that `key` produced.
    #[must_use]
    pub fn score(&self, a: &Subject, b: &Subject, key: Option<BlockingKey>) -> Scored {
        let mut total = 0.0;
        let mut fields = Vec::with_capacity(FIELDS.len());
        for (field, weights) in &self.weights {
            let comparison = compare::compare(*field, a, b);
            let weight = weights.of(comparison.agreement);
            total += weight;
            let (a, b) = comparison
                .values
                .as_ref()
                .map_or((None, None), |(x, y)| (Some(mask(x)), Some(mask(y))));
            fields.push(FieldEvidence {
                field: *field,
                comparator: comparison.comparator,
                a,
                b,
                agreement: comparison.agreement,
                reading: comparison.reading,
                weight,
            });
        }
        let (score, grade) = self.graded(total, a, b);
        Scored {
            score,
            grade,
            evidence: Evidence {
                conflicts: Vec::new(),
                blocking_key: key,
                total,
                score,
                grade,
                fields,
            },
        }
    }

    /// Returns the grade the pair `a`, `b` scores to, as [`Scorer::score`]
    /// grades it, without the evidence: a pair graded `certainly-not` is
    /// passed over, so no field's values are masked for it.
    #[must_use]
    pub fn grade_of(&self, a: &Subject, b: &Subject) -> Grade {
        self.rate(a, b).1
    }

    /// Returns the score and the grade of the pair `a`, `b`, as
    /// [`Scorer::score`] gives them, without the evidence.
    #[must_use]
    pub fn rate(&self, a: &Subject, b: &Subject) -> (f64, Grade) {
        let mut total = 0.0;
        for (field, weights) in &self.weights {
            total += weights.of(compare::agreement(*field, a, b));
        }
        self.graded(total, a, b)
    }

    /// Returns the score and the grade of the total `total` of `a` and `b`.
    fn graded(&self, total: f64, a: &Subject, b: &Subject) -> (f64, Grade) {
        let unread = conflict::gender_unread(a, b).then_some(Conflict::GenderUnread);
        let conflict = conflict::births_between(a, b).or(unread);
        self.held_by_births(probability(total), conflict)
    }

    /// Returns the score and the grade of a pair that scored `score`, with
    /// `conflict` what the two state of a multiple birth, or a gender that is not read.
    ///
    /// Two children of one birth are held for a person's review whatever they
    /// share. Two records that may be of two ([`conflict::births_between`],
    /// [`conflict::gender_unread`]) score just below `certain` at most.
    #[must_use]
    pub fn held_by_births(&self, score: f64, conflict: Option<Conflict>) -> (f64, Grade) {
        match conflict {
            Some(Conflict::BirthOrder) => self.held_for_review(score),
            Some(_) => {
                let score = score.min(self.link_at.next_down());
                (score, self.grade(score))
            }
            None => (score, self.grade(score)),
        }
    }

    /// Returns the score and the grade of a pair that scored `score` and that a
    /// hard conflict stands in the way of: at most the least that grades
    /// `possible`, which asks for a person's review.
    #[must_use]
    pub fn held_for_review(&self, score: f64) -> (f64, Grade) {
        let score = score.min(self.possible_at);
        (score, self.grade(score))
    }

    /// Returns the grade of `score`.
    #[must_use]
    pub fn grade(&self, score: f64) -> Grade {
        if score >= self.link_at {
            Grade::Certain
        } else if score >= self.review_at {
            Grade::Probable
        } else if score >= self.possible_at {
            Grade::Possible
        } else {
            Grade::CertainlyNot
        }
    }
}

/// One pair scored.
#[derive(Debug, Clone, PartialEq)]
pub struct Scored {
    /// The score in `[0, 1]`.
    pub score: f64,
    /// The grade of the score.
    pub grade: Grade,
    /// Why the pair scored as it did.
    pub evidence: Evidence,
}

/// The evidence of one score: one entry per field and the blocking key that
/// produced the pair, as the candidate keeps it and the console draws it.
///
/// `Debug` leaves the masked values out.
#[derive(Clone, PartialEq, Deserialize, Serialize)]
pub struct Evidence {
    /// The hard conflicts that keep the pair from linking alone, the first
    /// line of the evidence when there are any.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub conflicts: Vec<Conflict>,
    /// The blocking key that produced the pair, `None` for a pair the
    /// deterministic tier named.
    pub blocking_key: Option<BlockingKey>,
    /// The sum of the weights, in bits.
    pub total: f64,
    /// The score.
    pub score: f64,
    /// The grade.
    pub grade: Grade,
    /// One entry per field, in the order of [`FIELDS`].
    pub fields: Vec<FieldEvidence>,
}

impl fmt::Debug for Evidence {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Evidence")
            .field("conflicts", &self.conflicts)
            .field("blocking_key", &self.blocking_key)
            .field("total", &self.total)
            .field("score", &self.score)
            .field("grade", &self.grade)
            .field("fields", &self.fields)
            .finish()
    }
}

/// The evidence of one field.
///
/// `Debug` leaves the masked values out.
#[derive(Clone, PartialEq, Deserialize, Serialize)]
pub struct FieldEvidence {
    /// The field.
    pub field: Field,
    /// The comparator it was read with.
    pub comparator: Comparator,
    /// The first record's value as compared, masked.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub a: Option<String>,
    /// The second record's value as compared, masked.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub b: Option<String>,
    /// How the field compared.
    pub agreement: Agreement,
    /// The comparator's reading, where it has one.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reading: Option<f64>,
    /// The weight the field added, in bits.
    pub weight: f64,
}

impl fmt::Debug for FieldEvidence {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("FieldEvidence")
            .field("field", &self.field)
            .field("comparator", &self.comparator)
            .field("agreement", &self.agreement)
            .field("reading", &self.reading)
            .field("weight", &self.weight)
            .finish_non_exhaustive()
    }
}

/// Returns `value` masked as the evidence shows it: what [`Masked::kept`]
/// keeps, behind a `•` for every other character (`docs/architecture.md` §12.5).
fn mask(value: &str) -> String {
    let kept = Masked::kept(value);
    let hidden = value.chars().count().saturating_sub(kept.chars().count());
    let mut masked: String = std::iter::repeat_n('•', hidden).collect();
    masked.push_str(kept);
    masked
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use super::{FIELDS, Grade, Scorer, default_weights, mask};
    use crate::config::section::matching::{Field, Matching, Weights};
    use crate::matching::conflict::Conflict;
    use crate::matching::subject::{Birth, MultipleBirth, Name, Subject};

    #[test]
    fn the_weights_are_log2_of_m_over_u_and_of_their_complements() {
        let scorer = Scorer::new(&Matching::default());
        let (agree, disagree) = scorer.weights(Field::FamilyName).unwrap();
        assert!((agree - (0.95_f64 / 0.01).log2()).abs() < 1e-12, "{agree}");
        assert!(
            (disagree - (0.05_f64 / 0.99).log2()).abs() < 1e-12,
            "{disagree}"
        );
    }

    #[test]
    fn every_default_holds_zero_u_m_one() {
        for field in FIELDS {
            let Weights { m, u } = default_weights(field);
            assert!(0.0 < u && u < m && m < 1.0, "{field:?}");
        }
    }

    #[test]
    fn an_override_replaces_the_default_of_its_field_alone() {
        let matching = Matching {
            fields: BTreeMap::from([(Field::Gender, Weights { m: 0.9, u: 0.45 })]),
            ..Matching::default()
        };
        let scorer = Scorer::new(&matching);
        let (agree, _) = scorer.weights(Field::Gender).unwrap();
        assert!((agree - 2.0_f64.log2()).abs() < 1e-12, "{agree}");
        assert_eq!(
            Scorer::new(&Matching::default()).weights(Field::FamilyName),
            scorer.weights(Field::FamilyName)
        );
    }

    #[test]
    fn two_empty_subjects_score_the_midpoint_s_logistic_with_every_field_absent() {
        let scored =
            Scorer::new(&Matching::default()).score(&Subject::default(), &Subject::default(), None);
        assert_eq!(10, scored.evidence.fields.len());
        assert!(
            scored.evidence.fields.iter().all(|f| f.weight == 0.0),
            "no weight"
        );
        assert!(
            (scored.score - 1.0 / (1.0 + 1024.0)).abs() < 1e-12,
            "{}",
            scored.score
        );
        assert_eq!(Grade::CertainlyNot, scored.grade);
    }

    #[test]
    fn the_grade_follows_each_threshold() {
        let scorer = Scorer::new(&Matching::default());
        for (score, grade) in [
            (0.95, Grade::Certain),
            (0.949, Grade::Probable),
            (0.80, Grade::Probable),
            (0.60, Grade::Possible),
            (0.599, Grade::CertainlyNot),
        ] {
            assert_eq!(grade, scorer.grade(score), "{score}");
        }
    }

    /// A girl not named yet, who states `birth` of a multiple birth.
    fn newborn(birth: Option<MultipleBirth>) -> Subject {
        Subject {
            names: vec![Name {
                family: Some(String::from("proefsma")),
                given: vec![String::from("baby girl")],
            }],
            birth: Some(Birth {
                year: 1961,
                day: Some((4, 12)),
            }),
            gender: Some(String::from("female")),
            multiple_birth: birth,
            stand_in: true,
            ..Subject::default()
        }
    }

    #[test]
    fn a_pair_that_does_not_say_which_child_it_is_is_never_certain() {
        use MultipleBirth::{Order, Several, Single, Unread};
        let scorer = Scorer::new(&Matching::default());
        let today = scorer.rate(&newborn(None), &newborn(None));
        assert_eq!(Grade::Probable, today.1, "neither has a name of its own");
        for (one, other) in [
            (Some(Order(1)), None),
            (Some(Several), None),
            (Some(Several), Some(Order(2))),
            (Some(Several), Some(Several)),
            (Some(Unread), None),
            (Some(Unread), Some(Single)),
            (Some(Unread), Some(Unread)),
            (Some(Single), None),
            (Some(Single), Some(Single)),
        ] {
            let (a, b) = (newborn(one), newborn(other));
            let rated = scorer.rate(&a, &b);
            assert_eq!(Grade::Probable, rated.1, "{one:?} {other:?}");
            assert_eq!(rated.1, scorer.grade(rated.0), "{one:?} {other:?}");
            assert_eq!(rated, scorer.rate(&b, &a), "{one:?} {other:?}");
        }
        let second = newborn(Some(Order(2)));
        assert_eq!(Grade::Certain, scorer.rate(&second, &second).1);
    }

    #[test]
    fn a_pair_of_which_one_gender_is_not_read_is_never_certain() {
        let scorer = Scorer::new(&Matching::default());
        let girl = Subject {
            postal_codes: vec![String::from("1234AB")],
            ..newborn(None)
        };
        // One order says that the two are one child, so the sex alone is asked.
        let girl = Subject {
            multiple_birth: Some(MultipleBirth::Order(1)),
            ..girl
        };
        let unread = Subject {
            gender: None,
            gender_unread: true,
            ..girl.clone()
        };
        let silent = Subject {
            gender: None,
            ..girl.clone()
        };
        assert_eq!(Grade::Certain, scorer.rate(&girl, &silent).1);
        assert_eq!(Grade::Certain, scorer.rate(&unread, &silent).1);
        assert_eq!(Grade::Probable, scorer.rate(&girl, &unread).1);
        assert_eq!(Grade::Probable, scorer.rate(&unread, &unread).1);
    }

    #[test]
    fn a_name_of_the_patients_own_outweighs_what_is_not_read_and_no_known_twin() {
        let scorer = Scorer::new(&Matching::default());
        let own = Subject {
            stand_in: false,
            ..newborn(None)
        };
        let whole = scorer.rate(&own, &newborn(None));
        assert_eq!(Grade::Certain, whole.1);
        let beside = |birth| scorer.rate(&own, &newborn(Some(birth)));
        assert_eq!(whole, beside(MultipleBirth::Unread));
        for birth in [MultipleBirth::Several, MultipleBirth::Order(1)] {
            assert_eq!(Grade::Probable, beside(birth).1, "{birth:?}");
        }
        let first = Subject {
            multiple_birth: Some(MultipleBirth::Order(1)),
            ..own.clone()
        };
        let second = newborn(Some(MultipleBirth::Order(2)));
        assert_eq!(Grade::Possible, scorer.rate(&first, &second).1);
    }

    #[test]
    fn a_birth_conflict_lowers_a_score_to_its_border_and_no_further() {
        let scorer = Scorer::new(&Matching::default());
        let (below, above) = (0.95_f64.next_down(), 0.60_f64.next_up());
        for (score, conflict, held) in [
            (0.95, None, (0.95, Grade::Certain)),
            (
                1.0,
                Some(Conflict::BirthOrderUnsaid),
                (below, Grade::Probable),
            ),
            (
                0.95,
                Some(Conflict::BirthOrderUnsaid),
                (below, Grade::Probable),
            ),
            (
                below,
                Some(Conflict::BirthOrderUnsaid),
                (below, Grade::Probable),
            ),
            (
                0.80,
                Some(Conflict::BirthOrderUnsaid),
                (0.80, Grade::Probable),
            ),
            (
                0.60,
                Some(Conflict::BirthOrderUnsaid),
                (0.60, Grade::Possible),
            ),
            (1.0, Some(Conflict::BirthOrder), (0.60, Grade::Possible)),
            (above, Some(Conflict::BirthOrder), (0.60, Grade::Possible)),
            (0.60, Some(Conflict::BirthOrder), (0.60, Grade::Possible)),
            (
                0.599,
                Some(Conflict::BirthOrder),
                (0.599, Grade::CertainlyNot),
            ),
        ] {
            assert_eq!(
                held,
                scorer.held_by_births(score, conflict),
                "{score} {conflict:?}"
            );
        }
    }

    #[test]
    fn an_order_unsaid_changes_no_score_below_certain() {
        let scorer = Scorer::new(&Matching::default());
        let twin = newborn(Some(MultipleBirth::Order(1)));
        let named = Subject {
            names: vec![Name {
                family: Some(String::from("proefsma")),
                given: vec![String::from("xaviera")],
            }],
            ..newborn(None)
        };
        let unsaid = scorer.rate(&newborn(None), &named);
        assert_ne!(Grade::Certain, unsaid.1);
        assert_eq!(unsaid, scorer.rate(&twin, &named));
    }

    #[test]
    fn one_threshold_for_two_grades_lets_no_unsaid_order_through() {
        let scorer = Scorer::new(&Matching {
            review_at: 0.95,
            ..Matching::default()
        });
        let (_, grade) = scorer.rate(&newborn(Some(MultipleBirth::Order(1))), &newborn(None));
        assert_eq!(Grade::Possible, grade);
    }

    #[test]
    fn the_rating_without_evidence_is_the_score_and_grade_of_the_score() {
        let scorer = Scorer::new(&Matching::default());
        let families = [
            "proefsma",
            "proefsmaa",
            "proefsna",
            "testerink",
            "voorbeeld",
        ];
        let givens = ["ada", "adam", "bram", "a", ""];
        let births = [
            None,
            Some(Birth {
                year: 1961,
                day: Some((4, 12)),
            }),
            Some(Birth {
                year: 1961,
                day: Some((12, 4)),
            }),
            Some(Birth {
                year: 1961,
                day: None,
            }),
        ];
        let genders = [None, Some("female"), Some("male")];
        let postals = [
            vec![],
            vec![String::from("1234ab")],
            vec![String::from("1234cd")],
        ];
        let mut subjects = Vec::new();
        for family in families {
            for given in givens {
                for birth in births {
                    for (index, gender) in genders.into_iter().enumerate() {
                        subjects.push(Subject {
                            names: vec![Name {
                                family: Some(family.to_owned()),
                                given: given.split_whitespace().map(str::to_owned).collect(),
                            }],
                            birth,
                            gender: gender.map(str::to_owned),
                            postal_codes: postals[index].clone(),
                            ..Subject::default()
                        });
                    }
                }
            }
        }
        let mut graded = 0;
        for a in &subjects {
            for b in &subjects {
                let full = scorer.score(a, b, None);
                assert_eq!((full.score, full.grade), scorer.rate(a, b));
                let grade = scorer.grade_of(a, b);
                graded += usize::from(grade != Grade::CertainlyNot);
            }
        }
        assert!(
            graded > 0,
            "the corpus grades some pairs above certainly-not"
        );
    }

    #[test]
    fn a_value_is_masked_to_at_most_three_characters_and_half_its_length() {
        assert_eq!("•••••sma", mask("proefsma"));
        assert_eq!("•••-14", mask("958-14"));
        assert_eq!("••a", mask("ada"));
        assert_eq!("•", mask("a"));
        assert_eq!("", mask(""));
    }

    #[test]
    fn the_evidence_debug_shows_no_value() {
        let family = ferropix_testkit::synthetic::FAMILY_NAMES[3].to_lowercase();
        let named = Subject {
            names: vec![Name {
                family: Some(family.clone()),
                given: Vec::new(),
            }],
            ..Subject::default()
        };
        let scored = Scorer::new(&Matching::default()).score(&named, &named, None);
        let rendered = format!("{:?}", scored.evidence);
        let tail: String = family
            .chars()
            .rev()
            .take(3)
            .collect::<Vec<_>>()
            .into_iter()
            .rev()
            .collect();
        assert!(!rendered.contains(&tail), "{rendered}");
    }
}
