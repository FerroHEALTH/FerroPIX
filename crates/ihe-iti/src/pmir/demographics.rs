// SPDX-FileCopyrightText: Cadasto B.V.
// SPDX-License-Identifier: MIT OR Apache-2.0

//! The name, the birth date and the administrative gender an ITI-93 message
//! states of a patient (FHIR R4 Patient).
//!
//! A Consumer that has to show whose record it opened needs these three. The
//! addresses, contact points, contacts and photo of the message are dropped as
//! it is read. Each text is a [`SecretString`], and `Debug` shows how much is
//! stated and never what.

use std::fmt;

use fhir_types::r4::human_name::HumanName;
use fhir_types::r4::patient::Patient;
use ihe_atna::redact::REDACTED;
use secrecy::SecretString;

/// What a name is for (FHIR R4 `name-use`, a required binding).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum NameUse {
    /// `usual`: known as, conventionally used.
    Usual,
    /// `official`: the formal name, as registered.
    Official,
    /// `temp`: a temporary name.
    Temp,
    /// `nickname`: used in an informal way.
    Nickname,
    /// `anonymous`: an assumed name, to protect the person's identity.
    Anonymous,
    /// `old`: no longer in use, or never correct.
    Old,
    /// `maiden`: the name used before a change through marriage.
    Maiden,
}

impl NameUse {
    /// Every use, in declaration order.
    pub const ALL: [Self; 7] = [
        Self::Usual,
        Self::Official,
        Self::Temp,
        Self::Nickname,
        Self::Anonymous,
        Self::Old,
        Self::Maiden,
    ];

    /// The use's code.
    #[must_use]
    pub const fn code(self) -> &'static str {
        match self {
            Self::Usual => "usual",
            Self::Official => "official",
            Self::Temp => "temp",
            Self::Nickname => "nickname",
            Self::Anonymous => "anonymous",
            Self::Old => "old",
            Self::Maiden => "maiden",
        }
    }
}

/// The administrative gender (FHIR R4 `administrative-gender`, a required
/// binding).
///
/// It is a patient's datum, so it has no `Debug` that shows it: [`Demographics`]
/// prints none.
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub enum AdministrativeGender {
    /// `male`.
    Male,
    /// `female`.
    Female,
    /// `other`.
    Other,
    /// `unknown`.
    Unknown,
}

impl AdministrativeGender {
    /// Every gender, in declaration order.
    pub const ALL: [Self; 4] = [Self::Male, Self::Female, Self::Other, Self::Unknown];

    /// The gender's code.
    #[must_use]
    pub const fn code(self) -> &'static str {
        match self {
            Self::Male => "male",
            Self::Female => "female",
            Self::Other => "other",
            Self::Unknown => "unknown",
        }
    }
}

impl fmt::Debug for AdministrativeGender {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(REDACTED)
    }
}

/// One name of a patient (`Patient.name`), its parts in the order written.
///
/// `Debug` shows its use alone.
#[derive(Clone, Default)]
pub struct Name {
    name_use: Option<NameUse>,
    family: Option<SecretString>,
    given: Vec<SecretString>,
    prefix: Vec<SecretString>,
    suffix: Vec<SecretString>,
    text: Option<SecretString>,
}

impl Name {
    /// What the name is for, when the message says so.
    #[must_use]
    pub const fn name_use(&self) -> Option<NameUse> {
        self.name_use
    }

    /// The family name.
    #[must_use]
    pub const fn family(&self) -> Option<&SecretString> {
        self.family.as_ref()
    }

    /// The given names, the first one first.
    #[must_use]
    pub fn given(&self) -> &[SecretString] {
        &self.given
    }

    /// The parts that come before the name.
    #[must_use]
    pub fn prefix(&self) -> &[SecretString] {
        &self.prefix
    }

    /// The parts that come after the name.
    #[must_use]
    pub fn suffix(&self) -> &[SecretString] {
        &self.suffix
    }

    /// The whole name as it is written out.
    #[must_use]
    pub const fn text(&self) -> Option<&SecretString> {
        self.text.as_ref()
    }

    /// Reads `name`, or returns `None` for a use outside its value set.
    fn read(name: &HumanName) -> Option<Self> {
        let name_use = match name.r#use.as_ref().and_then(|code| code.value.as_deref()) {
            Some(code) => Some(
                NameUse::ALL
                    .into_iter()
                    .find(|named| named.code() == code)?,
            ),
            None => None,
        };
        let one = |text: Option<&str>| text.map(SecretString::from);
        Some(Self {
            name_use,
            family: one(name.family.as_ref().and_then(|text| text.value.as_deref())),
            given: name
                .given
                .iter()
                .filter_map(|text| one(text.value.as_deref()))
                .collect(),
            prefix: name
                .prefix
                .iter()
                .filter_map(|text| one(text.value.as_deref()))
                .collect(),
            suffix: name
                .suffix
                .iter()
                .filter_map(|text| one(text.value.as_deref()))
                .collect(),
            text: one(name.text.as_ref().and_then(|text| text.value.as_deref())),
        })
    }
}

impl fmt::Debug for Name {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Name")
            .field("name_use", &self.name_use)
            .finish_non_exhaustive()
    }
}

/// The name, the birth date and the administrative gender a message states of a
/// patient.
///
/// `Debug` shows how many names there are and whether the rest is stated.
#[derive(Clone, Default)]
pub struct Demographics {
    names: Vec<Name>,
    birth_date: Option<SecretString>,
    gender: Option<AdministrativeGender>,
}

impl Demographics {
    /// The names, in message order.
    #[must_use]
    pub fn names(&self) -> &[Name] {
        &self.names
    }

    /// The birth date as written, a FHIR R4 `date`: a year, a month or a day.
    #[must_use]
    pub const fn birth_date(&self) -> Option<&SecretString> {
        self.birth_date.as_ref()
    }

    /// The administrative gender.
    #[must_use]
    pub const fn gender(&self) -> Option<AdministrativeGender> {
        self.gender
    }

    /// Reads those of `patient`, or returns the element whose code is outside
    /// its value set.
    pub(super) fn read(patient: &Patient) -> Result<Self, &'static str> {
        let names = patient
            .name
            .iter()
            .map(|name| Name::read(name).ok_or("name.use"))
            .collect::<Result<_, _>>()?;
        let gender = match patient
            .gender
            .as_ref()
            .and_then(|code| code.value.as_deref())
        {
            Some(code) => Some(
                AdministrativeGender::ALL
                    .into_iter()
                    .find(|gender| gender.code() == code)
                    .ok_or("gender")?,
            ),
            None => None,
        };
        Ok(Self {
            names,
            birth_date: patient
                .birth_date
                .as_ref()
                .and_then(|date| date.value.as_deref())
                .map(SecretString::from),
            gender,
        })
    }
}

impl fmt::Debug for Demographics {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "Demographics({} names, birth date {}, gender {})",
            self.names.len(),
            if self.birth_date.is_some() {
                "stated"
            } else {
                "absent"
            },
            if self.gender.is_some() {
                "stated"
            } else {
                "absent"
            },
        )
    }
}
