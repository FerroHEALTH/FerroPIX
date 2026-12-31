// SPDX-FileCopyrightText: Cadasto B.V.
// SPDX-License-Identifier: BUSL-1.1

//! The merges: a steward's merge and its revert, and the merges made.
//!
//! `GET {base}/operator/merges/preview`, `POST {base}/operator/merges` and
//! `POST {base}/operator/merges/{id}/revert` preview, make and revert a
//! merge; `GET {base}/operator/merges`, `POST {base}/operator/merges/filter`
//! and `GET {base}/operator/merges/{id}` read the merges made.
//!
//! The preview answers the whole effect and writes nothing; the merge and
//! the revert carry the versions the steward read, so a decision made on a
//! stale screen is refused with `409`. Only the latest merge whose survivor
//! is a person can be reverted, so reverts unwind in order. No specification
//! governs the merge screens: our own design; PMIR 1.6.0 §2:3.93.4.1.3
//! admits the local unmerge policy.

use serde::{Deserialize, Serialize};

use crate::candidate::{IdentifierConflict, PersonIdentifier};
use crate::patient::{Masked, Summary};
use crate::person::Whose;

/// The query of `GET {base}/operator/merges/preview`: the two persons of a
/// merge, or the merge a revert would undo.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PreviewQuery {
    /// The person that would survive.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub survivor: Option<String>,
    /// The person that would be merged into it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub merged: Option<String>,
    /// The merge a revert would undo, in place of the two persons.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub revert: Option<String>,
}

/// One person of a merge, as the preview names it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Party {
    /// The person's id.
    pub id: String,
    /// The person's version, which a merge or a revert carries back: an
    /// opaque digest of the person and its records, which names no time and
    /// no order.
    pub version: String,
    /// The person's name, birth date and sex: what the PDQm Supplier serves
    /// for it, or for a person merged away what its records stated when they
    /// moved.
    pub summary: Summary,
    /// When the person was created, RFC 3339 UTC.
    pub created_at: String,
    /// The identifiers the person holds, masked.
    pub identifiers: Vec<PersonIdentifier>,
}

/// A pseudonym that resolves to another person after the change.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PseudonymMove {
    /// The pseudonymisation domain's namespace.
    pub namespace: String,
    /// The domain's name.
    pub name: String,
    /// The pseudonym, masked: its last characters.
    pub last: Masked,
}

/// What `GET {base}/operator/merges/preview` answers with: the whole effect
/// of a merge, or of a revert, written nowhere.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Preview {
    /// The person that survives the merge.
    pub survivor: Party,
    /// The person merged into it, or reactivated by a revert; none for the
    /// revert of a Source's merge that joined no two persons.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub merged: Option<Party>,
    /// The merge a revert undoes.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub revert: Option<String>,
    /// The reason the merge was made, for a revert.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
    /// For a revert, the later merge of the survivor that has to be
    /// reverted first, when there is one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub first_revert: Option<String>,
    /// The domains in which the two persons hold different identifiers and a
    /// person has one, the survivor's first; a merge is refused while there
    /// is one. A revert's preview names none.
    pub conflicts: Vec<IdentifierConflict>,
    /// The identifiers that move from one person to the other, masked.
    pub identifiers: Vec<PersonIdentifier>,
    /// For a revert, the identifiers that joined the survivor since the merge
    /// and stay, masked: FerroPIX does not decide whose they are.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub stays: Vec<PersonIdentifier>,
    /// For a revert, the identifiers it removes, masked: FerroPIX knows them
    /// from the merge message alone, and the Source's next feed adds them.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub removes: Vec<PersonIdentifier>,
    /// The pseudonyms that resolve to the other person afterwards.
    pub pseudonyms: Vec<PseudonymMove>,
    /// The PMIR subscriptions the change is announced to.
    pub subscriptions: u64,
    /// The candidates between the two persons' records the merge closes as
    /// linked.
    pub candidates: Vec<String>,
}

/// The body of `POST {base}/operator/merges`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct NewMerge {
    /// The person that survives.
    pub survivor: String,
    /// The survivor's version as the steward read it.
    pub survivor_version: String,
    /// The person merged into it.
    pub merged: String,
    /// The merged person's version as the steward read it.
    pub merged_version: String,
    /// Why, required and at most 500 characters.
    pub reason: String,
}

/// The body of `POST {base}/operator/merges/{id}/revert`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Revert {
    /// The survivor's version as the steward read it.
    pub survivor_version: String,
    /// Whose a pseudonym is that was made while the merge stood, the survivor being this
    /// patient; needed when there is one, refused with `whose-pseudonym` without it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pseudonyms: Option<Whose>,
    /// Why, required and at most 500 characters.
    pub reason: String,
}

/// What a merge or a revert answers with.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Outcome {
    /// The merge made, or reverted.
    pub merge: String,
    /// The steward action that records it.
    pub action: String,
    /// The surviving person.
    pub survivor: String,
    /// The person merged, or reactivated; none for the revert of a merge that
    /// joined no two persons.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub merged: Option<String>,
    /// How many identifiers moved.
    pub moved: u64,
    /// How many identifiers a revert removed.
    #[serde(default)]
    pub removed: u64,
}

/// How a merge was made.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MergeKind {
    /// A steward merged the persons.
    Steward,
    /// The Source stated the duplicate (PIXm 3.1.0 §2:3.104.4.2.3).
    Source,
    /// A shared authoritative identifier joined the persons.
    Deterministic,
    /// The scorer linked the persons on its own.
    Probabilistic,
}

/// Whether a merge stands or was undone.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MergeState {
    /// The merge stands.
    Active,
    /// The merge was reverted.
    Undone,
}

/// The filters of the merges that identify no one, the query string of
/// `GET {base}/operator/merges`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MergeQuery {
    /// Only merges of this kind.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub kind: Option<MergeKind>,
    /// Only merges made by this actor: a steward or a Source's client id.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub actor: Option<String>,
    /// Only merges in this state.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub state: Option<MergeState>,
    /// The merges skipped before this page.
    #[serde(default)]
    pub offset: u32,
    /// The merges a page holds, at most [`crate::persons::MAX_LIMIT`].
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub limit: Option<u32>,
}

/// The body of `POST {base}/operator/merges/filter`: the filters of
/// [`MergeQuery`] and the text.
#[derive(Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MergeFilter {
    /// A merge id's or a party's id's first characters, or words each of
    /// which starts a family or a given name of a party.
    pub text: String,
    /// Only merges of this kind.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub kind: Option<MergeKind>,
    /// Only merges made by this actor.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub actor: Option<String>,
    /// Only merges in this state.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub state: Option<MergeState>,
    /// The merges skipped before this page.
    #[serde(default)]
    pub offset: u32,
    /// The merges a page holds, at most [`crate::persons::MAX_LIMIT`].
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub limit: Option<u32>,
}

impl std::fmt::Debug for MergeFilter {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("MergeFilter")
            .field("text", &"***")
            .field("kind", &self.kind)
            .field("actor", &self.actor)
            .field("state", &self.state)
            .field("offset", &self.offset)
            .field("limit", &self.limit)
            .finish()
    }
}

/// One person of a merge as a list shows it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MergeParty {
    /// The person's id.
    pub id: String,
    /// The person's name, birth date and sex: what the PDQm Supplier serves
    /// for it, or for a person merged away what its records stated when they
    /// moved.
    pub summary: Summary,
}

/// One merge of the list.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MergeRow {
    /// The merge's id.
    pub id: String,
    /// The person that survived.
    pub survivor: MergeParty,
    /// The person merged into it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub merged: Option<MergeParty>,
    /// How the merge was made.
    pub kind: MergeKind,
    /// Who made it: a steward or a Source's client id.
    pub made_by: String,
    /// When, RFC 3339 UTC.
    pub made_at: String,
    /// Whether it stands.
    pub state: MergeState,
    /// Whether it is the survivor's latest merge that stands, the only one
    /// a revert may undo.
    pub latest: bool,
}

/// What `GET {base}/operator/merges` and `POST {base}/operator/merges/filter`
/// answer with: one page, the newest first.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Merges {
    /// How many merges the filter admits.
    pub total: u64,
    /// The merges skipped before this page.
    pub offset: u32,
    /// The offset of the next page, when merges follow this one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub next: Option<u32>,
    /// The merges of this page.
    pub rows: Vec<MergeRow>,
}

/// The channel a notification of a merge went out on.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum NoticeChannel {
    /// An ITI-93 message to a PMIR subscriber.
    Pmir,
    /// An ITI-10 notification to an HL7 v2 consumer.
    Hl7v2,
}

/// One notification the merge's transaction wrote to the outbox.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Notice {
    /// The channel.
    pub channel: NoticeChannel,
    /// Where it goes: the subscription's endpoint or the consumer's name.
    pub destination: String,
    /// When it was delivered, RFC 3339 UTC.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub delivered_at: Option<String>,
    /// When the outbox gave it up, RFC 3339 UTC.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub abandoned_at: Option<String>,
}

/// What `GET {base}/operator/merges/{id}` answers with: one merge, its
/// decision and what it changed.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MergeRecord {
    /// The merge, as the list shows it.
    pub merge: MergeRow,
    /// The reason given.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
    /// The pair whose decision made the merge.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub candidate: Option<String>,
    /// That pair's score.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub score: Option<f64>,
    /// The request the merge was made in.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub request_id: Option<String>,
    /// Who undid it, when it was undone.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub undone_by: Option<String>,
    /// When it was undone, RFC 3339 UTC.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub undone_at: Option<String>,
    /// Why it was undone.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub undo_reason: Option<String>,
    /// The survivor's later merge that has to be undone first, when there is
    /// one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub first_undo: Option<String>,
    /// The identifiers the merge moved to the survivor, masked.
    pub moved: Vec<PersonIdentifier>,
    /// How many identifiers the survivor holds now.
    pub survivor_identifiers: u64,
    /// The pseudonyms of the merged person, which resolve to the survivor
    /// while the merge stands.
    pub pseudonyms: Vec<PseudonymMove>,
    /// The notifications the merge's transaction wrote, while the outbox
    /// keeps them: it prunes a settled one after its retention.
    pub notices: Vec<Notice>,
    /// The open pairs the merge closed as linked.
    pub closed: Vec<String>,
}
