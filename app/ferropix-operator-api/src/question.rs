// SPDX-FileCopyrightText: Cadasto B.V.
// SPDX-License-Identifier: BUSL-1.1

//! The questions a message about another person asks: `GET {base}/operator/questions`, one of
//! them, and a steward's answer and its undo.
//!
//! A message under a number of a `local` domain whose patient has another given name and
//! another birth date waits until a steward says whether both are one patient. It shows both,
//! so reading it is a read of the person who has the number. No specification governs these
//! documents: our own design.

use std::fmt;

use serde::{Deserialize, Serialize};

use crate::candidate::CandidateRecord;
use crate::patient::{Channel, Demographics, DomainRef, Masked, Summary};

/// The questions of a page when the request states no limit.
pub const PAGE: u32 = 50;

/// The most questions of a page.
pub const MAX_LIMIT: u32 = 100;

/// Where a question stands.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum State {
    /// It waits for a steward.
    Open,
    /// A steward said that both are one patient, and what waited was applied.
    OnePatient,
    /// A steward said that they are two, and what waited was deleted.
    AnotherPatient,
    /// A steward said that what waited was of neither, and it was deleted.
    Neither,
}

/// Which questions a page lists.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct QuestionQuery {
    /// Lists the answered questions, the last answered first, in place of the open ones.
    #[serde(default)]
    pub answered: bool,
    /// The questions to skip.
    #[serde(default)]
    pub offset: u32,
    /// The questions of the page, [`PAGE`] when absent and at most [`MAX_LIMIT`].
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub limit: Option<u32>,
}

/// The numbers two patients have in one `authoritative` domain, masked.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct NumberPair {
    /// The domain.
    pub domain: DomainRef,
    /// Those of the first patient.
    pub first: Vec<Masked>,
    /// Those of the second patient.
    pub second: Vec<Masked>,
    /// Whether they are the same; absent when one of the two states none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub same: Option<bool>,
}

/// One question of the list.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
#[expect(
    clippy::struct_excessive_bools,
    reason = "each field is one fact of the question, which the list reads by its name"
)]
pub struct QuestionRow {
    /// The question's id.
    pub id: String,
    /// Where it stands.
    pub state: State,
    /// The domain of the number.
    pub domain: DomainRef,
    /// The patient who has the number.
    pub held: Summary,
    /// The person of the messages that wait; absent once it is answered.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub said: Option<Summary>,
    /// When it was first asked, RFC 3339 UTC.
    pub asked_at: String,
    /// When a message last asked it, RFC 3339 UTC.
    pub last_at: String,
    /// How many messages asked it.
    pub times: u64,
    /// Whether the number was merged into another one since, so that only `another-patient`
    /// can be answered.
    #[serde(default)]
    pub joined: bool,
    /// Whether the number passed on to another patient since, so that only `another-patient`
    /// can be answered, and a change of the former patient has to be sent again.
    #[serde(default)]
    pub passed: bool,
    /// Whether it asks whose the number is, which another patient had before or which was removed
    /// once.
    #[serde(default)]
    pub whose: bool,
    /// The death that waits; absent when none does, and once it is answered.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub death: Option<Death>,
    /// Whether the one thing it asks is whether the patient lives, as [`Question::lives`] says.
    #[serde(default)]
    pub lives: bool,
    /// When it was answered, RFC 3339 UTC.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub answered_at: Option<String>,
}

/// What `GET {base}/operator/questions` answers with.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Questions {
    /// The questions the filter admits, on every page.
    pub total: u64,
    /// The questions skipped before this page.
    pub offset: u32,
    /// The offset of the next page, absent on the last.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub next: Option<u32>,
    /// The questions: of the open ones those that report a death, then the others, the
    /// oldest first.
    pub rows: Vec<QuestionRow>,
}

/// One message that waits.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct WaitingMessage {
    /// Its id.
    pub id: String,
    /// When it was received, RFC 3339 UTC.
    pub received_at: String,
    /// The channel it came in on.
    pub channel: Channel,
    /// The kinds of change it states, a death first.
    pub kinds: Vec<Kind>,
    /// The death it reports itself.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub death: Option<Death>,
    /// What it states of the patient, without an identifier.
    pub demographics: Demographics,
}

/// What `GET {base}/operator/questions/{id}` answers with.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
#[expect(
    clippy::struct_excessive_bools,
    reason = "each field is one fact of the question, which the page reads by its name"
)]
pub struct Question {
    /// The question's id.
    pub id: String,
    /// Where it stands.
    pub state: State,
    /// When it was first asked, RFC 3339 UTC.
    pub asked_at: String,
    /// When a message last asked it, RFC 3339 UTC.
    pub last_at: String,
    /// How many messages asked it.
    pub times: u64,
    /// Whether the number was merged into another one since, so that only `another-patient`
    /// can be answered.
    #[serde(default)]
    pub joined: bool,
    /// Whether the number passed on to another patient since, so that only `another-patient`
    /// can be answered, and a change of the former patient has to be sent again.
    #[serde(default)]
    pub passed: bool,
    /// The death that waits; absent when none does, and once it is answered.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub death: Option<Death>,
    /// What each answer stores of the death that waits; absent when none does.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stores: Option<Stores>,
    /// When it was answered, RFC 3339 UTC.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub answered_at: Option<String>,
    /// The record that has the number, with its person, as it is now.
    pub record: CandidateRecord,
    /// The death the record holds.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub held_death: Option<Death>,
    /// The national numbers of the record beside those the messages state; once both were said
    /// to be one, those of the patient before beside those of the record.
    #[serde(default)]
    pub numbers: Vec<NumberPair>,
    /// The person the messages that wait state together, each part as it was last stated;
    /// absent once it is answered.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub said: Option<Demographics>,
    /// Whether it asks whose the number is, which another patient had before or which was removed
    /// once: `another-patient` gives it to a new record with what waits, and `neither`
    /// stores nothing of it. Neither answer is undone.
    #[serde(default)]
    pub passes_on: bool,
    /// Whether the one thing they ask is whether the patient lives whose death an answer kept:
    /// `one-patient` takes the death out, and `another-patient` says that it stays.
    #[serde(default)]
    pub lives: bool,
    /// The messages that wait, in the order they came in: none once it is answered.
    pub messages: Vec<WaitingMessage>,
    /// The patient the record held before both were said to be one, whom an undo brings back.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub before: Option<Demographics>,
    /// The death that patient had.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub before_death: Option<Death>,
    /// Whether the record changed since both were said to be one, so that it cannot be undone.
    #[serde(default)]
    pub changed: bool,
    /// Whom `one-patient` can join to the person of the record; absent when nobody else has a
    /// national number the messages state, and once it is answered.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub joins: Option<Joins>,
}

/// The other persons who have a national number the messages state, whose records an answer
/// `one-patient` can join to the person of the record.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Joins {
    /// The names of the domains their records are in, each once.
    pub sources: Vec<String>,
    /// How many records they have.
    pub records: u64,
    /// Whether one of them and the person of the record both have a pseudonym in one
    /// pseudonymisation domain, so that the joined person has two.
    pub pseudonyms: bool,
}

/// A death that waiting messages report.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Death {
    /// The day it states, `YYYY`, `YYYY-MM` or `YYYY-MM-DD`; absent when it states none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub date: Option<String>,
}

impl fmt::Debug for Death {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Death").finish_non_exhaustive()
    }
}

/// The death the number has after each answer that stores what waits. The newest word holds, by the
/// time of the event where the messages state one, so it can be that the patient lives.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Stores {
    /// After `one-patient`; absent when the patient is stored as living.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub one: Option<Death>,
    /// After `another-patient`, where [`Question::passes_on`] says that it stores what waits;
    /// absent when the patient is stored as living.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub another: Option<Death>,
}

/// A kind of change a waiting message states.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Kind {
    /// The patient died.
    Death,
    /// The patient lives, where the patient held or another message that waits died.
    Lives,
    /// A name, the birth date or the sex.
    Correction,
    /// An address or a contact point.
    Address,
    /// None of these.
    Other,
}

/// Whether both are one patient.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Verdict {
    /// They are: what waits is applied.
    OnePatient,
    /// They are not: what waits is deleted.
    AnotherPatient,
    /// What waits is of neither patient, where the question asks whose the number is: nothing of
    /// it is stored, and the number stays with its patient.
    Neither,
}

/// What `POST {base}/operator/questions/{id}/answer` takes.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Answer {
    /// Whether both are one patient.
    pub verdict: Verdict,
    /// The version of the record you read.
    pub version: i32,
    /// The id of the last message you read.
    pub message: String,
    /// Why, at most 500 characters.
    pub reason: String,
}

/// What `POST {base}/operator/questions/{id}/undo` takes.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Undo {
    /// The version of the record you read.
    pub version: i32,
    /// Why, at most 500 characters.
    pub reason: String,
}

/// What an answer and an undo answer with.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Answered {
    /// The steward action that records it.
    pub action: String,
    /// The person the record is in.
    pub person: String,
    /// Whether the answer changed what the record holds: what waited can be older than what
    /// its Source sent since.
    pub written: bool,
}
