// SPDX-FileCopyrightText: Cadasto B.V.
// SPDX-License-Identifier: MIT OR Apache-2.0

//! What a FerroPIX PIX Manager says of a refused ITI-104 message beside its
//! status, and what its `CapabilityStatement` says of a number that has a
//! patient.
//!
//! PIXm 3.1.0 names no code for either, and no specification governs them: our
//! own design. The definitions are served at their addresses under
//! <https://ferropix.eu/fhir/>. Another Manager states none of this, and a
//! caller then has the status and the issue types alone.

use fhir_types::r4::capability_statement::CapabilityStatement;
use fhir_types::r4::extension::ExtensionValue;

use crate::outcome::IssueCoding;

/// The code system of [`FeedRefusal`].
pub const FEED_REFUSAL: &str = "https://ferropix.eu/fhir/CodeSystem/feed-refusal";

/// The extension of a `CapabilityStatement` that [`NumberHolder`] reads.
pub const NUMBER_HOLDER_KEPT: &str =
    "https://ferropix.eu/fhir/StructureDefinition/number-holder-kept";

/// Why a FerroPIX refused an ITI-104 message with a `422`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum FeedRefusal {
    /// The message is kept for a data steward, who says whether it is of the
    /// patient who has the identifier. It is not sent again.
    KeptForDataSteward,
    /// A data steward said that this is another patient than the one who has
    /// the identifier.
    SaidAnotherPatient,
    /// The message states another person than the patient who has the
    /// identifier, and nothing says that it passed on.
    AnotherPatient,
    /// The identifier had another patient or was removed, and the message does
    /// not say whose it is.
    HolderUnclear,
    /// A former patient of the identifier states it for now, and another
    /// patient has it.
    Returned,
    /// Another patient has the identifier, and its first day for this one has
    /// not come.
    NotBegun,
    /// The patient who has the identifier was sent with another first day of
    /// it, and the two differ.
    OtherFirstDay,
    /// A removal names an identifier that two patients had.
    RemovalUnclear,
    /// A merge names an identifier that may be another patient's, and the two
    /// patients differ.
    MergeUnclear,
    /// An identifier's value is refused by the rule of its domain.
    IdentifierRefused,
    /// The gender is none that FHIR R4 gives a code.
    GenderInvalid,
    /// The identifier was merged into another and takes no revision.
    IdentifierMerged,
    /// The record of the identifier was erased.
    IdentifierErased,
    /// The surviving identifier of a merge names no active record.
    SurvivorNotFound,
    /// The message says that the patient died, and states another given name,
    /// birth date or national number than the living patient who has the
    /// identifier.
    DeathRefused,
}

impl FeedRefusal {
    /// Every refusal, in the order of the code system.
    pub const ALL: &[Self] = &[
        Self::KeptForDataSteward,
        Self::SaidAnotherPatient,
        Self::AnotherPatient,
        Self::DeathRefused,
        Self::HolderUnclear,
        Self::Returned,
        Self::NotBegun,
        Self::OtherFirstDay,
        Self::RemovalUnclear,
        Self::MergeUnclear,
        Self::IdentifierRefused,
        Self::GenderInvalid,
        Self::IdentifierMerged,
        Self::IdentifierErased,
        Self::SurvivorNotFound,
    ];

    /// Returns its code in [`FEED_REFUSAL`].
    #[must_use]
    pub const fn code(self) -> &'static str {
        match self {
            Self::KeptForDataSteward => "kept-for-data-steward",
            Self::SaidAnotherPatient => "said-another-patient",
            Self::AnotherPatient => "another-patient",
            Self::DeathRefused => "death-refused",
            Self::HolderUnclear => "holder-unclear",
            Self::Returned => "returned",
            Self::NotBegun => "not-begun",
            Self::OtherFirstDay => "other-first-day",
            Self::RemovalUnclear => "removal-unclear",
            Self::MergeUnclear => "merge-unclear",
            Self::IdentifierRefused => "identifier-refused",
            Self::GenderInvalid => "gender-invalid",
            Self::IdentifierMerged => "identifier-merged",
            Self::IdentifierErased => "identifier-erased",
            Self::SurvivorNotFound => "survivor-not-found",
        }
    }

    /// Returns the first refusal `codings` name.
    ///
    /// `None` for codings of other systems, and for a code of [`FEED_REFUSAL`]
    /// that a later FerroPIX added, which stays readable in `codings`.
    ///
    /// # Examples
    ///
    /// ```
    /// use ihe_iti::outcome::IssueCoding;
    /// use ihe_iti::pixm::refusal::{FEED_REFUSAL, FeedRefusal};
    ///
    /// let kept = IssueCoding::new(FEED_REFUSAL, "kept-for-data-steward");
    /// let codings: Vec<IssueCoding> = kept.into_iter().collect();
    /// assert_eq!(Some(FeedRefusal::KeptForDataSteward), FeedRefusal::of(&codings));
    /// ```
    #[must_use]
    pub fn of(codings: &[IssueCoding]) -> Option<Self> {
        codings
            .iter()
            .filter(|coding| coding.system() == FEED_REFUSAL)
            .find_map(|coding| {
                Self::ALL
                    .iter()
                    .copied()
                    .find(|one| one.code() == coding.code())
            })
    }
}

/// What a Manager states of the patient who has a number when a message about
/// another person comes under it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum NumberHolder {
    /// The message is refused, and never written over the patient who has the
    /// number, as the definition of [`NUMBER_HOLDER_KEPT`] bounds it.
    Kept,
    /// The Manager does not state it: it may write such a message over the
    /// patient.
    NotStated,
}

impl NumberHolder {
    /// Returns what `statement` states.
    ///
    /// It is [`NumberHolder::Kept`] only for one [`NUMBER_HOLDER_KEPT`]
    /// extension on the statement itself with the `valueBoolean` `true`. The
    /// server that answered states it of itself, so it is read anew before a
    /// caller relies on it: an older server that takes its place does not.
    #[must_use]
    pub fn of(statement: &CapabilityStatement) -> Self {
        let mut stated = statement
            .extension
            .iter()
            .filter(|extension| extension.url == NUMBER_HOLDER_KEPT);
        match (stated.next(), stated.next()) {
            (Some(one), None)
                if matches!(
                    &one.value,
                    Some(ExtensionValue::Boolean(kept)) if kept.value == Some(true)
                ) =>
            {
                Self::Kept
            }
            _ => Self::NotStated,
        }
    }
}
