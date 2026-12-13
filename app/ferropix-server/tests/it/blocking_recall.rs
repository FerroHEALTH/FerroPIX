// SPDX-FileCopyrightText: Cadasto B.V.
// SPDX-License-Identifier: BUSL-1.1

//! The blocking keys' recall over the testkit's labelled true pairs, by kind
//! of variation (#1021): the phonetic key narrowed by the birth month or the
//! given-name initial keeps every kind the whole `(birth year, Soundex)`
//! block kept, except a pair whose month and initial both differ, which is
//! listed here by name. The whole block is restated below as the rule it
//! replaced, so the comparison holds whatever the rule becomes.

use std::collections::{BTreeMap, BTreeSet};

use ferropix_server::matching::blocking::{phonetic_key, postal_key};
use ferropix_server::matching::subject::Subject;
use ferropix_server::store::demographics;
use ferropix_testkit::duplicates::{Variation, true_pairs};

/// The pairs of each variation the test draws.
const PER_VARIATION: u16 = 200;

/// The only variation the narrowed key loses that the whole block kept: a
/// mistyped month together with another given name, of another initial.
const LOST: [Variation; 1] = [Variation::BirthMonthMistypedGivenOther];

/// The subject of the `Patient` `text`.
pub(crate) fn subject(text: &str) -> Subject {
    Subject::from_patient(&demographics::patient(text).unwrap(), BTreeSet::new())
}

/// Whether the keys put `a` and `b` in one block under the whole
/// `(birth year, Soundex)` block, the rule before #1021.
pub(crate) fn blocked_whole(a: &Subject, b: &Subject) -> bool {
    let block = |s: &Subject| phonetic_key(s).map(|key| key.block().to_owned());
    postal(a, b) || (block(a).is_some() && block(a) == block(b))
}

/// Whether the keys put `a` and `b` in one block under the phonetic key
/// narrowed by the month or the initial.
pub(crate) fn blocked_narrow(a: &Subject, b: &Subject) -> bool {
    postal(a, b)
        || phonetic_key(a)
            .zip(phonetic_key(b))
            .is_some_and(|(a, b)| a.shares(&b))
}

/// Whether `a` and `b` share a `(postal code, birth date)` key.
fn postal(a: &Subject, b: &Subject) -> bool {
    postal_key(a).is_some() && postal_key(a) == postal_key(b)
}

/// The share of each variation's pairs, in percent, that `blocked` puts in
/// one block.
fn recall(blocked: fn(&Subject, &Subject) -> bool) -> BTreeMap<Variation, u32> {
    let mut kept: BTreeMap<Variation, (u32, u32)> = BTreeMap::new();
    for pair in true_pairs(PER_VARIATION) {
        let entry = kept.entry(pair.variation).or_default();
        entry.0 += u32::from(blocked(&subject(&pair.first), &subject(&pair.second)));
        entry.1 += 1;
    }
    kept.into_iter()
        .map(|(variation, (kept, all))| (variation, (kept * 100).div_euclid(all)))
        .collect()
}

#[test]
fn the_narrowed_key_keeps_every_kind_of_true_pair_the_whole_block_kept_but_one() {
    let whole = recall(blocked_whole);
    let narrow = recall(blocked_narrow);
    assert_eq!(Variation::ALL.len(), whole.len());
    for variation in Variation::ALL {
        let (before, after) = (whole[&variation], narrow[&variation]);
        if LOST.contains(&variation) {
            assert_eq!(
                (100, 0),
                (before, after),
                "{variation:?} is the kind the narrowed key gives up"
            );
        } else {
            assert_eq!(before, after, "{variation:?} keeps its recall");
        }
    }
}

#[test]
fn the_recall_of_each_kind_is_pinned() {
    let narrow = recall(blocked_narrow);
    for variation in Variation::ALL {
        let expected = match variation {
            Variation::BirthYearMistyped | Variation::BirthMonthMistypedGivenOther => 0,
            _ => 100,
        };
        assert_eq!(expected, narrow[&variation], "{variation:?}");
    }
}
