// SPDX-FileCopyrightText: Cadasto B.V.
// SPDX-License-Identifier: BUSL-1.1

//! `ferropix pseudonym return`: gives the pseudonyms of a list back to their
//! patients after a restore of an older store ([`crate::feed::returned`]).
//!
//! The list is one JSON object to a line, as the consumer that kept both the
//! pseudonym and the patient's number wrote it. It is read whole before
//! anything is asked of the store. Each line is then its own transaction with
//! its own audit record, so a list can run again. Without `--apply` each
//! transaction is dropped. A line is answered by its place in the list, and no
//! answer or error names a number or a pseudonym. No specification governs
//! it: our own design (#1280).

use std::collections::BTreeMap;
use std::path::Path;

use ferropix_operator_api::pseudonym::MAX_REASON;
use ihe_atna::balp::Outcome;
use serde::Deserialize;
use uuid::Uuid;

use crate::audit::{self, Unrecorded, records};
use crate::feed::returned::{self, Asked, ReturnError, Returned};
use crate::feed::{Context, FeedError};
use crate::store::record::{Channel, PersonId};
use crate::store::{Store, StoreError};

/// Why the command stopped.
#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum GiveBackError {
    /// The list cannot be read.
    #[error("the list cannot be read")]
    File(#[source] std::io::Error),
    /// A line is not what the command reads. The line's number alone is
    /// named, since the parser's error quotes the line.
    #[error(
        "line {0} of the list is no JSON object of `namespace`, `pseudonym`, `system` and `value`"
    )]
    Line(usize),
    /// No steward is named.
    #[error("--steward names nobody")]
    Steward,
    /// The reason is blank or too long.
    #[error("--reason says why, in at most 500 characters")]
    Reason,
    /// The store refused.
    #[error("the store refused")]
    Store(#[from] StoreError),
    /// A line could not be written.
    #[error("line {line} could not be written")]
    Feed {
        /// The line.
        line: usize,
        /// Why.
        source: FeedError,
    },
    /// The audit record of a line could not be kept, so nothing of the line
    /// was.
    #[error("the audit record of line {line} could not be kept")]
    Audit {
        /// The line.
        line: usize,
        /// Why.
        source: Unrecorded,
    },
}

/// One line of the list.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Entry {
    /// The namespace of the pseudonymisation domain.
    namespace: String,
    /// The pseudonym.
    pseudonym: String,
    /// The system of the patient's identifier.
    system: String,
    /// The identifier's value.
    value: String,
}

/// Who gives the pseudonyms back, and why.
#[derive(Debug, Clone)]
pub struct Order {
    /// The steward, as the command names them.
    steward: String,
    /// The reason.
    reason: String,
    /// Whether the changes are kept.
    apply: bool,
}

impl Order {
    /// Returns the order of `steward` for `reason`, which only checks unless
    /// `apply`.
    ///
    /// # Errors
    ///
    /// Returns [`GiveBackError::Steward`] and [`GiveBackError::Reason`] for a
    /// blank steward and a blank or too long reason.
    pub fn new(steward: &str, reason: &str, apply: bool) -> Result<Self, GiveBackError> {
        let (steward, reason) = (steward.trim(), reason.trim());
        if steward.is_empty() {
            return Err(GiveBackError::Steward);
        }
        if reason.is_empty() || reason.chars().count() > MAX_REASON {
            return Err(GiveBackError::Reason);
        }
        Ok(Self {
            steward: steward.to_owned(),
            reason: reason.to_owned(),
            apply,
        })
    }
}

/// The pseudonyms to give back, each with its line.
pub struct List(Vec<(usize, Entry)>);

impl std::fmt::Debug for List {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_tuple("List").field(&self.0.len()).finish()
    }
}

impl List {
    /// Reads the list in the file at `path`.
    ///
    /// # Errors
    ///
    /// Returns [`GiveBackError::File`] and [`GiveBackError::Line`].
    pub fn read(path: &Path) -> Result<Self, GiveBackError> {
        Self::parse(&std::fs::read_to_string(path).map_err(GiveBackError::File)?)
    }

    /// Reads the list `text` holds, passing over blank lines.
    ///
    /// # Errors
    ///
    /// Returns [`GiveBackError::Line`] for the first line that does not read.
    pub fn parse(text: &str) -> Result<Self, GiveBackError> {
        text.lines()
            .zip(1_usize..)
            .filter(|(line, _)| !line.trim().is_empty())
            .map(|(line, number)| {
                serde_json::from_str(line)
                    .map(|entry| (number, entry))
                    .map_err(|_quotes_the_line| GiveBackError::Line(number))
            })
            .collect::<Result<_, _>>()
            .map(Self)
    }
}

/// Gives back what `list` holds as `order` says, recorded as the server
/// reached at `public_base_url`, and hands each answer to `say` as it is
/// known. Returns how many lines were refused.
///
/// # Errors
///
/// Returns the [`GiveBackError`] that stopped the command; what `say` was
/// told before it stands.
pub async fn run(
    store: &Store,
    public_base_url: &url::Url,
    list: List,
    order: &Order,
    say: &mut (dyn FnMut(String) + Send),
) -> Result<usize, GiveBackError> {
    say(String::from("line\toutcome\tperson\tmerge"));
    let context = Context {
        actor: order.steward.clone(),
        channel: Channel::Fhir,
        request_id: None,
    };
    let call = records::Call::of_command(&order.steward, public_base_url);
    let mut refused = 0;
    // A check writes nothing, so a value the list gives to two patients is found here.
    let mut checked: BTreeMap<Uuid, PersonId> = BTreeMap::new();
    for (line, entry) in list.0 {
        let given = match Uuid::try_parse(&entry.pseudonym) {
            Err(_no_uuid) => Err(ReturnError::NotAPseudonym),
            Ok(value) => {
                let asked = Asked {
                    namespace: entry.namespace,
                    value,
                    system: entry.system,
                    number: entry.value,
                    reason: order.reason.clone(),
                };
                Box::pin(one(
                    (store, public_base_url),
                    (&asked, &context, &call),
                    line,
                    order.apply,
                ))
                .await?
                .and_then(|given| match checked.insert(value, given.person) {
                    Some(before) if before != given.person => Err(ReturnError::Another),
                    _ => Ok(given),
                })
            }
        };
        match given {
            Ok(given) => say(answer(line, &given, order.apply)),
            Err(why) => {
                refused += 1;
                say(format!("{line}\trefused: {why}\t-\t-"));
            }
        }
    }
    Ok(refused)
}

/// Gives one pseudonym back, or only looks whether it could be, and returns
/// what was done or why it was refused.
async fn one(
    (store, public_base_url): (&Store, &url::Url),
    (asked, context, call): (&Asked, &Context, &records::Call),
    line: usize,
    apply: bool,
) -> Result<Result<Returned, ReturnError>, GiveBackError> {
    let (mut transaction, given) = match returned::give(store, asked, context).await {
        Ok(given) => given,
        Err(ReturnError::Feed(error)) if error.retryable() => {
            return Ok(Err(ReturnError::Changed));
        }
        Err(ReturnError::Feed(source)) => return Err(GiveBackError::Feed { line, source }),
        Err(refused) => return Ok(Err(refused)),
    };
    if !apply || given.merge.is_none() {
        return Ok(Ok(given));
    }
    let exchange = records::pseudonym_minted(
        call,
        &format!("Patient/{}", given.person.uuid()),
        &asked.namespace,
        Outcome::Success,
    );
    audit::enlist_for(&mut transaction, store, public_base_url, &[exchange])
        .await
        .map_err(|source| GiveBackError::Audit { line, source })?;
    transaction.commit().await.map_err(StoreError::from)?;
    Ok(Ok(given))
}

/// The line that says what came of `line`.
fn answer(line: usize, given: &Returned, apply: bool) -> String {
    let person = given.person.uuid();
    match given.merge {
        None => format!("{line}\talready there\t{person}\t-"),
        Some(merge) if apply => format!("{line}\tgiven back\t{person}\t{merge}"),
        Some(_) => format!("{line}\twould be given back\t{person}\t-"),
    }
}

#[cfg(test)]
mod tests {
    use super::{GiveBackError, List, Order};

    /// A line of the list with `pseudonym` as its value.
    fn line(pseudonym: &str) -> String {
        format!(
            r#"{{"namespace":"urn:oid:2.999.7.1","pseudonym":"{pseudonym}","system":"urn:oid:2.999.1.1","value":"H-1"}}"#
        )
    }

    #[test]
    fn a_list_is_read_line_by_line_and_blank_lines_are_passed_over() {
        let text = format!("{}\n\n{}\n", line("a"), line("b"));
        let list = List::parse(&text).expect("the list reads");
        let numbers: Vec<usize> = list.0.iter().map(|(number, _)| *number).collect();
        assert_eq!(vec![1, 3], numbers);
    }

    #[test]
    fn a_line_that_does_not_read_is_named_by_its_number_alone() {
        let text = format!("{}\n{{\"value\":\"synthetic-number\"}}", line("a"));
        let error = List::parse(&text).expect_err("the second line has no pseudonym");
        assert!(matches!(error, GiveBackError::Line(2)));
        assert!(!format!("{error} {error:?}").contains("synthetic-number"));
    }

    #[test]
    fn a_list_shows_no_value_in_its_debug() {
        let list = List::parse(&line("synthetic-pseudonym")).expect("the list reads");
        assert_eq!("List(1)", format!("{list:?}"));
    }

    #[test]
    fn an_order_names_its_steward_and_its_reason() {
        assert!(matches!(
            Order::new(" ", "restored", false),
            Err(GiveBackError::Steward)
        ));
        for reason in [" ", &"a".repeat(501)] {
            assert!(matches!(
                Order::new("steward", reason, false),
                Err(GiveBackError::Reason)
            ));
        }
    }
}
