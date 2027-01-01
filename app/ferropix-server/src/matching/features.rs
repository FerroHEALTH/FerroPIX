// SPDX-FileCopyrightText: Cadasto B.V.
// SPDX-License-Identifier: BUSL-1.1

//! The scoring features a record's head keeps beside its blocking keys.
//!
//! A head's features are the [`Subject`] its version's demographics give,
//! without the local identifiers (a domain's kind can change, so they are
//! read from the identifiers the version carries), written in the packed
//! layout below by the statement that moves the head. A candidate is scored
//! from its features, so no candidate's demographics are read or parsed into
//! a `Patient`. [`FEATURES_VERSION`] names the layout and the normalisation
//! the features were written under; a head written under another one is
//! refilled when the store starts, and a read never scores it. No
//! specification governs the features: our own design
//! (`docs/architecture.md` §5.2).
//!
//! The layout reads in one pass with no parser (#1078). It opens with what the
//! subject states of a multiple birth in three bytes, a tag (`0` for nothing, `1`
//! for a single birth, `2` for a multiple one, `3` for a place in it, `4` for one
//! stated that is not read) with three bits beside it (`128` when the first given name
//! may be a stand-in, `64` when a gender is stated that is not read, `32` when a name no
//! longer in use has another first given name than the one that leads), and that
//! place as a little-endian `u16`, so a statement reads it off the front. Each field
//! follows in the order of [`Subject`]'s fields: a list is a count byte and its
//! items, an optional value a presence byte and the value, a text a
//! little-endian `u16` length and its UTF-8 bytes. A name is a presence byte
//! for its family name, the name and its given names; the birth date a tag
//! byte, `0` for none, `1` for a year, `2` for a year with its month and day,
//! the year a little-endian `u16` and the month and the day a byte each; an
//! address the list of its words in order. Nothing follows the last field.

use std::collections::BTreeSet;

use crate::matching::subject::{Birth, IdentifierKey, MultipleBirth, Name, Subject};

/// The version of the features' form and of the normalisation behind them,
/// raised by every change that alters what [`encode`] writes for a
/// `Patient`, the blocking keys included.
pub const FEATURES_VERSION: i16 = 6;

/// The birth date tag of a subject with none.
const NO_BIRTH: u8 = 0;

/// The birth date tag of a date stated to the year.
const BIRTH_YEAR: u8 = 1;

/// The birth date tag of a date stated to the day.
const BIRTH_DAY: u8 = 2;

/// The bit of the first byte of a subject whose first given name may be a stand-in.
const STAND_IN: u8 = 0x80;

/// The bit of the first byte of a subject whose Source stated a gender that is not read.
const GENDER_UNREAD: u8 = 0x40;

/// The bit of the first byte of a subject one of whose names is no longer in use and has
/// another first given name ([`Subject::renamed`]).
const RENAMED: u8 = 0x20;

/// The bits of the first byte beside the tag.
const FLAGS: u8 = STAND_IN | GENDER_UNREAD | RENAMED;

/// Returns the features of `subject`, its local identifiers left out.
///
/// # Errors
/// Returns [`FeaturesError::Unwritable`] when a list holds more than 255
/// items or a text more than 65,535 bytes, which the layout cannot count.
pub fn encode(subject: &Subject) -> Result<Vec<u8>, FeaturesError> {
    let mut out = Vec::with_capacity(128);
    let Subject {
        multiple_birth,
        names,
        stand_in,
        renamed,
        placeholders: _,
        once: _,
        birth,
        birth_month: _,
        gender,
        gender_unread,
        postal_codes,
        addresses,
        telephones,
        emails,
        mothers_maiden_name,
        local_identifiers: _,
    } = subject;
    let (tag, order) = match multiple_birth {
        None => (0, 0),
        Some(MultipleBirth::Single) => (1, 0),
        Some(MultipleBirth::Several) => (2, 0),
        Some(MultipleBirth::Order(order)) => (3, *order),
        Some(MultipleBirth::Unread) => (4, 0),
    };
    let bit = |set: bool, bit: u8| if set { bit } else { 0 };
    out.push(
        tag | bit(*stand_in, STAND_IN)
            | bit(*gender_unread, GENDER_UNREAD)
            | bit(*renamed, RENAMED),
    );
    out.extend_from_slice(&order.to_le_bytes());
    count(&mut out, names.len())?;
    for Name { family, given } in names {
        optional(&mut out, family.as_deref())?;
        texts(&mut out, given)?;
    }
    match birth {
        None => out.push(NO_BIRTH),
        Some(Birth { year, day: None }) => {
            out.push(BIRTH_YEAR);
            out.extend_from_slice(&year.to_le_bytes());
        }
        Some(Birth {
            year,
            day: Some((month, day)),
        }) => {
            out.push(BIRTH_DAY);
            out.extend_from_slice(&year.to_le_bytes());
            out.extend_from_slice(&[*month, *day]);
        }
    }
    optional(&mut out, gender.as_deref())?;
    texts(&mut out, postal_codes)?;
    count(&mut out, addresses.len())?;
    for words in addresses {
        texts(&mut out, words)?;
    }
    texts(&mut out, telephones)?;
    texts(&mut out, emails)?;
    optional(&mut out, mothers_maiden_name.as_deref())?;
    Ok(out)
}

/// Reads the multiple births off the fronts `packed`, the first three bytes of
/// each of several features, leaving out those that state none.
///
/// # Errors
/// Returns [`FeaturesError::Malformed`] when they do not read whole.
pub fn multiple_births(packed: &[u8]) -> Result<Vec<MultipleBirth>, FeaturesError> {
    let mut reader = Reader(packed);
    let mut found = Vec::new();
    while !reader.0.is_empty() {
        found.extend(reader.multiple_birth()?.0);
    }
    Ok(found)
}

/// Reads the features `versioned`, behind the two bytes of the version they were written under.
///
/// # Errors
/// Returns what [`decode_into`] returns.
pub fn decode_versioned(versioned: &[u8]) -> Result<Subject, FeaturesError> {
    let (version, features) = versioned
        .split_first_chunk::<2>()
        .ok_or(FeaturesError::Malformed)?;
    let version = Some(i16::from_be_bytes(*version));
    decode(Some(features), version, BTreeSet::new())
}

/// Writes the count of a list.
fn count(out: &mut Vec<u8>, len: usize) -> Result<(), FeaturesError> {
    out.push(u8::try_from(len).map_err(|_long| FeaturesError::Unwritable)?);
    Ok(())
}

/// Writes one text.
fn text(out: &mut Vec<u8>, value: &str) -> Result<(), FeaturesError> {
    let len = u16::try_from(value.len()).map_err(|_long| FeaturesError::Unwritable)?;
    out.extend_from_slice(&len.to_le_bytes());
    out.extend_from_slice(value.as_bytes());
    Ok(())
}

/// Writes a list of texts.
fn texts<'v>(
    out: &mut Vec<u8>,
    values: impl IntoIterator<Item = &'v String, IntoIter: ExactSizeIterator>,
) -> Result<(), FeaturesError> {
    let values = values.into_iter();
    count(out, values.len())?;
    for value in values {
        text(out, value)?;
    }
    Ok(())
}

/// Writes an optional text.
fn optional(out: &mut Vec<u8>, value: Option<&str>) -> Result<(), FeaturesError> {
    match value {
        None => out.push(0),
        Some(value) => {
            out.push(1);
            text(out, value)?;
        }
    }
    Ok(())
}

/// Reads the features `features`, written under `version`, into the subject
/// with `local` its local identifiers.
///
/// # Errors
/// Returns what [`decode_into`] returns.
pub fn decode(
    features: Option<&[u8]>,
    version: Option<i16>,
    local: BTreeSet<IdentifierKey>,
) -> Result<Subject, FeaturesError> {
    let mut subject = Subject {
        local_identifiers: local,
        ..Subject::default()
    };
    decode_into(&mut subject, features, version)?;
    Ok(subject)
}

/// Reads the features `features`, written under `version`, into `subject`,
/// keeping its local identifiers and reusing the room its texts and lists
/// hold, so a subject read over and over allocates only to grow.
///
/// # Errors
/// Returns [`FeaturesError::Stale`] when the head holds no features or holds
/// features of another version than [`FEATURES_VERSION`], and
/// [`FeaturesError::Malformed`] when they do not read whole. `subject` is
/// then partly read.
pub fn decode_into(
    subject: &mut Subject,
    features: Option<&[u8]>,
    version: Option<i16>,
) -> Result<(), FeaturesError> {
    let (Some(features), Some(FEATURES_VERSION)) = (features, version) else {
        return Err(FeaturesError::Stale { found: version });
    };
    let mut reader = Reader(features);
    let flags;
    (subject.multiple_birth, flags) = reader.multiple_birth()?;
    subject.stand_in = flags & STAND_IN != 0;
    subject.renamed = flags & RENAMED != 0;
    subject.gender_unread = flags & GENDER_UNREAD != 0;
    let n = usize::from(reader.byte()?);
    subject.names.truncate(n);
    for at in 0..n {
        if let Some(name) = subject.names.get_mut(at) {
            reader.optional(&mut name.family)?;
            reader.texts(&mut name.given)?;
        } else {
            let mut name = Name::default();
            reader.optional(&mut name.family)?;
            reader.texts(&mut name.given)?;
            subject.names.push(name);
        }
    }
    subject.birth = reader.birth()?;
    reader.optional(&mut subject.gender)?;
    reader.texts(&mut subject.postal_codes)?;
    let n = usize::from(reader.byte()?);
    subject.addresses.truncate(n);
    for at in 0..n {
        if let Some(words) = subject.addresses.get_mut(at) {
            reader.words(words)?;
        } else {
            let mut words = BTreeSet::new();
            reader.words(&mut words)?;
            subject.addresses.push(words);
        }
    }
    reader.texts(&mut subject.telephones)?;
    reader.texts(&mut subject.emails)?;
    reader.optional(&mut subject.mothers_maiden_name)?;
    if reader.0.is_empty() {
        Ok(())
    } else {
        Err(FeaturesError::Malformed)
    }
}

/// What a message changes of the birth date of a record, as its Source is told.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Born {
    /// Nothing, or another day of one year alone.
    #[default]
    Kept,
    /// The birth year is another one or is left out now, or the date is another one and so is
    /// the given name.
    Changed,
    /// The date is another one, and so is the family name.
    WithFamily,
}

/// Whether a message is of another patient than the one a record holds.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, PartialOrd, Ord)]
pub enum Another {
    /// Nothing says so.
    #[default]
    No,
    /// The one held had no name of their own and an estimated birth date, and both are adults.
    Estimated,
    /// The one held had no name of their own, and the one of the message is born at another
    /// time or states another sex.
    Unnamed,
    /// The birth dates differ and no first given name of one is a first given name of the other or
    /// its beginning, as an initial is.
    Yes,
}

/// What a message changes of who the patient of a record is.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Changed {
    /// Whether the first given name is another one, or is left out now.
    pub given: bool,
    /// What is told of the birth date.
    pub born: Born,
    /// Whether the two are different patients.
    pub another: Another,
    /// Whether the birth date or the first given name is one that the two do not share. Each alone
    /// can be a correction, and says more beside another number of a person.
    pub differs: bool,
}

impl Changed {
    /// Whether the message changes who the patient is, as its Source is told.
    #[must_use]
    pub const fn any(self) -> bool {
        self.given || !matches!(self.born, Born::Kept)
    }
}

/// Returns what `fed` changes of `features`, those of a record's head. `month` is the one its
/// birth date is stated to ([`year_alone`]).
///
/// No one correction changes both the given name and the birth date, so a message that
/// does is of [`Changed::another`] patient. Each of the two alone may be corrected, and a
/// family name alone says nothing, since a marriage changes one: with another birth date it
/// is told ([`Born::WithFamily`]). Two dates differ in what both state. A sex both state alike says nothing either. Nobody is another patient where one
/// states no given name or no birth date. A second name or an initial behind the
/// first says nothing, since many have it (#1447). A given name is [`Changed::given`] only when the
/// message lists the former one no more, as an initial that is written out is, and a name
/// or a date the head did not state is no change. No specification governs the rule: our
/// own design.
///
/// It copies nothing, so a revision allocates nothing for it.
///
/// # Errors
/// Returns [`FeaturesError::Malformed`] when the features do not read whole.
pub fn changed(
    features: &[u8],
    fed: &Subject,
    month: Option<u8>,
) -> Result<Changed, FeaturesError> {
    let mut reader = Reader(features);
    reader.multiple_birth()?;
    let firsts = || fed.names.iter().filter_map(|name| name.given.first());
    let family = |held: &str| {
        fed.names
            .iter()
            .any(|name| name.family.as_deref() == Some(held))
    };
    let (mut named, mut kept, mut shared) = (false, false, false);
    let (mut titled, mut stays) = (false, false);
    for _ in 0..reader.byte()? {
        if reader.byte()? != 0 {
            titled = true;
            stays |= family(reader.text()?);
        }
        for at in 0..reader.byte()? {
            let held = reader.text()?;
            named = true;
            if at == 0 {
                kept |= firsts().any(|given| given == held);
                shared |= firsts().any(|given| one_name(given, held));
            }
        }
    }
    let held = reader.birth()?;
    let year = held.map(|birth| birth.year);
    let fed_year = fed.birth.map(|birth| birth.year);
    let other = held
        .zip(fed.birth)
        .is_some_and(|(held, now)| other_date((held, month), (now, fed.birth_month)));
    let given_changed = named && !kept;
    let year_changed = year.is_some() && year != fed_year;
    let born = if other && titled && !stays {
        Born::WithFamily
    } else if year_changed || (other && given_changed) {
        Born::Changed
    } else {
        Born::Kept
    };
    let renamed = named && !shared && firsts().next().is_some();
    Ok(Changed {
        given: given_changed,
        born,
        differs: other || renamed,
        another: if other && renamed {
            Another::Yes
        } else {
            Another::No
        },
    })
}

/// Returns what the first given name `given` is compared by: of initials written together, as
/// the "J.M." of Johannes Maria, the first one, and any other as it is.
#[must_use]
pub fn leading(given: &str) -> &str {
    let mut words = given.split(' ');
    match words.next() {
        Some(first) if given.split(' ').all(|word| word.chars().nth(1).is_none()) => first,
        _ => given,
    }
}

/// Whether the first given names `a` and `b` can be one: the same, or one the beginning of the
/// other, as an initial is.
#[must_use]
pub fn one_name(a: &str, b: &str) -> bool {
    let (a, b) = (leading(a), leading(b));
    a.starts_with(b) || b.starts_with(a)
}

/// Whether the birth dates `held` and `fed` state differ in what both state.
#[must_use]
pub fn born_apart(held: &Subject, fed: &Subject) -> bool {
    let dates = held.birth.zip(fed.birth);
    dates.is_some_and(|(was, is)| other_date((was, held.birth_month), (is, fed.birth_month)))
}

/// Whether the birth dates `a` and `b` differ in what both state, each beside the month of
/// one stated to the month.
fn other_date(a: (Birth, Option<u8>), b: (Birth, Option<u8>)) -> bool {
    let differ = |a: Option<u8>, b: Option<u8>| a.zip(b).is_some_and(|(a, b)| a != b);
    let month =
        |(birth, month): (Birth, Option<u8>)| birth.day.map_or(month, |(month, _)| Some(month));
    let day = |(birth, _): (Birth, Option<u8>)| birth.day.map(|(_, day)| day);
    a.0.year != b.0.year || differ(month(a), month(b)) || differ(day(a), day(b))
}

/// Whether `features` hold the year of a birth date alone, that `fed` states the same year of
/// and more: the month of the first, if it states one, then tells whether the two differ.
///
/// # Errors
/// Returns [`FeaturesError::Malformed`] when the features do not read whole.
pub fn year_alone(features: &[u8], fed: &Subject) -> Result<bool, FeaturesError> {
    let Some(now) = fed
        .birth
        .filter(|now| now.day.is_some() || fed.birth_month.is_some())
    else {
        return Ok(false);
    };
    let mut reader = Reader(features);
    reader.multiple_birth()?;
    for _ in 0..reader.byte()? {
        if reader.byte()? != 0 {
            reader.text()?;
        }
        for _ in 0..reader.byte()? {
            reader.text()?;
        }
    }
    let held = reader.birth()?;
    Ok(held.is_some_and(|held| held.day.is_none() && held.year == now.year))
}

/// The features not read yet.
struct Reader<'a>(&'a [u8]);

impl<'a> Reader<'a> {
    /// Takes the next `n` bytes.
    fn take(&mut self, n: usize) -> Result<&'a [u8], FeaturesError> {
        let (head, rest) = self.0.split_at_checked(n).ok_or(FeaturesError::Malformed)?;
        self.0 = rest;
        Ok(head)
    }

    /// Takes one byte.
    fn byte(&mut self) -> Result<u8, FeaturesError> {
        let (&first, rest) = self.0.split_first().ok_or(FeaturesError::Malformed)?;
        self.0 = rest;
        Ok(first)
    }

    /// Takes a little-endian `u16`.
    fn short(&mut self) -> Result<u16, FeaturesError> {
        let (bytes, rest) = self
            .0
            .split_first_chunk::<2>()
            .ok_or(FeaturesError::Malformed)?;
        self.0 = rest;
        Ok(u16::from_le_bytes(*bytes))
    }

    /// Takes what is stated of a multiple birth, with the bits beside its tag.
    fn multiple_birth(&mut self) -> Result<(Option<MultipleBirth>, u8), FeaturesError> {
        let first = self.byte()?;
        let birth = match (first & !FLAGS, self.short()?) {
            (0, 0) => None,
            (1, 0) => Some(MultipleBirth::Single),
            (2, 0) => Some(MultipleBirth::Several),
            (3, order) => Some(MultipleBirth::Order(order)),
            (4, 0) => Some(MultipleBirth::Unread),
            _ => return Err(FeaturesError::Malformed),
        };
        Ok((birth, first & FLAGS))
    }

    /// Takes the birth date.
    fn birth(&mut self) -> Result<Option<Birth>, FeaturesError> {
        let tag = self.byte()?;
        if tag == NO_BIRTH {
            return Ok(None);
        }
        let year = self.short()?;
        let day = match tag {
            BIRTH_YEAR => None,
            BIRTH_DAY => Some((self.byte()?, self.byte()?)),
            _ => return Err(FeaturesError::Malformed),
        };
        Ok(Some(Birth { year, day }))
    }

    /// Takes one text.
    fn text(&mut self) -> Result<&'a str, FeaturesError> {
        let len = self.short()?;
        let bytes = self.take(usize::from(len))?;
        std::str::from_utf8(bytes).map_err(|_utf8| FeaturesError::Malformed)
    }

    /// Takes an optional text into `slot`.
    fn optional(&mut self, slot: &mut Option<String>) -> Result<(), FeaturesError> {
        match self.byte()? {
            0 => *slot = None,
            1 => {
                let value = self.text()?;
                match slot {
                    Some(held) => value.clone_into(held),
                    None => *slot = Some(value.to_owned()),
                }
            }
            _ => return Err(FeaturesError::Malformed),
        }
        Ok(())
    }

    /// Takes a list of texts into `list`.
    fn texts(&mut self, list: &mut Vec<String>) -> Result<(), FeaturesError> {
        let n = usize::from(self.byte()?);
        list.truncate(n);
        for at in 0..n {
            let value = self.text()?;
            match list.get_mut(at) {
                Some(held) => value.clone_into(held),
                None => list.push(value.to_owned()),
            }
        }
        Ok(())
    }

    /// Takes the words of one address into `words`.
    fn words(&mut self, words: &mut BTreeSet<String>) -> Result<(), FeaturesError> {
        words.clear();
        for _ in 0..self.byte()? {
            words.insert(self.text()?.to_owned());
        }
        Ok(())
    }
}

/// Features that cannot be written or scored.
///
/// It carries neither the features nor the reader's position, which may
/// point at a value.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum FeaturesError {
    /// The head's features were written under another version, or not yet.
    #[error(
        "a record head holds scoring features of version {found:?}, and this server reads version {FEATURES_VERSION}; run db migrate"
    )]
    Stale {
        /// The version the head names, `None` when it holds none.
        found: Option<i16>,
    },
    /// The features do not read as a subject.
    #[error("a record head's scoring features do not read")]
    Malformed,
    /// The subject cannot be written.
    #[error("the scoring features cannot be written")]
    Unwritable,
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;

    use ferropix_testkit::synthetic::{FAMILY_NAMES, GIVEN_NAMES};
    use uuid::Uuid;

    use super::{FEATURES_VERSION, FeaturesError, decode, decode_into, encode, multiple_births};
    use crate::matching::subject::{IdentifierKey, MultipleBirth, Subject};

    /// How many bytes at the front of the features hold the multiple birth.
    const MULTIPLE_BIRTH: usize = 3;
    use crate::store::demographics;

    /// The corpus the golden encoding is pinned over: every field, several
    /// values, a date to the year, accents, a Dutch prefix and an empty one.
    fn corpus() -> Vec<String> {
        let family = FAMILY_NAMES[0];
        let given = GIVEN_NAMES[0];
        let mother = FAMILY_NAMES[1];
        vec![
            format!(
                r#"{{"resourceType":"Patient",
                "name":[{{"use":"maiden","family":"X{family}"}},{{"use":"official","family":"van der {family}","given":["{given}","B."]}}],
                "birthDate":"1958-03-14","gender":"female",
                "address":[{{"use":"work","postalCode":"9999 zz"}},{{"use":"home","line":["Kade 1","Bis"],"city":"Voorbeeld","postalCode":"1234 ab"}}],
                "telecom":[{{"system":"phone","value":"06-12345678"}},{{"system":"email","value":"A@Example.org"}},{{"system":"phone","value":"+31 20 1234567"}}],
                "extension":[{{"url":"http://hl7.org/fhir/StructureDefinition/patient-mothersMaidenName","valueString":"{mother}"}}]}}"#
            ),
            String::from(
                r#"{"resourceType":"Patient","name":[{"given":["Zoë","Éva"]}],"birthDate":"1971","gender":"unknown","multipleBirthInteger":2}"#,
            ),
            String::from(r#"{"resourceType":"Patient"}"#),
            String::from(
                r#"{"resourceType":"Patient","multipleBirthInteger":0,"_gender":{"extension":[{"url":"http://hl7.org/fhir/StructureDefinition/data-absent-reason","valueCode":"error"}]}}"#,
            ),
            String::from(
                r#"{"resourceType":"Patient","name":[{"use":"old","given":["Ada"]},{"given":["Emma"]}]}"#,
            ),
        ]
    }

    fn subject(text: &str) -> Subject {
        Subject::from_patient(&demographics::patient(text).unwrap(), BTreeSet::new())
    }

    /// The layout of one text: its little-endian `u16` length and its bytes.
    fn text(value: &str) -> Vec<u8> {
        let mut out = u16::try_from(value.len()).unwrap().to_le_bytes().to_vec();
        out.extend_from_slice(value.as_bytes());
        out
    }

    /// The layout of a present optional text.
    fn some(value: &str) -> Vec<u8> {
        [vec![1], text(value)].concat()
    }

    #[test]
    fn the_encoding_of_the_corpus_is_pinned_and_a_change_raises_the_version() {
        let family = FAMILY_NAMES[0].to_lowercase();
        let given = GIVEN_NAMES[0].to_lowercase();
        let mother = FAMILY_NAMES[1].to_lowercase();
        let expected: [Vec<u8>; 5] = [
            [
                vec![0, 0, 0],
                vec![2],
                some(&format!("van der {family}")),
                vec![2],
                text(&given),
                text("b"),
                some(&format!("x{family}")),
                vec![0],
                vec![2],
                1958_u16.to_le_bytes().to_vec(),
                vec![3, 14],
                some("female"),
                vec![2],
                text("1234AB"),
                text("9999ZZ"),
                vec![1, 4],
                text("1"),
                text("bis"),
                text("kade"),
                text("voorbeeld"),
                vec![2],
                text("612345678"),
                text("201234567"),
                vec![1],
                text("a@example.org"),
                some(&mother),
            ]
            .concat(),
            [
                vec![3, 2, 0],
                vec![1, 0, 2],
                text("zoe"),
                text("eva"),
                vec![1],
                1971_u16.to_le_bytes().to_vec(),
                vec![0, 0, 0, 0, 0, 0],
            ]
            .concat(),
            vec![0; 11],
            vec![0x44, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0],
            [
                vec![0x20, 0, 0],
                vec![2, 0, 1],
                text("emma"),
                vec![0, 1],
                text("ada"),
                vec![0; 7],
            ]
            .concat(),
        ];
        for (text, expected) in corpus().iter().zip(expected) {
            assert_eq!(
                expected,
                encode(&subject(text)).unwrap(),
                "a change to the features' form or the normalisation behind them raises FEATURES_VERSION and updates this pin"
            );
        }
        assert_eq!(6, FEATURES_VERSION);
    }

    #[test]
    fn a_name_that_may_be_a_stand_in_reads_back_beside_each_birth() {
        for text in corpus() {
            let expected = Subject {
                stand_in: true,
                renamed: true,
                ..subject(&text)
            };
            let features = encode(&expected).unwrap();
            let read = decode(Some(&features), Some(FEATURES_VERSION), BTreeSet::new()).unwrap();
            assert!(expected == read, "the features of {text} read back");
            let births = multiple_births(features.get(..3).unwrap()).unwrap();
            assert_eq!(expected.births(), births);
        }
    }

    #[test]
    fn the_features_read_back_as_the_subject_with_its_local_identifiers() {
        let local: BTreeSet<IdentifierKey> = [IdentifierKey::new(Uuid::nil(), [7; 32])].into();
        for text in corpus() {
            let mut expected = subject(&text);
            let features = encode(&expected).unwrap();
            expected.local_identifiers = local.clone();
            let read = decode(Some(&features), Some(FEATURES_VERSION), local.clone()).unwrap();
            assert!(expected == read, "the features of {text} read back");
        }
    }

    #[test]
    fn a_subject_read_into_again_holds_only_the_features_read_last() {
        let local: BTreeSet<IdentifierKey> = [IdentifierKey::new(Uuid::nil(), [7; 32])].into();
        let corpus = corpus();
        let mut reused = Subject {
            local_identifiers: local.clone(),
            ..Subject::default()
        };
        for text in corpus.iter().chain(corpus.iter().rev()).chain(&corpus) {
            let mut expected = subject(text);
            let features = encode(&expected).unwrap();
            expected.local_identifiers = local.clone();
            decode_into(&mut reused, Some(&features), Some(FEATURES_VERSION)).unwrap();
            assert!(
                expected == reused,
                "the features of {text} read over another subject"
            );
        }
    }

    #[test]
    fn a_subject_read_into_again_allocates_only_for_its_address_words() {
        for text in corpus() {
            let read = subject(&text);
            // Each word of an address and the set's one node.
            let words: usize = read
                .addresses
                .iter()
                .filter(|words| !words.is_empty())
                .map(|words| words.len() + 1)
                .sum();
            let features = encode(&read).unwrap();
            let mut reused = Subject::default();
            decode_into(&mut reused, Some(&features), Some(FEATURES_VERSION)).unwrap();
            let again = allocation_counter::measure(|| {
                decode_into(&mut reused, Some(&features), Some(FEATURES_VERSION)).unwrap();
            });
            assert_eq!(
                u64::try_from(words).unwrap(),
                again.count_total,
                "the features of {text} read again into the room they filled"
            );
        }
    }

    #[test]
    fn missing_stale_or_malformed_features_are_refused() {
        let features = encode(&subject(&corpus()[0])).unwrap();
        assert_eq!(
            Err(FeaturesError::Stale { found: None }),
            decode(None, None, BTreeSet::new()).map(|_| ())
        );
        assert_eq!(
            Err(FeaturesError::Stale {
                found: Some(FEATURES_VERSION + 1)
            }),
            decode(Some(&features), Some(FEATURES_VERSION + 1), BTreeSet::new()).map(|_| ())
        );
        let malformed = [
            features.get(..features.len() - 1).unwrap().to_vec(),
            [features.clone(), vec![0]].concat(),
            vec![5, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0],
            vec![4, 1, 0, 0, 0, 0, 0, 0, 0, 0, 0],
            vec![1, 2, 0, 0, 0, 0, 0, 0, 0, 0, 0],
            vec![0, 0, 0, 0, 3, 0, 0, 0, 0, 0, 0, 0],
            vec![0, 0, 0, 0, 0, 3, 0, 0, 0, 0, 0, 0],
            vec![0, 0, 0, 0, 0, 1, 2, 0, 0xff, 0xfe, 0, 0, 0, 0, 0],
            vec![0, 0, 0, 0, 0, 1, 2, 0, b'o', b'k', 0, 0, 0, 0, 0, 0],
        ];
        for bytes in malformed {
            assert_eq!(
                Err(FeaturesError::Malformed),
                decode(Some(&bytes), Some(FEATURES_VERSION), BTreeSet::new()).map(|_| ()),
                "{bytes:?}"
            );
        }
    }

    #[test]
    fn the_multiple_births_read_off_the_fronts_of_several_features() {
        let mut packed = Vec::new();
        for text in corpus() {
            packed.extend_from_slice(&encode(&subject(&text)).unwrap()[..MULTIPLE_BIRTH]);
        }
        assert_eq!(
            Ok(vec![MultipleBirth::Order(2), MultipleBirth::Unread]),
            multiple_births(&packed)
        );
        assert_eq!(Err(FeaturesError::Malformed), multiple_births(&packed[1..]));
    }

    #[test]
    fn a_list_or_a_text_past_what_the_layout_counts_is_unwritable() {
        let long = Subject {
            telephones: vec![String::from("1"); 256],
            ..Subject::default()
        };
        assert_eq!(Err(FeaturesError::Unwritable), encode(&long));
        let wide = Subject {
            gender: Some("x".repeat(65_536)),
            ..Subject::default()
        };
        assert_eq!(Err(FeaturesError::Unwritable), encode(&wide));
    }
}
