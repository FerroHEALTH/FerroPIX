// SPDX-FileCopyrightText: Cadasto B.V.
// SPDX-License-Identifier: BUSL-1.1

//! The blocking keys: a pair is scored only when it shares one.
//!
//! The phonetic key and `(postal code, birth date)` are keys the store
//! keeps, indexed, for each record's head, and an identifier shared across
//! domains is found through the identifiers each version carries
//! (`docs/architecture.md` §5.2). The phonetic key is the birth year and
//! American Soundex over the last word of the family name, so a Dutch prefix
//! (`van`, `de`, `van der`) does not decide the block, narrowed by the birth
//! month or the initial of the first given name (#1021). No specification
//! governs the keys: our own design.

use std::fmt;

use crate::matching::subject::Subject;

/// The length of a Soundex code: a letter and three digits.
const SOUNDEX_LEN: usize = 4;

/// A subject's phonetic key: its block, `birth year|Soundex`, and the birth
/// month and given-name initial that narrow it.
///
/// Two keys are shared when their blocks are equal and they agree on the
/// month or on the initial; a key that lacks its month or its initial is
/// shared with every key of its block, so a part a record does not state
/// never parts it from a record that does. `Debug` shows which parts are
/// present, never a value.
#[derive(Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct Phonetic {
    block: String,
    month: Option<u8>,
    initial: Option<char>,
}

impl Phonetic {
    /// Returns the block, `birth year|Soundex`.
    #[must_use]
    pub fn block(&self) -> &str {
        &self.block
    }

    /// Returns the birth month, as the store keeps it.
    #[must_use]
    pub fn month(&self) -> Option<i16> {
        self.month.map(i16::from)
    }

    /// Returns the initial of the first given name, as the store keeps it.
    #[must_use]
    pub fn initial(&self) -> Option<String> {
        self.initial.map(String::from)
    }

    /// Returns whether the key states both its month and its initial, so a
    /// read narrows its block by them; a key that lacks one reads its whole
    /// block.
    #[must_use]
    pub const fn is_narrow(&self) -> bool {
        self.month.is_some() && self.initial.is_some()
    }

    /// Returns whether `self` and `other` put a pair in one block.
    #[must_use]
    pub fn shares(&self, other: &Self) -> bool {
        self.block == other.block
            && match (self.month, other.month, self.initial, other.initial) {
                (Some(a), Some(b), Some(x), Some(y)) => a == b || x == y,
                _ => true,
            }
    }
}

impl fmt::Debug for Phonetic {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Phonetic")
            .field("month", &self.month.is_some())
            .field("initial", &self.initial.is_some())
            .finish_non_exhaustive()
    }
}

/// Returns the phonetic key of `subject`, or `None` when it states no birth
/// year or no family name with a letter.
#[must_use]
pub fn phonetic_key(subject: &Subject) -> Option<Phonetic> {
    let birth = subject.birth?;
    let last = subject.family()?.rsplit(' ').next()?;
    Some(Phonetic {
        block: format!("{:04}|{}", birth.year, soundex(last)?),
        month: birth.day.map(|(month, _)| month),
        initial: subject
            .names
            .iter()
            .find_map(|name| name.given.first())
            .and_then(|given| given.chars().next()),
    })
}

/// Returns the `(postal code, birth date)` key of `subject`, or `None` when
/// it states no postal code or no full birth date.
#[must_use]
pub fn postal_key(subject: &Subject) -> Option<String> {
    let postal = subject.postal_codes.first()?;
    let date = subject.birth?.digits()?;
    Some(format!("{postal}|{date}"))
}

/// Returns the American Soundex code of `word`'s ASCII letters, or `None`
/// when it holds none.
///
/// The first letter is kept; each later consonant is coded `b f p v` 1,
/// `c g j k q s x z` 2, `d t` 3, `l` 4, `m n` 5, `r` 6; a code equal to the
/// one before it, or separated from it only by `h` or `w`, is dropped;
/// vowels are dropped and separate equal codes; the result is padded with
/// `0` to four characters (the rules the U.S. National Archives publish,
/// <https://www.archives.gov/research/census/soundex>).
#[must_use]
pub fn soundex(word: &str) -> Option<String> {
    let mut letters = word
        .chars()
        .filter(char::is_ascii_alphabetic)
        .map(|c| c.to_ascii_lowercase());
    let first = letters.next()?;
    let mut code = String::with_capacity(SOUNDEX_LEN);
    code.push(first.to_ascii_uppercase());
    let mut previous = digit(first);
    for letter in letters {
        if code.len() == SOUNDEX_LEN {
            break;
        }
        match digit(letter) {
            Some(d) if Some(d) != previous => {
                code.push(d);
                previous = Some(d);
            }
            Some(_) => {}
            None if matches!(letter, 'h' | 'w') => {}
            None => previous = None,
        }
    }
    while code.len() < SOUNDEX_LEN {
        code.push('0');
    }
    Some(code)
}

/// The Soundex digit of a consonant, `None` for a vowel, `h`, `w` and `y`.
const fn digit(letter: char) -> Option<char> {
    match letter {
        'b' | 'f' | 'p' | 'v' => Some('1'),
        'c' | 'g' | 'j' | 'k' | 'q' | 's' | 'x' | 'z' => Some('2'),
        'd' | 't' => Some('3'),
        'l' => Some('4'),
        'm' | 'n' => Some('5'),
        'r' => Some('6'),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use ferropix_testkit::synthetic::FAMILY_NAMES;

    use super::{phonetic_key, postal_key, soundex};
    use crate::matching::subject::{Birth, Name, Subject};

    #[test]
    fn soundex_follows_the_archives_rules() {
        for (word, code) in [
            ("robert", "R163"),
            ("rupert", "R163"),
            ("rubin", "R150"),
            ("ashcraft", "A261"),
            ("tymczak", "T522"),
            ("pfister", "P236"),
            ("honeyman", "H555"),
        ] {
            assert_eq!(Some(String::from(code)), soundex(word), "{word}");
        }
        assert_eq!(None, soundex("123"));
    }

    #[test]
    fn the_keys_read_the_year_the_last_family_word_the_month_the_initial_the_postal_code_and_the_date()
     {
        let family = FAMILY_NAMES[0].to_lowercase();
        let subject = Subject {
            names: vec![
                Name {
                    family: Some(format!("van der {family}")),
                    given: Vec::new(),
                },
                Name {
                    family: None,
                    given: vec![String::from("ada"), String::from("bo")],
                },
            ],
            birth: Some(Birth {
                year: 1958,
                day: Some((3, 14)),
            }),
            postal_codes: vec![String::from("1234AB")],
            ..Subject::default()
        };
        let key = phonetic_key(&subject).unwrap();
        assert_eq!(format!("1958|{}", soundex(&family).unwrap()), key.block());
        assert_eq!(Some(3), key.month());
        assert_eq!(Some(String::from("a")), key.initial());
        assert!(key.is_narrow());
        assert_eq!(Some(String::from("1234AB|19580314")), postal_key(&subject));
        assert_eq!(None, postal_key(&Subject::default()));
        assert_eq!(None, phonetic_key(&Subject::default()));
    }

    #[test]
    fn two_keys_are_shared_by_their_block_and_the_month_or_the_initial() {
        let key = |year: u16, day: Option<(u8, u8)>, given: &[&str]| {
            phonetic_key(&Subject {
                names: vec![Name {
                    family: Some(FAMILY_NAMES[0].to_lowercase()),
                    given: given.iter().map(|g| (*g).to_owned()).collect(),
                }],
                birth: Some(Birth { year, day }),
                ..Subject::default()
            })
            .unwrap()
        };
        let base = key(1958, Some((3, 14)), &["ada"]);
        let shared = [
            key(1958, Some((3, 1)), &["bram"]),
            key(1958, Some((7, 14)), &["anna"]),
            key(1958, None, &["bram"]),
            key(1958, Some((7, 14)), &[]),
        ];
        for other in &shared {
            assert!(base.shares(other) && other.shares(&base), "{other:?}");
        }
        assert!(base.shares(&base));
        for other in [
            key(1958, Some((7, 14)), &["bram"]),
            key(1959, Some((3, 14)), &["ada"]),
        ] {
            assert!(!base.shares(&other) && !other.shares(&base));
        }
    }
}
