// SPDX-FileCopyrightText: Cadasto B.V.
// SPDX-License-Identifier: BUSL-1.1

//! The pseudonymisation domains and the pseudonyms.
//!
//! `GET {base}/operator/pseudonym-domains` lists the domains with their
//! counts and `GET {base}/operator/pseudonym-domains/{id}` is one with its
//! month and its latest resolutions; behind the administrator scope, `POST` adds one and `PATCH
//! {base}/operator/pseudonym-domains/{id}` renames it, names its
//! consumers or retires it, and `POST
//! {base}/operator/pseudonym-domains/{id}/send` has the pseudonyms that exist
//! sent to its subscribers once more. `POST {base}/operator/pseudonyms` mints a
//! person's pseudonym in a domain when it has none, and answers whether it
//! minted, never the value, which the reveal shows. `POST
//! {base}/operator/pseudonyms/resolve` answers the person a pseudonym
//! resolves to, with the steward's reason, as a disclosure. `GET
//! {base}/operator/pseudonyms/questions` lists the pseudonyms nobody could tell the patient
//! of when two persons were taken apart, and `POST
//! {base}/operator/pseudonyms/questions/{id}/answer` says whose one is.

use std::fmt;

use serde::{Deserialize, Serialize};

use crate::patient::{Masked, Summary};
use crate::search::MaskedIdentifier;

/// The most characters a reason holds.
pub const MAX_REASON: usize = 500;

/// The days [`PseudonymDomain::resolutions_30d`] covers.
pub const RESOLUTION_DAYS: u32 = 30;

/// The most resolutions [`PseudonymDomainPage::latest`] lists.
pub const LATEST: usize = 10;

/// One pseudonymisation domain.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PseudonymDomain {
    /// The domain's id.
    pub id: String,
    /// The namespace, the pseudonyms' system.
    pub namespace: String,
    /// The domain's name.
    pub name: String,
    /// The client ids that read the domain's pseudonyms through ITI-83, each
    /// minting one when it asks first.
    pub consumer_client_ids: Vec<String>,
    /// The client ids that read a pseudonym already minted and never cause
    /// one.
    pub reader_client_ids: Vec<String>,
    /// The client ids whose PMIR subscriptions carry the pseudonyms.
    #[serde(default)]
    pub subscriber_client_ids: Vec<String>,
    /// When the domain was made, RFC 3339 UTC.
    pub created_at: String,
    /// When the domain was retired, RFC 3339 UTC; a retired domain mints
    /// nothing and answers as unknown.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub retired_at: Option<String>,
    /// The pseudonyms minted in it.
    pub pseudonyms: u64,
    /// The pseudonyms resolved to their person in the last
    /// [`RESOLUTION_DAYS`] days.
    pub resolutions_30d: u64,
    /// Who made it through the operator API; `None` for a domain the
    /// configuration file seeds.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub created_by: Option<String>,
}

/// One resolution of a pseudonym of the domain.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ResolutionEntry {
    /// When, RFC 3339 UTC.
    pub at: String,
    /// The steward who resolved it.
    pub actor: String,
    /// The reason the steward gave.
    pub reason: String,
}

/// What `GET {base}/operator/pseudonym-domains/{id}` answers with. It names
/// no pseudonym and no person.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PseudonymDomainPage {
    /// The domain.
    pub domain: PseudonymDomain,
    /// The pseudonyms minted since the first of the month, UTC.
    pub added_this_month: u64,
    /// The pseudonyms whose person was merged into another since the first
    /// of the month, which now resolve to the survivor.
    pub repointed_this_month: u64,
    /// The client ids that may read its pseudonyms, have a subscription that is sent to,
    /// and are sent no pseudonyms.
    pub subscribers_without: Vec<String>,
    /// The latest resolutions, the newest first, at most [`LATEST`].
    pub latest: Vec<ResolutionEntry>,
}

/// What `GET {base}/operator/pseudonym-domains` answers with, by namespace.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PseudonymDomains {
    /// The domains.
    pub domains: Vec<PseudonymDomain>,
}

/// The body of `POST {base}/operator/pseudonym-domains`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct NewPseudonymDomain {
    /// The namespace, an absolute URI no identifier domain holds.
    pub namespace: String,
    /// The domain's name.
    pub name: String,
    /// The client ids that read and mint its pseudonyms through ITI-83.
    #[serde(default)]
    pub consumer_client_ids: Vec<String>,
    /// The client ids that read a pseudonym already minted and never cause
    /// one.
    #[serde(default)]
    pub reader_client_ids: Vec<String>,
    /// The client ids whose PMIR subscriptions carry the pseudonyms, each one
    /// of those that read them and a subscriber in no other domain.
    #[serde(default)]
    pub subscriber_client_ids: Vec<String>,
    /// Why, in the administrator's words.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
}

/// The body of `PATCH {base}/operator/pseudonym-domains/{id}`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PseudonymDomainChange {
    /// The new name.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    /// The clients that read and mint from now on, in place of those named
    /// before; an empty list leaves none. Given with `reader_client_ids`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub consumer_client_ids: Option<Vec<String>>,
    /// The clients that only read from now on, in place of those named before.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reader_client_ids: Option<Vec<String>>,
    /// The clients whose PMIR subscriptions carry the pseudonyms from now on,
    /// in place of those named before. Given with the two lists only.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub subscriber_client_ids: Option<Vec<String>>,
    /// Whether the domain is retired, which cannot be undone.
    #[serde(default)]
    pub retire: bool,
    /// Why, in the administrator's words: required.
    pub reason: String,
}

/// The body of `POST {base}/operator/pseudonym-domains/{id}/send`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SendPseudonyms {
    /// Why, in the administrator's words: required.
    pub reason: String,
}

/// The body of `POST {base}/operator/pseudonyms`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Mint {
    /// The person's id; a merged person is resolved to its survivor.
    pub person: String,
    /// The pseudonymisation domain's id.
    pub domain: String,
}

/// What `POST {base}/operator/pseudonyms` answers with.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Minted {
    /// The person the pseudonym belongs to: the survivor.
    pub person: String,
    /// The pseudonymisation domain's id.
    pub domain: String,
    /// Whether this request made it; `false` when the person had one.
    pub created: bool,
}

/// The body of `POST {base}/operator/pseudonyms/return`, which no `Debug`
/// rendering shows the pseudonym or the identifier of.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Return {
    /// The pseudonymisation domain's namespace.
    pub namespace: String,
    /// The pseudonym the patient had, which the store no longer holds.
    pub pseudonym: String,
    /// The system of an identifier the patient is known by.
    pub system: String,
    /// That identifier's value.
    pub value: String,
    /// Why, in the steward's words: required, at most [`MAX_REASON`]
    /// characters.
    pub reason: String,
}

impl fmt::Debug for Return {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Return")
            .field("namespace", &self.namespace)
            .field("system", &self.system)
            .finish_non_exhaustive()
    }
}

/// What `POST {base}/operator/pseudonyms/return` answers with.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct GivenBack {
    /// The patient the pseudonym leads to.
    pub person: String,
    /// The merge a revert undoes to take it back, `None` when the patient had
    /// the pseudonym already and nothing was written.
    pub merge: Option<String>,
}

/// The body of `POST {base}/operator/pseudonyms/resolve`, which no `Debug`
/// rendering shows the pseudonym of.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Resolve {
    /// The pseudonymisation domain's namespace.
    pub namespace: String,
    /// The pseudonym.
    pub pseudonym: String,
    /// Why, in the steward's words: required, at most [`MAX_REASON`]
    /// characters.
    pub reason: String,
}

impl fmt::Debug for Resolve {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Resolve")
            .field("namespace", &self.namespace)
            .field("reason", &self.reason.chars().count())
            .finish_non_exhaustive()
    }
}

/// What `POST {base}/operator/pseudonyms/resolve` answers with.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Resolution {
    /// The person the pseudonym resolves to: the survivor.
    pub person: String,
    /// The steward action that records the disclosure.
    pub action: String,
}

/// The most questions `GET {base}/operator/pseudonyms/questions` lists.
pub const QUESTIONS: u32 = 50;

/// The query string of `GET {base}/operator/pseudonyms/questions`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PseudonymQuestionQuery {
    /// Only the questions with these ids, separated by commas.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ids: Option<String>,
}

/// What `GET {base}/operator/pseudonyms/questions` answers with.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PseudonymQuestions {
    /// How many are open.
    pub total: u64,
    /// The first of them, [`QUESTIONS`] at most: those about a pseudonym its patient has
    /// meanwhile, then the oldest.
    pub rows: Vec<PseudonymQuestion>,
    /// The latest answered with the first patient, who had the pseudonym, [`QUESTIONS`] at
    /// most: a wrong one is answered again.
    pub answered: Vec<PseudonymQuestion>,
}

/// A pseudonym that can be of each of the patients who were one person, and whose it is.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PseudonymQuestion {
    /// The question's id.
    pub id: String,
    /// The namespace of the pseudonymisation domain.
    pub namespace: String,
    /// The name of that domain.
    pub name: String,
    /// The pseudonym, masked to its last characters.
    pub last: Masked,
    /// When the pseudonym was made, RFC 3339 UTC.
    pub made_at: String,
    /// When the question was asked, RFC 3339 UTC.
    pub asked_at: String,
    /// Whether the pseudonym is named at nobody meanwhile, as a former one is that was made while
    /// the records of both were one patient; else it is the first patient's until the answer.
    pub aside: bool,
    /// Whom alone it was made for, a hint and no answer: what was filed under it while all
    /// were one person can be of each. Absent when it was made for more, or nobody can tell.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub made_for: Option<Place>,
    /// The first patient, absent once they are erased.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub first: Option<QuestionedPatient>,
    /// Every other patient it can be of; one who is erased or one person with the first is not
    /// among them.
    pub others: Vec<QuestionedPatient>,
}

/// A patient a pseudonym can be of.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct QuestionedPatient {
    /// The person.
    pub person: String,
    /// What a list shows of them.
    pub summary: Summary,
    /// Their numbers, masked, by domain: what tells two patients of one name and one birth
    /// date apart.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub numbers: Vec<MaskedIdentifier>,
}

/// Whose the pseudonym of a question is: `first`, `neither`, or the person of one of the others.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Place {
    /// The first patient's, who gets it beside the one they have.
    First,
    /// What is filed under it is a mix of more than one, or nobody can tell, for good: it stays
    /// at nobody, the question closes, and a person has to move the documents. When the first
    /// patient has it (`aside` is false), their record is empty until that is done.
    Neither,
    /// The other patient's with this person id, who gets it beside the one they have.
    #[serde(untagged)]
    Other(String),
}

/// What `POST {base}/operator/pseudonyms/questions/{id}/answer` takes.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PlaceAnswer {
    /// Whose it is.
    pub whose: Place,
    /// Why, at most [`MAX_REASON`] characters.
    pub reason: String,
}

/// What `POST {base}/operator/pseudonyms/questions/{id}/answer` answers with.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PlaceAnswered {
    /// The steward action that records it.
    pub action: String,
    /// The merge an undo takes back; absent when nobody was given the pseudonym.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub merge: Option<String>,
}

#[cfg(test)]
mod tests {
    use super::{Resolve, Return};

    #[test]
    fn a_return_shows_no_pseudonym_and_no_number_in_its_debug() {
        let given = Return {
            namespace: String::from("urn:oid:2.999.9.1"),
            pseudonym: String::from("synthetic-pseudonym"),
            system: String::from("urn:oid:2.999.1.1"),
            value: String::from("synthetic-number"),
            reason: String::from("restored"),
        };
        let shown = format!("{given:?}");
        assert!(!shown.contains("synthetic"), "{shown}");
    }

    #[test]
    fn a_resolve_shows_no_pseudonym_in_its_debug() {
        let resolve = Resolve {
            namespace: String::from("urn:oid:2.999.9.1"),
            pseudonym: String::from("3f0c2a5e-0000-4000-8000-000000000001"),
            reason: String::from("Synthfamily asked by phone"),
        };
        assert!(!format!("{resolve:?}").contains("3f0c2a5e"));
    }
}
