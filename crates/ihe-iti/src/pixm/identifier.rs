// SPDX-FileCopyrightText: Cadasto B.V.
// SPDX-License-Identifier: MIT OR Apache-2.0

//! The identifiers ITI-83 carries, and what a successful answer holds.
//!
//! Every identifier value is a [`SecretString`]: its `Debug` is redacted and it
//! has no `Display`, so a value reaches text only through a deliberate
//! [`ExposeSecret::expose_secret`] call (secrecy's own contract). The assigning
//! authorities and the target systems are domain names, not patient data, and
//! print as written.

use std::fmt;

use secrecy::{ExposeSecret, SecretString};
use url::Url;

use super::error::{InvalidInput, Undecided};
use ihe_atna::redact::REDACTED;

// NOTE: no specification governs this: our own design, a source and a target identifier
// are the same shape kept apart by type, so one macro writes both.
macro_rules! domain_identifier {
    ($(#[$meta:meta])* $name:ident, $what:literal $(, $field:ident: $held:ty)*) => {
        $(#[$meta])*
        #[derive(Clone)]
        pub struct $name {
            system: String,
            value: SecretString,
            $($field: $held,)*
        }

        impl $name {
            #[doc = concat!("Creates the identifier `value` in the domain whose assigning authority\nis `system`, an absolute URI such as `urn:oid:2.999.1`: ", $what, ".")]
            ///
            /// # Errors
            /// [`InvalidInput::System`] when `system` is not an absolute URI, and
            /// [`InvalidInput::EmptyValue`] when `value` is empty.
            pub fn new(
                system: impl Into<String>,
                value: SecretString,
            ) -> Result<Self, InvalidInput> {
                let system = absolute_uri(system.into())?;
                if value.expose_secret().is_empty() {
                    return Err(InvalidInput::EmptyValue);
                }
                Ok(Self {
                    system,
                    value,
                    $($field: <$held>::default(),)*
                })
            }

            /// Returns the assigning authority of the identifier's domain.
            #[must_use]
            pub fn system(&self) -> &str {
                &self.system
            }

            /// Returns the identifier value.
            #[must_use]
            pub fn value(&self) -> &SecretString {
                &self.value
            }
        }

        impl fmt::Debug for $name {
            fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.debug_struct(stringify!($name))
                    .field("system", &self.system)
                    .field("value", &REDACTED)
                    $(.field(stringify!($field), &self.$field))*
                    .finish()
            }
        }
    };
}

domain_identifier!(
    /// The patient identifier the Consumer asks about: the Patient Identifier
    /// Domain (assigning authority) and the identifier value of the
    /// `sourceIdentifier` parameter (§2:3.83.4.1.2.1).
    SourceIdentifier,
    "the identifier a Consumer asks about"
);

/// What an identifier is for, `Identifier.use` (FHIR R4 `identifier-use`,
/// <https://hl7.org/fhir/R4/codesystem-identifier-use.html>).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum IdentifierUse {
    /// `usual`: the one recommended for display and use.
    Usual,
    /// `official`: the one considered most trusted.
    Official,
    /// `temp`: a temporary one.
    Temp,
    /// `secondary`: one assigned in secondary use, no key to the patient.
    Secondary,
    /// `old`: no longer valid, and possibly of use in a search, such as the
    /// one a merged account had.
    Old,
}

impl IdentifierUse {
    /// Returns the code FHIR R4 gives the use.
    #[must_use]
    pub const fn code(self) -> &'static str {
        match self {
            Self::Usual => "usual",
            Self::Official => "official",
            Self::Temp => "temp",
            Self::Secondary => "secondary",
            Self::Old => "old",
        }
    }

    /// Returns the use `code` names, `None` for one FHIR R4 does not define.
    pub(super) fn of(code: &str) -> Option<Self> {
        [
            Self::Usual,
            Self::Official,
            Self::Temp,
            Self::Secondary,
            Self::Old,
        ]
        .into_iter()
        .find(|named| named.code() == code)
    }
}

/// A Patient Identifier Domain the answer's identifiers are selected from:
/// one `targetSystem` parameter (§2:3.83.4.1.2.2).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TargetSystem(String);

impl TargetSystem {
    /// Creates the domain whose assigning authority is `system`, an absolute
    /// URI.
    ///
    /// # Errors
    /// [`InvalidInput::System`] when `system` is not an absolute URI.
    pub fn new(system: impl Into<String>) -> Result<Self, InvalidInput> {
        Ok(Self(absolute_uri(system.into())?))
    }

    /// Returns the assigning authority, as written.
    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

domain_identifier!(
    /// One `targetIdentifier` of the answer: an identifier another domain holds
    /// for the patient, with its assigning authority (§2:3.83.4.2.2.1, ITI TF-2
    /// Appendix E.3), and its use when the answer states one.
    TargetIdentifier,
    "one identifier a PIX Manager answers with (ITI TF-2 Appendix E.3)",
    identifier_use: Option<IdentifierUse>
);

impl TargetIdentifier {
    /// The identifier as a Manager's answer carries it, already held to the
    /// `$ihe-pix` out parameters.
    pub(super) fn read(
        system: String,
        value: SecretString,
        identifier_use: Option<IdentifierUse>,
    ) -> Self {
        Self {
            system,
            value,
            identifier_use,
        }
    }

    /// Returns this identifier stated as `identifier_use`.
    #[must_use]
    pub fn used_as(mut self, identifier_use: IdentifierUse) -> Self {
        self.identifier_use = Some(identifier_use);
        self
    }

    /// Returns the use the answer states, `None` when it states none.
    #[must_use]
    pub fn identifier_use(&self) -> Option<IdentifierUse> {
        self.identifier_use
    }
}

/// One `targetId` of the answer: the reference of a matching Patient resource
/// (§2:3.83.4.2.2.1).
///
/// A logical id can be built from a business identifier, so the reference is
/// redacted like one.
#[derive(Clone)]
pub struct PatientReference(SecretString);

impl PatientReference {
    /// Creates the reference `reference` to a Patient resource, such as
    /// `Patient/123` (§2:3.83.4.2.2.1).
    ///
    /// # Errors
    /// [`InvalidInput::EmptyValue`] when `reference` is empty.
    pub fn new(reference: SecretString) -> Result<Self, InvalidInput> {
        if reference.expose_secret().is_empty() {
            return Err(InvalidInput::EmptyValue);
        }
        Ok(Self(reference))
    }

    /// The reference as a Manager's answer carries it, already held to the
    /// `$ihe-pix` out parameters.
    pub(super) fn read(reference: SecretString) -> Self {
        Self(reference)
    }

    /// Returns the reference, as the PIX Manager wrote it.
    #[must_use]
    pub fn reference(&self) -> &SecretString {
        &self.0
    }
}

impl fmt::Debug for PatientReference {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "PatientReference({REDACTED})")
    }
}

/// The cross-referenced identifiers of a successful answer, in the PIX
/// Manager's order, which carries no meaning (§2:3.83.4.2.2.1).
#[derive(Debug, Clone, Default)]
pub struct CrossReferences {
    identifiers: Vec<TargetIdentifier>,
    patients: Vec<PatientReference>,
}

impl CrossReferences {
    pub(super) fn new(identifiers: Vec<TargetIdentifier>, patients: Vec<PatientReference>) -> Self {
        Self {
            identifiers,
            patients,
        }
    }

    /// Returns every `targetIdentifier`, possibly none: a patient the Manager
    /// knows may have no identifier in the domains asked about.
    #[must_use]
    pub fn identifiers(&self) -> &[TargetIdentifier] {
        &self.identifiers
    }

    /// Returns every `targetId`.
    #[must_use]
    pub fn patients(&self) -> &[PatientReference] {
        &self.patients
    }

    /// Returns the identifiers the domain `system` holds for the patient.
    pub fn in_domain<'a>(&'a self, system: &'a str) -> impl Iterator<Item = &'a TargetIdentifier> {
        self.identifiers
            .iter()
            .filter(move |identifier| identifier.system == system)
    }

    /// Returns the patient's current identifier in the domain `system`, or
    /// `None` when the domain holds none.
    ///
    /// After a merge a Manager may answer more than one identifier of a
    /// domain. The current one is the one it does not state as
    /// [`IdentifierUse::Old`]; [`Self::in_domain`] returns the others too.
    /// PIXm does not say how the current one is told, so this reading of
    /// `Identifier.use` is our own design.
    ///
    /// # Errors
    /// [`Undecided`] when the domain holds several that are not old, or old
    /// ones alone: no reader may pick one.
    pub fn current_in(&self, system: &str) -> Result<Option<&TargetIdentifier>, Undecided> {
        let mut old = 0_usize;
        let mut current = Vec::new();
        for identifier in self.in_domain(system) {
            if identifier.identifier_use == Some(IdentifierUse::Old) {
                old = old.saturating_add(1);
            } else {
                current.push(identifier);
            }
        }
        match (current.as_slice(), old) {
            ([only], _) => Ok(Some(only)),
            ([], 0) => Ok(None),
            ([], old) => Err(Undecided::OnlyOld { old }),
            (several, _) => Err(Undecided::Several {
                current: several.len(),
            }),
        }
    }
}

/// What the PIX Manager answered about the patient.
#[derive(Debug, Clone)]
#[non_exhaustive]
pub enum CrossReference {
    /// The Manager knows the patient, and these are the identifiers the asked
    /// domains hold (§2:3.83.4.2.2.1).
    Matched(CrossReferences),
    /// The Manager does not know the source identifier: a `404` whose
    /// `OperationOutcome` carries a `not-found` issue (§2:3.83.4.2.2.2), or a
    /// `200` with a Bundle holding no Patient after a merge or a delete
    /// (§2:3.83.4.2.2.5).
    SourceNotFound,
}

/// `text`, once it parses as an absolute URI.
fn absolute_uri(text: String) -> Result<String, InvalidInput> {
    if text.is_empty() || text.chars().any(char::is_whitespace) || Url::parse(&text).is_err() {
        return Err(InvalidInput::System);
    }
    Ok(text)
}

#[cfg(test)]
mod tests {
    use secrecy::{ExposeSecret, SecretString};

    use super::{
        CrossReferences, IdentifierUse, InvalidInput, PatientReference, SourceIdentifier,
        TargetIdentifier, TargetSystem, Undecided,
    };
    use ihe_atna::redact::REDACTED;

    const SENTINEL: &str = "SENTINEL-4711";

    #[test]
    fn debug_never_shows_an_identifier_value() {
        let source = SourceIdentifier::new("urn:oid:2.999.1", SecretString::from(SENTINEL))
            .expect("a valid source identifier");
        let found = CrossReferences::new(
            vec![TargetIdentifier::read(
                "urn:oid:2.999.2".into(),
                SecretString::from(SENTINEL),
                None,
            )],
            vec![PatientReference::read(SecretString::from(format!(
                "Patient/{SENTINEL}"
            )))],
        );
        for shown in [format!("{source:?}"), format!("{found:?}")] {
            assert!(
                !shown.contains(SENTINEL),
                "Debug showed an identifier value"
            );
            assert!(shown.contains(REDACTED), "the placeholder shows: {shown}");
        }
        assert!(
            format!("{found:?}").contains("PatientReference(***)"),
            "a reference shows the family's placeholder"
        );
        assert!(
            format!("{source:?}").contains("urn:oid:2.999.1"),
            "the assigning authority is no patient data and prints"
        );
    }

    /// The answer that holds an identifier of the domain `urn:oid:2.999.2` for
    /// each of `uses`.
    fn answered(uses: &[Option<IdentifierUse>]) -> CrossReferences {
        let identifiers = uses
            .iter()
            .enumerate()
            .map(|(index, stated)| {
                TargetIdentifier::read(
                    "urn:oid:2.999.2".into(),
                    SecretString::from(index.to_string()),
                    *stated,
                )
            })
            .collect();
        CrossReferences::new(identifiers, Vec::new())
    }

    #[test]
    fn the_current_identifier_is_the_one_not_stated_as_old() {
        let old = Some(IdentifierUse::Old);
        let found = answered(&[old, None, old]);
        let current = found
            .current_in("urn:oid:2.999.2")
            .expect("one is current")
            .expect("the domain holds it");
        assert_eq!(current.value().expose_secret(), "1");
        assert_eq!(
            found.in_domain("urn:oid:2.999.2").count(),
            3,
            "all are there"
        );
        assert!(
            matches!(found.current_in("urn:oid:2.999.3"), Ok(None)),
            "a domain that holds none"
        );
        let official = answered(&[Some(IdentifierUse::Official)]);
        assert!(matches!(
            official.current_in("urn:oid:2.999.2"),
            Ok(Some(_))
        ));
    }

    #[test]
    fn no_reader_picks_one_of_several_or_an_old_one() {
        let old = Some(IdentifierUse::Old);
        assert_eq!(
            answered(&[None, Some(IdentifierUse::Official), old])
                .current_in("urn:oid:2.999.2")
                .err(),
            Some(Undecided::Several { current: 2 })
        );
        assert_eq!(
            answered(&[old, old]).current_in("urn:oid:2.999.2").err(),
            Some(Undecided::OnlyOld { old: 2 })
        );
    }

    #[test]
    fn a_system_must_be_an_absolute_uri() {
        for bad in ["", "not a uri", "relative/path", "2.999.1"] {
            assert_eq!(
                SourceIdentifier::new(bad, SecretString::from("1")).err(),
                Some(InvalidInput::System),
                "{bad:?} is no assigning authority"
            );
            assert_eq!(
                TargetSystem::new(bad).err(),
                Some(InvalidInput::System),
                "{bad:?} is no target system"
            );
        }
        assert!(
            TargetSystem::new("urn:oid:2.999.1").is_ok(),
            "an OID URN is an absolute URI"
        );
    }

    #[test]
    fn an_empty_value_is_refused() {
        assert_eq!(
            SourceIdentifier::new("urn:oid:2.999.1", SecretString::from("")).err(),
            Some(InvalidInput::EmptyValue),
            "an empty identifier names no patient"
        );
    }
}
