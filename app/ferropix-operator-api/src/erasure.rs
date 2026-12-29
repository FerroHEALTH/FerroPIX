// SPDX-FileCopyrightText: Cadasto B.V.
// SPDX-License-Identifier: BUSL-1.1

//! The erasure of one record of a Source (GDPR Art. 17), behind a scope of its own.
//!
//! An administrator first reads what goes with the record, then states it again with the
//! ground. No specification governs the documents: our own design.

use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Serialize};

/// The body of `POST {base}/operator/erasures/preview`.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ErasureQuestion {
    /// The body the erasure is for, as the identifier domain names it (`answered_by`).
    pub body: String,
    /// The system of the record's identifier domain.
    pub system: String,
    /// The id of the record.
    pub record: String,
    /// The number the record has in that domain now, so that a wrong id is noticed.
    pub number: String,
}

impl std::fmt::Debug for ErasureQuestion {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ErasureQuestion")
            .field("body", &self.body)
            .field("system", &self.system)
            .field("record", &self.record)
            .finish_non_exhaustive()
    }
}

/// What `POST {base}/operator/erasures/preview` answers with: what goes with the record.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ErasurePreview {
    /// The record and those its Source replaced with it, each id with its version.
    pub records: BTreeMap<String, u32>,
    /// The ids of the persons who go, none while another record is left.
    pub persons: BTreeSet<String>,
    /// The pseudonymisation domains in which they have a pseudonym, each namespace with
    /// the name of its domain.
    pub pseudonym_domains: BTreeMap<String, String>,
    /// What the administrator has to check or do themselves.
    pub warnings: Vec<String>,
}

/// The ground of an erasure, a point of GDPR Art. 17(1).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum ErasureGround {
    /// (a), the data is no longer necessary.
    NoLongerNecessary,
    /// (b), the consent is withdrawn.
    ConsentWithdrawn,
    /// (c), the person objects.
    Objection,
    /// (d), the data was processed unlawfully.
    Unlawful,
    /// (e), a legal obligation to erase.
    LegalObligation,
    /// (f), collected from a child.
    Child,
}

/// The body of `POST {base}/operator/erasures`.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct NewErasure {
    /// The body the erasure is for, as the identifier domain names it (`answered_by`).
    pub body: String,
    /// The system of the record's identifier domain.
    pub system: String,
    /// The id of the record.
    pub record: String,
    /// The number the record has in that domain now, so that a wrong id is noticed.
    pub number: String,
    /// What goes, as the preview said it: each record with its version.
    pub records: BTreeMap<String, u32>,
    /// The persons who go, as the preview said them.
    pub persons: BTreeSet<String>,
    /// The ground.
    pub ground: ErasureGround,
    /// The administrator's own number of the case, which holds no number of the patient.
    pub case_number: String,
    /// The namespaces of the pseudonymisation domains whose records of the persons are
    /// dealt with: all the preview gave.
    pub pseudonym_domains: BTreeSet<String>,
    /// That somebody checked that no exception of GDPR Art. 17(3) and no restriction of
    /// Art. 18(1) keeps the record. Nothing is erased while it is false.
    pub exceptions_checked: bool,
}

impl std::fmt::Debug for NewErasure {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("NewErasure")
            .field("body", &self.body)
            .field("system", &self.system)
            .field("record", &self.record)
            .field("ground", &self.ground)
            .finish_non_exhaustive()
    }
}

/// What `POST {base}/operator/erasures` answers with.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ErasureDone {
    /// The act the store keeps, which names no patient.
    pub act: String,
    /// The number of its line in the journal of erasures.
    pub line: u64,
    /// Whether the line is safe. While it is not, no backup may be restored.
    pub line_safe: bool,
    /// How many records went.
    pub records: u64,
    /// How many persons went.
    pub persons: u64,
    /// How many waiting messages were withdrawn.
    pub messages_withdrawn: u64,
    /// The recipients a message of the erasure waits for (GDPR Art. 19).
    pub waiting_for: Vec<String>,
    /// The recipients no message tells, whom the administrator tells.
    pub tell_yourself: Vec<String>,
    /// The subscriptions it ended, since their criteria named the patient.
    pub subscriptions_ended: Vec<SubscriptionEnded>,
    /// What stays, and why.
    pub stays: Vec<Stays>,
    /// What the administrator has to check or do themselves.
    pub warnings: Vec<String>,
}

/// A subscription an erasure ended.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SubscriptionEnded {
    /// Its id.
    pub id: String,
    /// The client it belonged to; absent when none was on record.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub client_id: Option<String>,
    /// The address its messages went to, without a user, a password or a query.
    pub endpoint: String,
}

/// Whom an erased number is taken again for.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum NumberFor {
    /// The number was given to another person.
    AnotherPerson,
    /// The same patient is registered again.
    SamePatient,
}

/// The body of `POST {base}/operator/erased-numbers/accept`.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AcceptNumber {
    /// The system of the number's identifier domain.
    pub system: String,
    /// The number.
    pub value: String,
    /// Whom it is for now.
    pub taken_for: NumberFor,
    /// Why, in words that name no patient.
    pub reason: String,
}

impl std::fmt::Debug for AcceptNumber {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("AcceptNumber")
            .field("system", &self.system)
            .field("taken_for", &self.taken_for)
            .finish_non_exhaustive()
    }
}

/// What `POST {base}/operator/erased-numbers/accept` answers with.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct NumberAccepted {
    /// The number of its line in the journal of erasures.
    pub line: u64,
    /// Whether the line is safe. While it is not, no backup may be restored.
    pub line_safe: bool,
}

/// Something an erasure leaves.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Stays {
    /// What stays.
    pub what: String,
    /// Why, with the article it rests on.
    pub why: String,
}
