// SPDX-FileCopyrightText: Cadasto B.V.
// SPDX-License-Identifier: BUSL-1.1

//! The demographics of one record version as the scorer compares them.
//!
//! A [`Subject`] is read from the `Patient` a feed carried, the elements of
//! the PDQm Patient profile the Manager accepts (PIXm 3.1.0
//! §2:3.104.4.1.2.1): the names, the birth date, the administrative gender,
//! the addresses, the telecom and the mother's maiden name extension, each
//! in the form [`crate::matching::normalise`] gives it, beside
//! the identifiers the record's version carries in `local` domains as
//! [`IdentifierKey`]s. No specification governs the reading: our own design
//! (`docs/architecture.md` §5.2).

use std::collections::BTreeSet;
use std::fmt;

use fhir_types::r4::extension::ExtensionValue;
use fhir_types::r4::human_name::HumanName;
use fhir_types::r4::patient::{Patient, PatientMultipleBirth};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::matching::{normalise, placeholder, unread};

/// How many days after its birth a child may still have a stand-in for a name.
///
/// No specification governs it: our own design. A birth may be registered weeks later, within
/// 42 days in England (<https://www.gov.uk/register-birth>), and twins born early move to
/// another hospital late. Six months leave room for both.
const UNNAMED_DAYS: i64 = 180;

/// How many days the corrected birth date of a child may lie from the one stated while it had
/// no name: a date mistyped on the ward, or a birth around midnight. No specification governs
/// it: our own design.
const CORRECTED_DAYS: i64 = 7;

/// The age until which two numbers of one identifier domain may be of two children of one birth.
///
/// No specification governs it: our own design. When the records of older children are
/// loaded, each begins on that day, so when a record began says nothing of its name. Few
/// children this young are registered twice in one place.
const YOUNG_YEARS: i16 = 5;

/// The age from which somebody is an adult whose age an emergency department estimates.
const ADULT_YEARS: i16 = 18;

/// The extension that carries the mother's maiden name, which PDQm searches
/// on (PDQm 3.2.0 §2:3.78.4.1.2.1, `mothersMaidenName`).
pub const MOTHERS_MAIDEN_NAME: &str =
    "http://hl7.org/fhir/StructureDefinition/patient-mothersMaidenName";

/// An identifier as the scorer compares it: its domain and the HMAC of its
/// normalised value (`docs/architecture.md` §4.2), never the value.
///
/// `Debug` shows the domain alone.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct IdentifierKey {
    /// The domain's id.
    domain: Uuid,
    /// The HMAC of the domain id and the normalised value.
    hmac: [u8; 32],
}

impl IdentifierKey {
    /// The bytes a key takes in a packed list: its domain and its HMAC.
    pub const PACKED: usize = 48;

    /// Returns the key of the value whose HMAC is `hmac` in `domain`.
    #[must_use]
    pub const fn new(domain: Uuid, hmac: [u8; 32]) -> Self {
        Self { domain, hmac }
    }

    /// Returns the domain's id.
    #[must_use]
    pub const fn domain(&self) -> Uuid {
        self.domain
    }

    /// Returns the HMAC.
    #[must_use]
    pub const fn hmac(&self) -> &[u8; 32] {
        &self.hmac
    }

    /// Returns whether `other` is a different value in the same domain.
    #[must_use]
    pub fn contradicts(&self, other: &Self) -> bool {
        self.domain == other.domain && self.hmac != other.hmac
    }
}

impl fmt::Debug for IdentifierKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("IdentifierKey")
            .field("domain", &self.domain)
            .finish_non_exhaustive()
    }
}

/// A birth date, to the precision the record states it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Birth {
    /// The year.
    #[serde(rename = "y")]
    pub year: u16,
    /// The month and the day, when the date is stated to the day.
    #[serde(rename = "d", default, skip_serializing_if = "Option::is_none")]
    pub day: Option<(u8, u8)>,
}

impl Birth {
    /// Reads a FHIR R4 `date`: `YYYY`, `YYYY-MM` or `YYYY-MM-DD`; a month
    /// alone keeps only the year.
    #[must_use]
    pub fn parse(date: &str) -> Option<Self> {
        let mut parts = date.split('-');
        let year = parts.next().filter(|y| y.len() == 4)?.parse().ok()?;
        let month = parts.next();
        let day = parts.next();
        let day = match (month, day) {
            (Some(month), Some(day)) => Some((month.parse().ok()?, day.parse().ok()?)),
            _ => None,
        };
        Some(Self { year, day })
    }

    /// Returns the month of a FHIR R4 `date` stated to the month, `None` for any other.
    #[must_use]
    pub fn month_alone(date: &str) -> Option<u8> {
        let (year, month) = date.split_once('-')?;
        (year.len() == 4).then(|| month.parse().ok()).flatten()
    }

    /// Returns the date, the last day of the year when it is stated to the year.
    fn date(self) -> Option<jiff::civil::Date> {
        let (month, day) = self.day.unwrap_or((12, 31));
        let year = i16::try_from(self.year).ok()?;
        jiff::civil::Date::new(year, month.try_into().ok()?, day.try_into().ok()?).ok()
    }

    /// Returns whether a child born then is so young at `at`, under five years, that two numbers of
    /// one domain may be of two children of one birth.
    #[must_use]
    pub fn young_at(self, at: jiff::Timestamp) -> bool {
        let at = jiff::tz::Offset::UTC.to_datetime(at).date();
        self.date()
            .and_then(|born| born.checked_add(jiff::Span::new().years(YOUNG_YEARS)).ok())
            .is_some_and(|grown| at < grown)
    }

    /// Returns whether the date can be an estimate: it states the year alone, or 1 January, which
    /// a registration also gives to many whose date is not known.
    #[must_use]
    pub fn estimated(self) -> bool {
        self.day.is_none_or(|day| day == (1, 1))
    }

    /// Returns whether somebody born then is an adult at `at`, 18 years or older.
    #[must_use]
    pub fn adult_at(self, at: jiff::Timestamp) -> bool {
        let at = jiff::tz::Offset::UTC.to_datetime(at).date();
        self.date()
            .and_then(|born| born.checked_add(jiff::Span::new().years(ADULT_YEARS)).ok())
            .is_some_and(|grown| at >= grown)
    }

    /// Returns whether a child born then may have no name yet at `at`, or is not born yet. A
    /// date without a day is taken as the last day of its year.
    #[must_use]
    pub fn unnamed_at(self, at: jiff::Timestamp) -> bool {
        let at = jiff::tz::Offset::UTC.to_datetime(at).date();
        self.date()
            .and_then(|born| at.since(born).ok())
            .is_some_and(|age| i64::from(age.get_days()) <= UNNAMED_DAYS)
    }

    /// Returns whether both are stated to the day and lie so close together, within 7 days,
    /// that one can be the corrected birth date of a child who had no name yet.
    #[must_use]
    pub fn near(self, other: Self) -> bool {
        let dates = self.day.and(self.date()).zip(other.day.and(other.date()));
        dates
            .and_then(|(one, other)| one.since(other).ok())
            .is_some_and(|apart| i64::from(apart.get_days()).abs() <= CORRECTED_DAYS)
    }

    /// Returns the date as `YYYYMMDD` when it is stated to the day.
    #[must_use]
    pub fn digits(self) -> Option<String> {
        self.day_digits().map(|digits| digits.as_str().to_owned())
    }

    /// Returns the date as `YYYYMMDD` when it is stated to the day, held on
    /// the stack, so a comparison of two dates allocates nothing.
    #[must_use]
    pub fn day_digits(self) -> Option<DayDigits> {
        let (month, day) = self.day?;
        let mut digits = DayDigits::default();
        fmt::Write::write_fmt(
            &mut digits,
            format_args!("{:04}{month:02}{day:02}", self.year),
        )
        .ok()?;
        Some(digits)
    }
}

/// A birth date as `YYYYMMDD`, as [`Birth::day_digits`] writes it: at most
/// 11 ASCII digits, since a year has at most five and a month or a day three.
#[derive(Clone, Copy, PartialEq, Eq, Default)]
pub struct DayDigits {
    /// The digits written.
    bytes: [u8; 11],
    /// How many of `bytes` are written.
    len: usize,
}

impl DayDigits {
    /// Returns the digits.
    ///
    /// # Panics
    /// Never: [`fmt::Write::write_str`] appends whole `str`s inside the
    /// array, so the written prefix is in bounds and UTF-8.
    #[must_use]
    #[expect(
        clippy::expect_used,
        reason = "write_str appends only whole strs within the array, so the written prefix is in bounds and UTF-8"
    )]
    pub fn as_str(&self) -> &str {
        let written = self
            .bytes
            .get(..self.len)
            .expect("the written length should be within the array");
        std::str::from_utf8(written).expect("the written digits should be UTF-8")
    }
}

impl fmt::Write for DayDigits {
    fn write_str(&mut self, text: &str) -> fmt::Result {
        let end = self.len.checked_add(text.len()).ok_or(fmt::Error)?;
        self.bytes
            .get_mut(self.len..end)
            .ok_or(fmt::Error)?
            .copy_from_slice(text.as_bytes());
        self.len = end;
        Ok(())
    }
}

impl fmt::Debug for DayDigits {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("DayDigits").finish_non_exhaustive()
    }
}

/// What a record says of a multiple birth (FHIR R4 `Patient.multipleBirth[x]`:
/// "whether the patient is part of a multiple (boolean) or indicates the actual
/// birth order (integer)").
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub enum MultipleBirth {
    /// The patient is part of no multiple birth.
    Single,
    /// The patient is part of one, its place in it not stated.
    Several,
    /// The place in the order of birth, from one.
    Order(u16),
    /// Something its Source stated that is not read ([`unread`]).
    Unread,
}

impl MultipleBirth {
    /// Reads what `patient` states.
    fn read(patient: &Patient) -> Option<Self> {
        if unread::birth_in(patient) {
            return Some(Self::Unread);
        }
        match patient.multiple_birth.as_ref()? {
            PatientMultipleBirth::Boolean(several) => Some(if several.value? {
                Self::Several
            } else {
                Self::Single
            }),
            PatientMultipleBirth::Integer(order) => {
                Some(u16::try_from(order.value?).map_or(Self::Unread, Self::Order))
            }
        }
    }

    /// Returns whether one patient cannot be born both ways: two places in the
    /// order of birth, or a single birth beside a multiple one. A single child is
    /// also the first, so an order of one says nothing against it.
    #[must_use]
    pub const fn contradicts(self, other: Self) -> bool {
        match (self, other) {
            (Self::Order(one), Self::Order(two)) => one != two,
            (Self::Single, Self::Order(order)) | (Self::Order(order), Self::Single) => order > 1,
            (Self::Single, Self::Several) | (Self::Several, Self::Single) => true,
            (Self::Single, Self::Single)
            | (Self::Several, Self::Several | Self::Order(_))
            | (Self::Order(_), Self::Several)
            | (Self::Unread, _)
            | (_, Self::Unread) => false,
        }
    }

    /// Returns whether both say which child of its birth the patient is, and
    /// say the same: one order, or a single child, who is also the first.
    #[must_use]
    pub const fn settles(self, other: Self) -> bool {
        match (self, other) {
            (Self::Order(one), Self::Order(two)) => one == two,
            (Self::Single, Self::Order(order)) | (Self::Order(order), Self::Single) => order == 1,
            (Self::Single, Self::Single) => true,
            (Self::Several | Self::Unread, _) | (_, Self::Several | Self::Unread) => false,
        }
    }
}

/// One name: the family name and the given names, normalised.
///
/// `Debug` shows which parts are present, never a value.
#[derive(Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Name {
    /// The family name.
    #[serde(rename = "f", skip_serializing_if = "Option::is_none")]
    pub family: Option<String>,
    /// The given names, in order.
    #[serde(rename = "g", skip_serializing_if = "Vec::is_empty")]
    pub given: Vec<String>,
}

impl fmt::Debug for Name {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Name")
            .field("family", &self.family.is_some())
            .field("given", &self.given.len())
            .finish()
    }
}

/// The demographics of one record version, normalised for the scorer.
///
/// `Debug` shows which fields are present, never a value. The serde form is
/// the scoring features a head keeps (`crate::matching::features`), without
/// the local identifiers, which are read from the identifiers a version
/// carries.
#[derive(Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Subject {
    /// What it states of a multiple birth. It is no field of the scorer: it only
    /// keeps two children of one birth apart.
    #[serde(rename = "o", skip_serializing_if = "Option::is_none")]
    pub multiple_birth: Option<MultipleBirth>,
    /// The names, the official and usual ones first and the temporary ones last.
    #[serde(rename = "n", skip_serializing_if = "Vec::is_empty")]
    pub names: Vec<Name>,
    /// Whether its first given name may be the stand-in a newborn has until it is named,
    /// such as "Baby girl", which two children of one birth can share: the record began
    /// while the child may have had no name ([`Subject::begun`]), or its Source says that the name
    /// is temporary (FHIR R4 `name-use`, `temp`).
    #[serde(rename = "w", skip_serializing_if = "std::ops::Not::not")]
    pub stand_in: bool,
    /// Whether a name its Source calls `old` has another first given name than the one it leads
    /// with, which may be the stand-in of a child who is named since.
    #[serde(rename = "f", skip_serializing_if = "std::ops::Not::not")]
    pub renamed: bool,
    /// The names earlier versions of the record had and its Source does not state any more
    /// ([`Subject::was_called`]).
    #[serde(skip)]
    pub once: Vec<Name>,
    /// The places in `names` of those given for want of one (`crate::matching::placeholder`).
    #[serde(skip)]
    pub placeholders: Vec<usize>,
    /// The birth date.
    #[serde(rename = "b", skip_serializing_if = "Option::is_none")]
    pub birth: Option<Birth>,
    /// The month of a birth date stated to the month alone, of which `birth` has the year.
    #[serde(skip)]
    pub birth_month: Option<u8>,
    /// The administrative gender, `unknown` read as absent.
    #[serde(rename = "s", skip_serializing_if = "Option::is_none")]
    pub gender: Option<String>,
    /// Whether its Source stated an administrative gender that is not read
    /// ([`unread`]); there is no `gender` then.
    #[serde(rename = "u", skip_serializing_if = "std::ops::Not::not")]
    pub gender_unread: bool,
    /// The postal codes, the home address first.
    #[serde(rename = "p", skip_serializing_if = "Vec::is_empty")]
    pub postal_codes: Vec<String>,
    /// The words of each address's lines and city.
    #[serde(rename = "a", skip_serializing_if = "Vec::is_empty")]
    pub addresses: Vec<BTreeSet<String>>,
    /// The telephone numbers.
    #[serde(rename = "t", skip_serializing_if = "Vec::is_empty")]
    pub telephones: Vec<String>,
    /// The email addresses.
    #[serde(rename = "e", skip_serializing_if = "Vec::is_empty")]
    pub emails: Vec<String>,
    /// The mother's maiden name.
    #[serde(rename = "m", skip_serializing_if = "Option::is_none")]
    pub mothers_maiden_name: Option<String>,
    /// The identifiers the version carries in `local` domains.
    #[serde(skip)]
    pub local_identifiers: BTreeSet<IdentifierKey>,
}

impl Subject {
    /// Returns what the record states of a multiple birth, none when it says
    /// nothing.
    #[must_use]
    #[expect(
        clippy::disallowed_methods,
        reason = "the option holds one value and no Vec, so the slice is of the value"
    )]
    pub fn births(&self) -> &[MultipleBirth] {
        self.multiple_birth.as_slice()
    }

    /// Reads the subject of `patient`, with `local_identifiers` the keys of
    /// the identifiers it carries in `local` domains.
    #[must_use]
    pub fn from_patient(patient: &Patient, local_identifiers: BTreeSet<IdentifierKey>) -> Self {
        let mut names: Vec<(u8, bool, Name)> = patient
            .name
            .iter()
            .filter_map(|name| Some((name_rank(name), placeholder::is_one(name), read_name(name)?)))
            .collect();
        names.sort_by_key(|(rank, _, _)| *rank);
        let placeholders = names
            .iter()
            .enumerate()
            .filter_map(|(place, (_, wanting, _))| wanting.then_some(place))
            .collect();
        let stand_in = names
            .iter()
            .find(|(_, _, name)| !name.given.is_empty())
            .is_some_and(|(rank, _, _)| *rank == TEMPORARY);
        let first = |name: &Name| name.given.first().cloned();
        let lead = names.iter().find_map(|(_, _, name)| first(name));
        let renamed = names.iter().any(|(rank, _, name)| {
            *rank == OLD && first(name).is_some_and(|old| Some(old) != lead)
        });
        let mut addresses: Vec<_> = patient
            .address
            .iter()
            .map(|address| {
                let rank = u8::from(code(address.r#use.as_ref()) != Some("home"));
                (rank, address)
            })
            .collect();
        addresses.sort_by_key(|(rank, _)| *rank);
        let postal_codes = addresses
            .iter()
            .filter_map(|(_, address)| {
                normalise::postal_code(string(address.postal_code.as_ref())?)
            })
            .collect();
        let addresses = addresses
            .iter()
            .map(|(_, address)| {
                address
                    .line
                    .iter()
                    .chain(address.city.as_ref())
                    .filter_map(|part| part.value.as_deref())
                    .flat_map(normalise::words)
                    .collect::<BTreeSet<_>>()
            })
            .filter(|words| !words.is_empty())
            .collect();
        let telecom = |system: &str, read: fn(&str) -> Option<String>| {
            patient
                .telecom
                .iter()
                .filter(|point| code(point.system.as_ref()) == Some(system))
                .filter_map(|point| read(string(point.value.as_ref())?))
                .collect::<Vec<_>>()
        };
        let mothers_maiden_name = patient
            .extension
            .iter()
            .filter(|extension| extension.url == MOTHERS_MAIDEN_NAME)
            .find_map(|extension| match &extension.value {
                Some(ExtensionValue::String(text)) => normalise::text(text.value.as_deref()?),
                _ => None,
            });
        Self {
            multiple_birth: MultipleBirth::read(patient),
            stand_in,
            renamed,
            placeholders,
            once: Vec::new(),
            names: names.into_iter().map(|(_, _, name)| name).collect(),
            birth: patient
                .birth_date
                .as_ref()
                .and_then(|date| date.value.as_deref())
                .and_then(Birth::parse),
            birth_month: patient
                .birth_date
                .as_ref()
                .and_then(|date| date.value.as_deref())
                .and_then(Birth::month_alone),
            gender: code(patient.gender.as_ref())
                .filter(|gender| *gender != "unknown")
                .map(str::to_owned),
            gender_unread: unread::sex_in(patient),
            postal_codes,
            addresses,
            telephones: telecom("phone", normalise::telephone),
            emails: telecom("email", normalise::email),
            mothers_maiden_name,
            local_identifiers,
        }
    }

    /// Returns the subject of a record that began at `at`, when its Source first told of
    /// the patient.
    ///
    /// A name a Source gave a newborn may be a stand-in, and nothing of the `Patient` says
    /// so. One a Source first gave an older patient is the patient's own.
    #[must_use]
    pub fn begun(mut self, at: jiff::Timestamp) -> Self {
        self.stand_in |= self.birth.is_some_and(|birth| birth.unnamed_at(at));
        self
    }

    /// Returns whether `given` is the patient's own first given name by this record: the
    /// name it leads with, and no stand-in.
    #[must_use]
    pub fn is_named(&self, given: &str) -> bool {
        !self.stand_in
            && self
                .names
                .iter()
                .find_map(|name| name.given.first())
                .is_some_and(|own| own == given)
    }

    /// Returns whether its Source may have taken the first given name of `name` back: another
    /// one leads, and one of its names is no longer in use, or only an earlier version had `name`.
    #[must_use]
    pub fn took_back(&self, name: &Name) -> bool {
        let lead = self.names.iter().find_map(|name| name.given.first());
        self.once.contains(name) || (self.renamed && name.given.first() != lead)
    }

    /// Takes each of `names`, which earlier versions had, that the record does not state now with
    /// its family and first given name.
    pub fn was_called(&mut self, names: &[Name]) {
        for name in names {
            let stated =
                |one: &Name| one.family == name.family && one.given.first() == name.given.first();
            if !self.names.iter().any(stated) {
                self.names.push(name.clone());
                self.once.push(name.clone());
            }
        }
    }

    /// Returns the first family name, the one the blocking key is made of.
    #[must_use]
    pub fn family(&self) -> Option<&str> {
        self.names.iter().find_map(|name| name.family.as_deref())
    }

    /// Returns how many of the scorer's fields the subject states, each
    /// counted once however many values it holds.
    #[must_use]
    pub fn stated(&self) -> usize {
        [
            self.family().is_some(),
            self.names.iter().any(|name| !name.given.is_empty()),
            self.birth.is_some(),
            self.gender.is_some(),
            !self.postal_codes.is_empty(),
            !self.addresses.is_empty(),
            !self.telephones.is_empty(),
            !self.emails.is_empty(),
            self.mothers_maiden_name.is_some(),
            !self.local_identifiers.is_empty(),
        ]
        .into_iter()
        .filter(|stated| *stated)
        .count()
    }
}

impl fmt::Debug for Subject {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Subject")
            .field("multiple_birth", &self.multiple_birth.is_some())
            .field("names", &self.names.len())
            .field("stand_in", &self.stand_in)
            .field("renamed", &self.renamed)
            .field("once", &self.once.len())
            .field("placeholders", &self.placeholders.len())
            .field("birth", &self.birth.is_some())
            .field("birth_month", &self.birth_month.is_some())
            .field("gender", &self.gender.is_some())
            .field("gender_unread", &self.gender_unread)
            .field("postal_codes", &self.postal_codes.len())
            .field("addresses", &self.addresses.len())
            .field("telephones", &self.telephones.len())
            .field("emails", &self.emails.len())
            .field("mothers_maiden_name", &self.mothers_maiden_name.is_some())
            .field("local_identifiers", &self.local_identifiers.len())
            .finish()
    }
}

/// The place of a temporary name in the order of [`name_rank`].
const TEMPORARY: u8 = 3;

/// The place of a name no longer in use in the order of [`name_rank`].
const OLD: u8 = 4;

/// The order a name is compared in: official, usual, the rest, a temporary one, and one no
/// longer in use last.
fn name_rank(name: &HumanName) -> u8 {
    match code(name.r#use.as_ref()) {
        Some("official") => 0,
        Some("usual") => 1,
        Some("temp") => TEMPORARY,
        Some("old") => OLD,
        _ => 2,
    }
}

/// Reads one name, or `None` when it holds neither a family nor a given name.
///
/// Without a first given name that is read, the name has none: a second one in its
/// place would be compared as the first, and two children may share it.
fn read_name(name: &HumanName) -> Option<Name> {
    let family = string(name.family.as_ref()).and_then(normalise::text);
    let mut given = name
        .given
        .iter()
        .map(|given| normalise::text(given.value.as_deref()?));
    let given: Vec<String> = match given.next().flatten() {
        Some(first) => std::iter::once(first).chain(given.flatten()).collect(),
        None => Vec::new(),
    };
    (family.is_some() || !given.is_empty()).then_some(Name { family, given })
}

/// The value of a `code`.
fn code(code: Option<&fhir_types::r4::primitives::Code>) -> Option<&str> {
    code.and_then(|code| code.value.as_deref())
}

/// The value of a `string`.
fn string(text: Option<&fhir_types::r4::primitives::String>) -> Option<&str> {
    text.and_then(|text| text.value.as_deref())
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;

    use ferropix_testkit::synthetic::{FAMILY_NAMES, GIVEN_NAMES};
    use fhir_types::codec::{Json as _, Path, Value};
    use fhir_types::r4::patient::Patient;

    use super::{Birth, MultipleBirth, Subject};

    fn patient(json: &str) -> Patient {
        let value: Value = serde_json::from_str(json).unwrap();
        Patient::from_json(value.as_object().unwrap(), &mut Path::root("Patient")).unwrap()
    }

    #[test]
    fn a_multiple_birth_reads_as_stated_and_an_order_that_is_none_as_unread() {
        for (stated, read) in [
            (
                r#""multipleBirthBoolean":false"#,
                Some(MultipleBirth::Single),
            ),
            (
                r#""multipleBirthBoolean":true"#,
                Some(MultipleBirth::Several),
            ),
            (r#""multipleBirthInteger":2"#, Some(MultipleBirth::Order(2))),
            (r#""multipleBirthInteger":0"#, Some(MultipleBirth::Unread)),
            (r#""multipleBirthInteger":-1"#, Some(MultipleBirth::Unread)),
            (
                r#""multipleBirthInteger":70000"#,
                Some(MultipleBirth::Unread),
            ),
            (r#""active":true"#, None),
        ] {
            let patient = patient(&format!(r#"{{"resourceType":"Patient",{stated}}}"#));
            let subject = Subject::from_patient(&patient, BTreeSet::new());
            assert_eq!(read, subject.multiple_birth, "{stated}");
        }
    }

    #[test]
    fn a_second_given_name_is_not_compared_as_the_first() {
        let read = |given: &str| {
            let patient = patient(&format!(
                r#"{{"resourceType":"Patient","name":[{{"family":"Proefsma","given":[{given}]}}]}}"#
            ));
            Subject::from_patient(&patient, BTreeSet::new()).names[0]
                .given
                .clone()
        };
        assert_eq!(vec!["ada", "maria"], read(r#""Ada","Maria""#));
        assert_eq!(vec!["ada", "maria"], read(r#""Ada","-","Maria""#));
        assert_eq!(Vec::<String>::new(), read(r#""?","Maria""#));
    }

    #[test]
    fn a_link_to_a_related_person_changes_nothing_that_is_compared() {
        let read = |link: &str| {
            let family = FAMILY_NAMES[0];
            Subject::from_patient(
                &patient(&format!(
                    r#"{{"resourceType":"Patient","name":[{{"family":"{family}"}}],"birthDate":"2026-12-20"{link}}}"#
                )),
                BTreeSet::new(),
            )
        };
        let linked = r#","link":[{"other":{"reference":"RelatedPerson/mom"},"type":"seealso"}]"#;
        assert_eq!(read(""), read(linked));
    }

    #[test]
    fn two_places_in_one_birth_contradict_and_an_unsaid_order_does_not() {
        use MultipleBirth::{Order, Several, Single};
        for (one, other, contradicts) in [
            (Order(1), Order(2), true),
            (Order(2), Order(2), false),
            (Single, Several, true),
            (Single, Order(2), true),
            (Single, Order(1), false),
            (Several, Order(1), false),
            (Several, Order(2), false),
            (Single, Single, false),
            (Several, Several, false),
        ] {
            assert_eq!(contradicts, one.contradicts(other), "{one:?} {other:?}");
            assert_eq!(contradicts, other.contradicts(one), "{other:?} {one:?}");
        }
    }

    #[test]
    fn only_a_place_both_state_settles_which_child_it_is() {
        use MultipleBirth::{Order, Several, Single};
        for (one, other, settles) in [
            (Order(2), Order(2), true),
            (Order(1), Order(2), false),
            (Single, Order(1), true),
            (Single, Order(2), false),
            (Single, Single, true),
            (Several, Several, false),
            (Several, Order(2), false),
            (Several, Single, false),
        ] {
            assert_eq!(settles, one.settles(other), "{one:?} {other:?}");
            assert_eq!(settles, other.settles(one), "{other:?} {one:?}");
        }
    }

    #[test]
    fn a_patient_reads_into_its_normalised_subject() {
        let family = FAMILY_NAMES[0];
        let given = GIVEN_NAMES[0];
        let mother = FAMILY_NAMES[1];
        let subject = Subject::from_patient(
            &patient(&format!(
                r#"{{"resourceType":"Patient",
                "name":[{{"use":"maiden","family":"X{family}"}},{{"use":"official","family":"van {family}","given":["{given}","B."]}}],
                "birthDate":"1958-03-14","gender":"female",
                "address":[{{"use":"work","postalCode":"9999 zz"}},{{"use":"home","line":["Kade 1"],"city":"Voorbeeld","postalCode":"1234 ab"}}],
                "telecom":[{{"system":"phone","value":"06-12345678"}},{{"system":"email","value":"A@Example.org"}}],
                "extension":[{{"url":"http://hl7.org/fhir/StructureDefinition/patient-mothersMaidenName","valueString":"{mother}"}}]}}"#
            )),
            BTreeSet::new(),
        );
        let expected_family = format!("van {}", family.to_lowercase());
        assert_eq!(Some(expected_family.as_str()), subject.family());
        assert_eq!(
            vec![given.to_lowercase(), String::from("b")],
            subject.names[0].given
        );
        assert_eq!(
            Some(Birth {
                year: 1958,
                day: Some((3, 14))
            }),
            subject.birth
        );
        assert_eq!(Some("female"), subject.gender.as_deref());
        assert_eq!(vec!["1234AB", "9999ZZ"], subject.postal_codes);
        assert_eq!(vec!["612345678"], subject.telephones);
        assert_eq!(vec!["a@example.org"], subject.emails);
        assert_eq!(Some(mother.to_lowercase()), subject.mothers_maiden_name);
        assert_eq!(9, subject.stated(), "every field but a local identifier");
        assert_eq!(0, Subject::default().stated());
        let home: BTreeSet<String> = ["kade", "1", "voorbeeld"].map(String::from).into();
        assert_eq!(vec![home], subject.addresses);
    }

    #[test]
    fn an_unknown_gender_and_a_date_without_a_day_read_as_absent() {
        let subject = Subject::from_patient(
            &patient(r#"{"resourceType":"Patient","gender":"unknown","birthDate":"1958-03"}"#),
            BTreeSet::new(),
        );
        assert_eq!(None, subject.gender);
        assert_eq!(
            Some(Birth {
                year: 1958,
                day: None
            }),
            subject.birth
        );
        assert_eq!(None, subject.birth.and_then(Birth::digits));
    }

    /// The instant 10:00 UTC on `day`.
    fn at(day: &str) -> jiff::Timestamp {
        format!("{day}T10:00:00Z").parse().unwrap()
    }

    #[test]
    fn a_child_may_have_no_name_for_its_first_180_days() {
        let born = |date: &str| Birth::parse(date).unwrap();
        for (date, day, unnamed) in [
            ("2026-10-25", "2026-10-25", true),
            ("2026-10-25", "2026-10-24", true),
            ("2026-10-25", "2027-04-23", true),
            ("2026-10-25", "2027-04-24", false),
            ("2026-10-25", "2027-10-26", false),
            ("2026", "2026-12-01", true),
            ("2026", "2027-06-29", true),
            ("2026", "2027-06-30", false),
            ("1958-03-14", "2026-10-25", false),
        ] {
            assert_eq!(unnamed, born(date).unnamed_at(at(day)), "{date} on {day}");
        }
    }

    #[test]
    fn a_child_is_young_until_its_fifth_birthday() {
        for (date, day, young) in [
            ("2021-10-25", "2026-10-24", true),
            ("2021-10-25", "2026-10-25", false),
            ("2020-02-29", "2025-02-27", true),
            ("2020-02-29", "2025-02-28", false),
            ("2021", "2026-12-30", true),
            ("1958-03-14", "2026-10-25", false),
        ] {
            let born = Birth::parse(date).unwrap();
            assert_eq!(young, born.young_at(at(day)), "{date} on {day}");
        }
    }

    #[test]
    fn a_name_given_to_a_newborn_or_called_temporary_may_be_a_stand_in() {
        let read = |names: &str| {
            let text = format!(
                r#"{{"resourceType":"Patient","birthDate":"2026-10-25","name":[{names}]}}"#
            );
            Subject::from_patient(&patient(&text), BTreeSet::new())
        };
        let plain = r#"{"family":"Proefsma","given":["Ada"]}"#;
        let temporary = r#"{"use":"temp","family":"Proefsma","given":["Baby"]}"#;
        assert!(read(plain).begun(at("2026-10-26")).stand_in);
        let older = read(plain).begun(at("2027-05-01"));
        assert!(older.is_named("ada") && !older.is_named("baby"));
        assert!(read(temporary).begun(at("2036-10-26")).stand_in);
        let both = read(&format!("{temporary},{plain}")).begun(at("2027-05-01"));
        assert!(both.is_named("ada"), "the temporary name comes last");
        assert!(!both.is_named("baby"));
    }

    #[test]
    fn the_debug_of_a_subject_names_no_value() {
        let family = FAMILY_NAMES[2];
        let subject = Subject::from_patient(
            &patient(&format!(
                r#"{{"resourceType":"Patient","name":[{{"family":"{family}"}}]}}"#
            )),
            BTreeSet::new(),
        );
        let rendered = format!("{subject:?}");
        assert!(
            !rendered.to_lowercase().contains(&family.to_lowercase()),
            "{rendered}"
        );
    }
}
