// SPDX-FileCopyrightText: Cadasto B.V.
// SPDX-License-Identifier: BUSL-1.1

//! `ferropix pseudonym return`: gives the pseudonyms of a list back to their
//! patients after a restore of an older store ([`crate::feed::returned`]).
//!
//! The list is one JSON object to a line, as the consumer that kept both the
//! pseudonym and the patient's number wrote it. It is read whole, and each line
//! is looked at in a transaction that is dropped, before anything is written.
//! Lines that contradict each other are all refused, since the list alone
//! cannot say which is right: one pseudonym for two patients, or two for one
//! patient in one domain. With `--apply` each other line is then its own
//! transaction with its own audit record, so a list can run again. A line is
//! answered by its place in the list, and no answer or error names a number or a
//! pseudonym. No specification governs
//! it: our own design (#1280).

use std::collections::{BTreeMap, BTreeSet};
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
    /// The store lacks erasures, or its journal, so nothing is given back on it.
    #[error("the store is not whole")]
    Erasures(#[from] crate::feed::erase::journal::JournalError),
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
pub struct List {
    /// The entries.
    entries: Vec<(usize, Entry)>,
    /// Whether the file can be read by others than its owner.
    exposed: bool,
}

impl std::fmt::Debug for List {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_tuple("List").field(&self.entries.len()).finish()
    }
}

impl List {
    /// Reads the list in the file at `path`.
    ///
    /// # Errors
    ///
    /// Returns [`GiveBackError::File`] and [`GiveBackError::Line`].
    pub fn read(path: &Path) -> Result<Self, GiveBackError> {
        let text = std::fs::read_to_string(path).map_err(GiveBackError::File)?;
        let about = std::fs::metadata(path).map_err(GiveBackError::File)?;
        Ok(Self {
            exposed: exposed(&about),
            ..Self::parse(&text)?
        })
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
            .map(|entries| Self {
                entries,
                exposed: false,
            })
    }
}

/// Returns whether others than the owner of the file `about` may read it.
#[cfg(unix)]
fn exposed(about: &std::fs::Metadata) -> bool {
    std::os::unix::fs::PermissionsExt::mode(&about.permissions()) & 0o044 != 0
}

/// Returns `false`: this system gives a file no mode.
#[cfg(not(unix))]
const fn exposed(_about: &std::fs::Metadata) -> bool {
    false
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
    if list.exposed {
        tracing::warn!("others than its owner can read the list, which says who each pseudonym is");
    }
    let context = Context {
        actor: order.steward.clone(),
        channel: Channel::Fhir,
        request_id: None,
        zone: None,
    };
    let mut lines = Vec::with_capacity(list.entries.len());
    for (number, entry) in list.entries {
        lines.push(Box::pin(look(store, (number, entry), order, &context)).await?);
    }
    let contradicted = contradictions(&lines);
    let call = records::Call::of_command(&order.steward, public_base_url);
    say(String::from("line\toutcome\tperson\tmerge"));
    let mut refused = 0;
    for line in lines {
        let number = line.number;
        let given = match (contradicted.get(&number), line.found) {
            (Some(why), _) => Err(why.clone()),
            (None, Err(why)) => Err(why.to_string()),
            (None, Ok(found)) if !order.apply => Ok(found.given),
            (None, Ok(found)) => Box::pin(write(
                (store, public_base_url),
                (&found, &context, &call),
                number,
            ))
            .await?
            .map_err(|why| why.to_string()),
        };
        match given {
            Ok(given) => say(answer(number, &given, order.apply)),
            Err(why) => {
                refused += 1;
                say(format!("{number}\trefused: {why}\t-\t-"));
            }
        }
    }
    Ok(refused)
}

/// One line of the list, as it was looked at before anything is written.
struct Line {
    /// Its place in the list.
    number: usize,
    /// The namespace of the pseudonymisation domain.
    namespace: String,
    /// The pseudonym, in one spelling when it is a UUID.
    pseudonym: String,
    /// The system and the value of the patient's identifier.
    identifier: (String, String),
    /// The patient the identifier names, when it names one.
    patient: Option<PersonId>,
    /// What giving it back would do.
    found: Result<Found, ReturnError>,
}

/// A pseudonym that can be given back, or that the patient has already.
struct Found {
    /// What to give back.
    asked: Asked,
    /// What it would do.
    given: Returned,
}

/// Looks what giving back `entry` would do, and writes nothing.
async fn look(
    store: &Store,
    (number, entry): (usize, Entry),
    order: &Order,
    context: &Context,
) -> Result<Line, GiveBackError> {
    let mut line = Line {
        number,
        namespace: entry.namespace,
        pseudonym: entry.pseudonym,
        identifier: (entry.system, entry.value),
        patient: None,
        found: Err(ReturnError::NotAPseudonym),
    };
    let Ok(value) = Uuid::try_parse(&line.pseudonym) else {
        return Ok(line);
    };
    line.pseudonym = value.to_string();
    let asked = Asked {
        namespace: line.namespace.clone(),
        value,
        system: line.identifier.0.clone(),
        number: line.identifier.1.clone(),
        reason: order.reason.clone(),
    };
    line.found = opened(store, &asked, context, number)
        .await?
        .map(|(_dropped, given)| Found { asked, given });
    line.patient = match &line.found {
        Ok(found) => Some(found.given.person),
        Err(ReturnError::Another { person, .. }) => Some(*person),
        Err(_) => None,
    };
    Ok(line)
}

/// Who a line gives its pseudonym to: a patient the store knows, or the
/// identifier as the list has it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Patient<'a> {
    /// The person.
    Known(PersonId),
    /// The system and the value of an identifier that names nobody, or several.
    Unknown(&'a (String, String)),
}

/// Whose a line says a pseudonym is: the namespace of the domain, and the
/// patient.
type Owner<'a> = (&'a str, Patient<'a>);

/// Returns why each line of `lines` that contradicts another is refused, by its
/// number.
///
/// An identifier that names no patient the store knows counts as a patient of
/// its own, since nothing says it is the one another line names.
fn contradictions(lines: &[Line]) -> BTreeMap<usize, String> {
    let known: BTreeMap<&(String, String), PersonId> = lines
        .iter()
        .filter_map(|line| Some((&line.identifier, line.patient?)))
        .collect();
    let mut owners: BTreeMap<&str, Vec<(usize, Owner<'_>)>> = BTreeMap::new();
    let mut held: BTreeMap<Owner<'_>, Vec<(usize, &str)>> = BTreeMap::new();
    for line in lines {
        let patient = known
            .get(&line.identifier)
            .map_or(Patient::Unknown(&line.identifier), |person| {
                Patient::Known(*person)
            });
        let owner = (line.namespace.as_str(), patient);
        let pseudonym = line.pseudonym.as_str();
        owners
            .entry(pseudonym)
            .or_default()
            .push((line.number, owner));
        held.entry(owner)
            .or_default()
            .push((line.number, pseudonym));
    }
    let mut refused = BTreeMap::new();
    for named in owners.values().filter_map(|said| disagreeing(said)) {
        for number in &named {
            refused.insert(
                *number,
                format!(
                    "lines {} do not agree whose this pseudonym is",
                    place(&named)
                ),
            );
        }
    }
    for named in held.values().filter_map(|said| disagreeing(said)) {
        for number in &named {
            refused.entry(*number).or_insert_with(|| {
                format!(
                    "lines {} give this patient more than one pseudonym",
                    place(&named)
                )
            });
        }
    }
    refused
}

/// Returns the numbers of the lines in `said` when they do not all say the same,
/// `None` when they do.
fn disagreeing<T: Ord>(said: &[(usize, T)]) -> Option<Vec<usize>> {
    let different: BTreeSet<&T> = said.iter().map(|(_, what)| what).collect();
    (different.len() > 1).then(|| said.iter().map(|(number, _)| *number).collect())
}

/// Returns the line numbers `named` as a list to read.
fn place(named: &[usize]) -> String {
    let numbers: Vec<String> = named.iter().map(usize::to_string).collect();
    numbers.join(", ")
}

/// A return with its transaction open.
type Open = (sqlx::Transaction<'static, sqlx::Postgres>, Returned);

/// Gives back what `asked` names in a transaction it leaves open, or returns
/// why it is refused.
async fn opened(
    store: &Store,
    asked: &Asked,
    context: &Context,
    line: usize,
) -> Result<Result<Open, ReturnError>, GiveBackError> {
    match returned::give(store, asked, context).await {
        Err(ReturnError::Feed(error)) if error.retryable() => Ok(Err(ReturnError::Changed)),
        Err(ReturnError::Feed(source)) => Err(GiveBackError::Feed { line, source }),
        answered => Ok(answered),
    }
}

/// Gives back what was `found` for `line` and records it, unless the patient is
/// another one by now.
async fn write(
    (store, public_base_url): (&Store, &url::Url),
    (found, context, call): (&Found, &Context, &records::Call),
    line: usize,
) -> Result<Result<Returned, ReturnError>, GiveBackError> {
    let (mut transaction, given) = match opened(store, &found.asked, context, line).await? {
        Ok(open) => open,
        Err(refused) => return Ok(Err(refused)),
    };
    if given.person != found.given.person {
        return Ok(Err(ReturnError::Changed));
    }
    if given.merge.is_none() {
        return Ok(Ok(given));
    }
    let exchange = records::pseudonym_minted(
        call,
        &format!("Patient/{}", given.person.uuid()),
        &found.asked.namespace,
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
    let beside = if given.beside { " beside another" } else { "" };
    match given.merge {
        None => format!("{line}\talready there{beside}\t{person}\t-"),
        Some(merge) if apply => format!("{line}\tgiven back{beside}\t{person}\t{merge}"),
        Some(_) => format!("{line}\twould be given back{beside}\t{person}\t-"),
    }
}

#[cfg(test)]
mod tests {
    use uuid::Uuid;

    use super::{GiveBackError, Line, List, Order, contradictions};
    use crate::feed::returned::ReturnError;
    use crate::store::record::PersonId;

    /// The lines of a list: the pseudonym, the number and the patient the store
    /// knows by it, each as a letter or a figure.
    fn lines(said: &[(&str, &str, Option<u128>)]) -> Vec<Line> {
        said.iter()
            .zip(1_usize..)
            .map(|((pseudonym, value, patient), number)| Line {
                number,
                namespace: String::from("urn:oid:2.999.7.1"),
                pseudonym: (*pseudonym).to_owned(),
                identifier: (String::from("urn:oid:2.999.1.1"), (*value).to_owned()),
                patient: patient.map(|person| PersonId::from_uuid(Uuid::from_u128(person))),
                found: Err(ReturnError::NoPatient),
            })
            .collect()
    }

    /// The numbers of the lines that contradict another.
    fn refused(lines: &[Line]) -> Vec<usize> {
        contradictions(lines).into_keys().collect()
    }

    #[test]
    fn one_pseudonym_for_two_patients_refuses_each_line_that_gives_it() {
        let list = lines(&[
            ("P", "1", Some(1)),
            ("Q", "3", Some(3)),
            ("P", "2", Some(2)),
        ]);
        let found = contradictions(&list);
        let why = "lines 1, 3 do not agree whose this pseudonym is";
        assert_eq!(vec![1, 3], found.keys().copied().collect::<Vec<_>>());
        assert!(found.values().all(|said| said == why), "{found:?}");
    }

    #[test]
    fn two_pseudonyms_for_one_patient_refuse_both_whatever_number_names_them() {
        let list = lines(&[("P", "1", Some(1)), ("Q", "2", Some(1))]);
        let found = contradictions(&list);
        let why = "lines 1, 2 give this patient more than one pseudonym";
        assert_eq!(2, found.len());
        assert!(found.values().all(|said| said == why), "{found:?}");
    }

    #[test]
    fn a_pseudonym_that_does_not_read_is_still_a_second_one() {
        let list = lines(&[("P", "1", Some(1)), ("no pseudonym", "1", None)]);
        assert_eq!(vec![1, 2], refused(&list));
    }

    #[test]
    fn a_number_nobody_has_is_a_patient_of_its_own() {
        let list = lines(&[("P", "1", Some(1)), ("P", "9", None)]);
        assert_eq!(vec![1, 2], refused(&list));
    }

    #[test]
    fn one_pseudonym_in_two_domains_refuses_both() {
        let mut list = lines(&[("P", "1", Some(1)), ("P", "1", Some(1))]);
        list[1].namespace = String::from("urn:oid:2.999.7.2");
        assert_eq!(vec![1, 2], refused(&list));
    }

    #[test]
    fn a_patient_has_a_pseudonym_in_each_domain() {
        let mut list = lines(&[("P", "1", Some(1)), ("Q", "1", Some(1))]);
        list[1].namespace = String::from("urn:oid:2.999.7.2");
        assert_eq!(Vec::<usize>::new(), refused(&list));
    }

    #[test]
    fn a_line_said_twice_contradicts_nothing() {
        let list = lines(&[
            ("P", "1", Some(1)),
            ("P", "1", Some(1)),
            ("P", "2", Some(1)),
        ]);
        assert_eq!(Vec::<usize>::new(), refused(&list));
    }

    #[cfg(unix)]
    #[test]
    fn a_list_others_can_read_is_known_as_such() {
        use std::os::unix::fs::PermissionsExt as _;

        let folder = tempfile::tempdir().expect("a folder");
        let path = folder.path().join("list.jsonl");
        std::fs::write(&path, line("a")).expect("the list is written");
        for (mode, exposed) in [(0o600, false), (0o640, true), (0o604, true)] {
            std::fs::set_permissions(&path, std::fs::Permissions::from_mode(mode))
                .expect("the mode is set");
            let list = List::read(&path).expect("the list reads");
            assert_eq!(exposed, list.exposed, "{mode:o}");
        }
    }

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
        let numbers: Vec<usize> = list.entries.iter().map(|(number, _)| *number).collect();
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
