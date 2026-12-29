// SPDX-FileCopyrightText: Cadasto B.V.
// SPDX-License-Identifier: BUSL-1.1

//! The persons joined with no steward whose records speak against it, which
//! `ferropix matching unconfirmed` lists.
//!
//! Up to v0.0.70 a number two records share in an `authoritative` domain
//! joined their persons whatever else they stated, short of another birth
//! year or gender. An upgrade leaves those persons as they are, so this reads
//! each person such a number joined and names the ones whose records do not
//! all agree on a name and a birth date ([`conflict::may_link_alone`]). Up to
//! v0.0.73 nothing compared the birth order, so it names too each person a
//! number or a score joined that holds the records of two children of one birth
//! ([`conflict::twins`], #1297), or a record whose Source stated a birth or a sex that
//! is not read, which up to v0.0.74 counted as none ([`conflict::gender_unread`],
//! #1350). It
//! writes nothing and returns ids and counts alone: a steward looks at the
//! person and decides. No specification governs the list: our own design
//! (`docs/architecture.md` §5.1).

use std::collections::{BTreeMap, BTreeSet};

use uuid::Uuid;

use crate::matching::conflict;
use crate::matching::subject::{MultipleBirth, Subject};
use crate::store::{Store, StoreError, record};

/// The persons one page of the read holds.
const PAGE: i64 = 1_000;

/// A person joined with no steward whose records do not all agree.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Unconfirmed {
    /// The person.
    pub person: Uuid,
    /// How many current records it holds.
    pub records: usize,
    /// The latest merge a shared number or a score made into it that stands,
    /// which a steward undoes; none when each record joined as it arrived.
    pub merge: Option<Uuid>,
}

/// Reads the persons a shared number or a score joined whose records do not all
/// agree, by id.
///
/// # Errors
/// Returns [`StoreError`] when a statement fails or stored demographics are no
/// `Patient`.
pub async fn unconfirmed(store: &Store) -> Result<Vec<Unconfirmed>, StoreError> {
    let mut found = Vec::new();
    let mut after = Uuid::nil();
    loop {
        let joined: Vec<(Uuid, Option<Uuid>, bool)> = sqlx::query_as(
            "SELECT p.id,
                    (SELECT m.id FROM pix.merge m
                     WHERE m.survivor_id = p.id
                       AND m.kind IN ('deterministic', 'probabilistic')
                       AND m.reverted_at IS NULL
                     ORDER BY m.made_at DESC, m.id DESC LIMIT 1),
                    EXISTS (SELECT 1 FROM pix.link l
                            WHERE l.person_id = p.id AND upper_inf(l.valid)
                              AND l.kind = 'deterministic')
                    OR EXISTS (SELECT 1 FROM pix.merge m
                               WHERE m.survivor_id = p.id AND m.kind = 'deterministic'
                                 AND m.reverted_at IS NULL)
             FROM pix.person p
             WHERE p.id > $1 AND p.status = 'active'
               AND (EXISTS (SELECT 1 FROM pix.link l
                            WHERE l.person_id = p.id AND upper_inf(l.valid)
                              AND l.kind IN ('deterministic', 'probabilistic'))
                    OR EXISTS (SELECT 1 FROM pix.merge m
                               WHERE m.survivor_id = p.id
                                 AND m.kind IN ('deterministic', 'probabilistic')
                                 AND m.reverted_at IS NULL))
             ORDER BY p.id LIMIT $2",
        )
        .bind(after)
        .bind(PAGE)
        .fetch_all(store.pool())
        .await?;
        let Some((last, _, _)) = joined.last() else {
            return Ok(found);
        };
        after = *last;
        let ids: Vec<Uuid> = joined.iter().map(|(person, _, _)| *person).collect();
        let heads: Vec<(Uuid, String, i64)> = sqlx::query_as(
            "SELECT l.person_id, v.demographics::text, extract(epoch FROM r.created_at)::bigint
             FROM pix.link l
             JOIN pix.source_record r ON r.id = l.record_id
             JOIN pix.source_record_version v ON v.record_id = r.id AND v.version = r.head_version
             WHERE l.person_id = ANY($1) AND upper_inf(l.valid)
             ORDER BY l.person_id, r.id",
        )
        .bind(&ids)
        .fetch_all(store.pool())
        .await?;
        let mut held: BTreeMap<Uuid, Vec<Subject>> = BTreeMap::new();
        for (person, text, began) in heads {
            let patient = crate::store::demographics::patient(&text)?;
            held.entry(person).or_default().push(
                Subject::from_patient(&patient, BTreeSet::new()).begun(record::began(began)?),
            );
        }
        for (person, merge, by_number) in joined {
            let subjects = held.remove(&person).unwrap_or_default();
            if (by_number && !agree(&subjects)) || may_be_of_two_children(&subjects) {
                found.push(Unconfirmed {
                    person,
                    records: subjects.len(),
                    merge,
                });
            }
        }
    }
}

/// Returns whether two of `subjects` are of two children of one birth, or one of the
/// two states a birth or a sex that is not read and may be of another child, as far as
/// the given name does not tell ([`conflict::named_alike`]).
fn may_be_of_two_children(subjects: &[Subject]) -> bool {
    let unread = |subject: &Subject| subject.multiple_birth == Some(MultipleBirth::Unread);
    subjects.iter().enumerate().any(|(index, one)| {
        subjects.iter().skip(index + 1).any(|other| {
            conflict::twins(one, other)
                || conflict::gender_unread(one, other)
                || ((unread(one) || unread(other)) && !conflict::named_alike(one, other))
        })
    })
}

/// Returns whether each of `subjects` agrees with another one on enough to be
/// linked alone, and that one with the next, until all are reached.
fn agree(subjects: &[Subject]) -> bool {
    let mut apart: Vec<&Subject> = subjects.iter().collect();
    let Some(first) = apart.pop() else {
        return true;
    };
    let mut reached = vec![first];
    while let Some(from) = reached.pop() {
        let (alike, others): (Vec<&Subject>, Vec<&Subject>) = apart
            .into_iter()
            .partition(|subject| conflict::may_link_alone(from, subject));
        reached.extend(alike);
        apart = others;
    }
    apart.is_empty()
}

#[cfg(test)]
mod tests {
    use super::{agree, may_be_of_two_children};
    use crate::matching::subject::{Birth, MultipleBirth, Name, Subject};

    /// A subject of the family names `families`, known as Ada.
    fn ada(families: &[&str]) -> Subject {
        Subject {
            names: families
                .iter()
                .map(|family| Name {
                    family: Some((*family).to_owned()),
                    given: vec![String::from("ada")],
                })
                .collect(),
            birth: Some(Birth {
                year: 1958,
                day: Some((3, 14)),
            }),
            ..Subject::default()
        }
    }

    #[test]
    fn records_of_one_name_agree_and_another_name_does_not() {
        assert!(agree(&[]));
        assert!(agree(&[ada(&["proefsma"])]));
        assert!(agree(&[ada(&["proefsma"]), ada(&["proefsma"])]));
        assert!(!agree(&[
            ada(&["proefsma"]),
            ada(&["proefsma"]),
            ada(&["voorbeeld"]),
        ]));
    }

    #[test]
    fn a_record_of_both_names_brings_the_two_together() {
        assert!(agree(&[
            ada(&["proefsma"]),
            ada(&["voorbeeld"]),
            ada(&["voorbeeld", "proefsma"]),
        ]));
    }

    #[test]
    fn a_record_without_an_order_does_not_hide_two_children() {
        let born = |order| Subject {
            multiple_birth: Some(MultipleBirth::Order(order)),
            ..ada(&["proefsma"])
        };
        let three = [born(1), ada(&["proefsma"]), born(2)];
        assert!(agree(&three), "each agrees with the one that states none");
        assert!(may_be_of_two_children(&three));
        let one = [born(1), ada(&["proefsma"]), born(1)];
        assert!(!may_be_of_two_children(&one));
    }

    #[test]
    fn a_birth_or_a_sex_that_is_not_read_is_listed_beside_another_record() {
        let unnamed = || Subject {
            stand_in: true,
            ..ada(&["proefsma"])
        };
        let unread = Subject {
            multiple_birth: Some(MultipleBirth::Unread),
            ..unnamed()
        };
        assert!(!may_be_of_two_children(std::slice::from_ref(&unread)));
        assert!(!may_be_of_two_children(&[
            ada(&["proefsma"]),
            unread.clone()
        ]));
        assert!(may_be_of_two_children(&[unnamed(), unread]));
        let sex = |gender: Option<&str>| Subject {
            gender: gender.map(str::to_owned),
            gender_unread: gender.is_none(),
            ..unnamed()
        };
        assert!(may_be_of_two_children(&[sex(None), sex(Some("female"))]));
        assert!(!may_be_of_two_children(&[sex(None), unnamed()]));
    }

    #[test]
    fn two_records_that_state_nothing_do_not_agree() {
        assert!(!agree(&[Subject::default(), Subject::default()]));
    }
}
