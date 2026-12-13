// SPDX-FileCopyrightText: Cadasto B.V.
// SPDX-License-Identifier: BUSL-1.1

//! A labelled corpus of true pairs: two `Patient` documents of one person,
//! the second carrying one kind of variation a register meets, for the
//! blocking keys' recall by kind (#1021).
//!
//! Each pair starts from a synthetic person with every field the keys read:
//! one of the invented family and given names, a birth date to the day
//! whose day differs from its month and is at most 12 (so the two can be
//! swapped), and a postal code. The second document changes what its
//! [`Variation`] names and nothing else, and neither carries an identifier,
//! so only the demographic keys can put the pair in one block. No
//! specification governs the corpus: our own design.

use crate::synthetic::{FAMILY_NAMES, GIVEN_NAMES};

/// What the second document of a pair changes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Variation {
    /// Nothing: the same document twice.
    Copy,
    /// The family name's last letter typed twice.
    FamilyLastLetterDoubled,
    /// Every vowel of the family name replaced.
    FamilyVowelsChanged,
    /// The family name's second letter left out.
    FamilySecondLetterDropped,
    /// The given name written as its initial.
    GivenAsInitial,
    /// Another given name, of another initial: a nickname or a second name.
    GivenOther,
    /// No given name.
    GivenAbsent,
    /// The day of birth one off.
    BirthDayMistyped,
    /// The month of birth one off.
    BirthMonthMistyped,
    /// The day and the month of birth swapped.
    BirthDayAndMonthSwapped,
    /// The year of birth one off.
    BirthYearMistyped,
    /// The birth date stated to the year alone.
    BirthYearOnly,
    /// Another postal code.
    Moved,
    /// Another postal code and another given name.
    MovedGivenOther,
    /// Another postal code and the month of birth one off.
    MovedBirthMonthMistyped,
    /// The month of birth one off and another given name, of another
    /// initial.
    BirthMonthMistypedGivenOther,
}

impl Variation {
    /// Every variation, in declaration order.
    pub const ALL: [Self; 16] = [
        Self::Copy,
        Self::FamilyLastLetterDoubled,
        Self::FamilyVowelsChanged,
        Self::FamilySecondLetterDropped,
        Self::GivenAsInitial,
        Self::GivenOther,
        Self::GivenAbsent,
        Self::BirthDayMistyped,
        Self::BirthMonthMistyped,
        Self::BirthDayAndMonthSwapped,
        Self::BirthYearMistyped,
        Self::BirthYearOnly,
        Self::Moved,
        Self::MovedGivenOther,
        Self::MovedBirthMonthMistyped,
        Self::BirthMonthMistypedGivenOther,
    ];
}

/// Two documents of one person.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TruePair {
    /// What the second document changes.
    pub variation: Variation,
    /// The first document, a FHIR R4 `Patient` in JSON.
    pub first: String,
    /// The second document.
    pub second: String,
}

/// One synthetic person as a document states it.
#[derive(Debug, Clone)]
struct Person {
    family: String,
    given: Option<String>,
    year: u16,
    month_day: Option<(u8, u8)>,
    postal: String,
    /// Another given name, of another initial.
    other_given: &'static str,
}

/// The names of the persons in order: the family name, the given name and
/// the next given name, whose initial differs since the initials of
/// [`GIVEN_NAMES`] are distinct; the family name turns fastest.
fn names() -> impl Iterator<Item = (&'static str, &'static str, &'static str)> {
    GIVEN_NAMES
        .iter()
        .zip(GIVEN_NAMES.iter().cycle().skip(1))
        .flat_map(|(given, other)| {
            FAMILY_NAMES
                .iter()
                .map(move |family| (*family, *given, *other))
        })
        .cycle()
}

impl Person {
    /// The person at `index`, of the names `names`.
    fn at(
        index: u16,
        (family, given, other_given): (&'static str, &'static str, &'static str),
    ) -> Self {
        let [month, _] = (index % 12 + 1).to_le_bytes();
        Self {
            family: family.to_owned(),
            given: Some(given.to_owned()),
            year: 1930 + index % 70,
            month_day: Some((month, month % 12 + 1)),
            postal: format!("{:04}AB", 1000 + index % 9000),
            other_given,
        }
    }

    /// The document of the person.
    fn document(&self) -> String {
        let given = self
            .given
            .as_ref()
            .map_or_else(String::new, |given| format!(r#","given":["{given}"]"#));
        let date = self.month_day.map_or_else(
            || format!("{:04}", self.year),
            |(month, day)| format!("{:04}-{month:02}-{day:02}", self.year),
        );
        format!(
            r#"{{"resourceType":"Patient","name":[{{"family":"{}"{given}}}],"birthDate":"{date}","address":[{{"postalCode":"{}"}}]}}"#,
            self.family, self.postal
        )
    }

    /// The person at `index` with `variation` applied.
    fn varied(&self, variation: Variation, index: u16) -> Self {
        let mut out = self.clone();
        let other_given = self.other_given;
        let other_postal = format!("{:04}ZX", 1000 + (index + 4500) % 9000);
        let next_month = |person: &mut Self| {
            person.month_day = person.month_day.map(|(month, day)| (month % 12 + 1, day));
        };
        match variation {
            Variation::Copy => {}
            Variation::FamilyLastLetterDoubled => {
                if let Some(last) = out.family.chars().last() {
                    out.family.push(last);
                }
            }
            Variation::FamilyVowelsChanged => {
                out.family = out
                    .family
                    .chars()
                    .map(|c| if "aeiou".contains(c) { 'y' } else { c })
                    .collect();
            }
            Variation::FamilySecondLetterDropped => {
                out.family = out
                    .family
                    .chars()
                    .enumerate()
                    .filter(|(at, _)| *at != 1)
                    .map(|(_, c)| c)
                    .collect();
            }
            Variation::GivenAsInitial => {
                out.given = out
                    .given
                    .and_then(|given| given.chars().next())
                    .map(String::from);
            }
            Variation::GivenOther => out.given = Some(other_given.to_owned()),
            Variation::GivenAbsent => out.given = None,
            Variation::BirthDayMistyped => {
                out.month_day = out.month_day.map(|(month, day)| (month, day % 28 + 1));
            }
            Variation::BirthMonthMistyped => next_month(&mut out),
            Variation::BirthDayAndMonthSwapped => {
                out.month_day = out.month_day.map(|(month, day)| (day, month));
            }
            Variation::BirthYearMistyped => out.year += 1,
            Variation::BirthYearOnly => out.month_day = None,
            Variation::Moved => out.postal = other_postal,
            Variation::MovedGivenOther => {
                out.postal = other_postal;
                out.given = Some(other_given.to_owned());
            }
            Variation::MovedBirthMonthMistyped => {
                out.postal = other_postal;
                next_month(&mut out);
            }
            Variation::BirthMonthMistypedGivenOther => {
                next_month(&mut out);
                out.given = Some(other_given.to_owned());
            }
        }
        out
    }
}

/// Returns `per_variation` true pairs of every [`Variation`], the persons
/// the same for each variation.
///
/// # Examples
///
/// ```
/// use ferropix_testkit::duplicates::{Variation, true_pairs};
///
/// let pairs = true_pairs(3);
/// assert_eq!(3 * Variation::ALL.len(), pairs.len());
/// for pair in &pairs {
///     assert_eq!(pair.variation == Variation::Copy, pair.first == pair.second);
/// }
/// ```
#[must_use]
pub fn true_pairs(per_variation: u16) -> Vec<TruePair> {
    let mut pairs = Vec::with_capacity(usize::from(per_variation) * Variation::ALL.len());
    for variation in Variation::ALL {
        for (index, names) in (0..per_variation).zip(names()) {
            let person = Person::at(index, names);
            pairs.push(TruePair {
                variation,
                first: person.document(),
                second: person.varied(variation, index).document(),
            });
        }
    }
    pairs
}
