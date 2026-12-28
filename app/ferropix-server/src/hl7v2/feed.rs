// SPDX-FileCopyrightText: Cadasto B.V.
// SPDX-License-Identifier: BUSL-1.1

//! ITI-8, the Patient Identity Feed, as the Manager receives it.
//!
//! An add or revise (ADT^A01, A04, A05, A08; ITI TF-2 §3.8.4.1.1) is read
//! as the ITI-104 Add or Revise Patient message of the same patient, and a
//! merge (ADT^A40, §3.8.4.2.1) as its Resolve Duplicate Patient message:
//! MRG-1 subsumed into the PID-3 identifier, whose references replace the
//! subsumed one's before the cross-referencing runs again (§3.8.4.2.3). The
//! identifier fed is the PID-3 repetition in the domain of the sender; a
//! repetition with no assigning authority takes it (§3.8.4.1.3), and a
//! message that carries none in that domain is refused. The message is then
//! applied by the feed transaction ITI-104 goes through, so both faces
//! join the same person. An add or revise states what changed, where the
//! ITI-104 message states the whole patient: a field left empty keeps what this
//! sender said before, `""` deletes it (HL7 v2.4 §2.7), and EVN-2 orders the
//! messages ([`crate::feed::change`]). Each message is a
//! Manager audit record (§3.8.5.1.2, §3.8.5.2.2) and a receipt, so a
//! message sent again is acknowledged again and not applied twice.
//!
//! An identifier that is not stored is named in the `AA` by an ERR of severity
//! `W` (HL7 v2.5.1 §2.15.5.4). ITI-8 has no rule for one: our own design.

use ferrobridge_hl7v2::ack::{Code, Error, Header, Severity};
use ferrobridge_hl7v2::parse::{Message, Parsed, Segment};
use fhir_search::escape::escape;
use ihe_atna::balp::{Exchange, Outcome};
use ihe_iti::pixm::audit::FeedAction;
use ihe_iti::pixm::server::feed::Feed;
use secrecy::SecretString;

use crate::audit::records::{self, Call, Identifier};
use crate::config::section::domain::DomainKind;
use crate::config::section::hl7v2::Sender;
use crate::config::section::hl7v2::authority::Authorities;
use crate::feed::change::Stated;
use crate::feed::{Action, Applied, Context, FeedError, Recording, undone};
use crate::hl7v2::{Answer, Face, acknowledge, receipt, sender_key};
use crate::hl7v2::{fault, fault_at, location, warning_at};
use crate::store::identifier::ended;
use crate::store::record::{Channel, Domain, PersonId, in_use};
use crate::v2::pid::{self, Cx, PidError};
use crate::v2::stamped::{Stamped, event_at, sent_at};
use crate::v2::stated::stated;
use ferrobridge_hl7v2::parse::ErrorCode;

/// What applying a message settled: the code, the faults, and whether the
/// outcome is final, so its receipt is written.
struct Settled {
    /// MSA-1.
    code: Code,
    /// The ERR segments.
    faults: Vec<Error>,
    /// Whether a resend is answered with this code without being applied.
    final_outcome: bool,
    /// The person the message's record is in afterwards.
    person: Option<PersonId>,
}

impl Settled {
    /// A refusal that is final: the same message is refused again.
    fn refused(fault: Error) -> Self {
        Self {
            code: Code::Error,
            faults: vec![fault],
            final_outcome: true,
            person: None,
        }
    }

    /// A refusal for a reason that may pass: no receipt, so a resend is
    /// applied.
    fn rejected(text: &'static str) -> Self {
        Self {
            code: Code::Reject,
            faults: vec![fault(ErrorCode::Application, text)],
            final_outcome: false,
            person: None,
        }
    }
}

/// Answers one ITI-8 message of `sender`; `merge` for an A40.
pub(super) async fn receive(
    face: &Face,
    parsed: &Parsed,
    header: &Header,
    sender: &Sender,
    call: &Call,
    merge: bool,
    stamped: &Stamped,
) -> Answer {
    let message = parsed.message();
    let key = sender_key(sender);
    let Some(control_id) = message.control_id() else {
        return acknowledge(
            header,
            Code::Error,
            &[fault_at(
                location("MSH", 1, 10, None, None),
                ErrorCode::RequiredFieldMissing,
                "MSH-10 is required to acknowledge the message",
            )],
            stamped,
        );
    };
    match receipt::answered(face.store.pool(), &key, control_id).await {
        Ok(Some(answered)) => {
            tracing::info!(
                ack = answered.code.as_str(),
                "a message sent again is not applied again"
            );
            let (code, faults) = match answered.code.as_str() {
                "AA" => (
                    Code::Accept,
                    answered.error.map(|_| again()).into_iter().collect(),
                ),
                answered => (
                    if answered == "AR" {
                        Code::Reject
                    } else {
                        Code::Error
                    },
                    vec![fault(
                        ErrorCode::Application,
                        "the message was answered before and is not applied again",
                    )],
                ),
            };
            return acknowledge(header, code, &faults, stamped);
        }
        Ok(None) => {}
        Err(error) => {
            tracing::error!(error = %ferrohealth_server::run::chain(&error), "the receipts could not be read");
            let settled = Settled::rejected("the store could not be read; send the message again");
            return acknowledge(header, settled.code, &settled.faults, stamped);
        }
    }
    let settled = apply(face, parsed, sender, call, merge).await;
    let written = receipt::Receipt {
        sender: &key,
        control_id,
        code: settled.code.as_str(),
        sent_at: message
            .header()
            .and_then(|header| header.text(7))
            .and_then(sent_at),
        event: message.message_type(2),
        person: settled.person,
        error: settled.faults.first().map(|fault| fault.code.code()),
    };
    if settled.final_outcome
        && let Err(error) = receipt::record(face.store.pool(), &written).await
    {
        tracing::warn!(error = %ferrohealth_server::run::chain(&error), "the receipt of a message could not be written");
    }
    acknowledge(header, settled.code, &settled.faults, stamped)
}

/// Reads, applies and audits one ITI-8 message.
async fn apply(face: &Face, parsed: &Parsed, sender: &Sender, call: &Call, merge: bool) -> Settled {
    let Some(domain) = sender.feeds() else {
        return Settled::refused(fault(
            ErrorCode::Application,
            "the sender feeds no identifier domain",
        ));
    };
    let message = parsed.message();
    let read = match read(face, parsed, domain, merge).await {
        Ok(read) => read,
        Err(settled) => return *settled,
    };
    let context = Context {
        actor: sender_key(sender),
        channel: Channel::V2,
        request_id: message.control_id().map(str::to_owned),
    };
    let audited = |outcome: Result<&Applied, &FeedError>| records(call, &read, outcome);
    let recording = Recording::new(&face.audit, &audited);
    let applied = match (&read.feed, read.stated) {
        (Feed::Revise(revision), Some(stated)) => {
            face.feeder
                .change(revision, stated, &context, recording)
                .await
        }
        (Feed::ResolveDuplicate(resolved), _) => {
            face.feeder
                .resolve_duplicate(resolved, &context, recording)
                .await
        }
        _ => Err(FeedError::Evidence),
    };
    match applied {
        Ok(applied) => {
            let mut warnings = read.aside;
            if let Some(domains) = &applied.domains {
                let others = read
                    .carried
                    .iter()
                    .filter(|cx| cx.system.as_deref() != Some(domain));
                warnings.extend(others.filter_map(|cx| not_held(cx, &domains.list)));
            }
            tracing::info!(action = ?applied.action, left_out = warnings.len(), "an ITI-8 message is applied");
            Settled {
                code: Code::Accept,
                faults: warnings,
                final_outcome: true,
                person: applied.person,
            }
        }
        Err(error) => refusal(&error),
    }
}

/// One ITI-8 message read as its ITI-104 message.
struct Read {
    /// The ITI-104 message.
    feed: Feed,
    /// The identifier fed: PID-3's in the sender's domain, the survivor of
    /// a merge.
    own: Identifier,
    /// MRG-1, the subsumed identifier of a merge.
    subsumed: Option<Identifier>,
    /// What PID states of the patient of an add or revise, and when.
    stated: Option<Stated>,
    /// The identifiers of PID-3.
    carried: Vec<Cx>,
    /// A warning for each identifier a merge does not take, whatever its
    /// domain.
    aside: Vec<Error>,
}

/// Reads `message` as the ITI-104 message of the same patient, fed into
/// `domain`.
async fn read(
    face: &Face,
    parsed: &Parsed,
    domain: &str,
    merge: bool,
) -> Result<Read, Box<Settled>> {
    let message = parsed.message();
    let (index, pid) = message
        .segments()
        .iter()
        .enumerate()
        .find(|(_, segment)| segment.id() == "PID")
        .ok_or_else(|| {
            fault_at(
                location("PID", 1, 3, None, None),
                ErrorCode::RequiredFieldMissing,
                "the message carries no PID segment",
            )
        })?;
    let carried = pid::identifiers(pid.field(3), &face.authorities, domain);
    if carried.is_empty() {
        return Err(Box::new(Settled::refused(fault_at(
            location("PID", 1, 3, None, None),
            ErrorCode::RequiredFieldMissing,
            "PID-3 carries no identifier",
        ))));
    }
    let own = carried
        .iter()
        .find(|cx| cx.system.as_deref() == Some(domain))
        .cloned()
        .ok_or_else(|| {
            fault_at(
                location("PID", 1, 3, Some(1), Some(4)),
                ErrorCode::UnknownKeyIdentifier,
                "PID-3 carries no identifier in the domain the sender feeds",
            )
        })?;
    let pair = if merge {
        Some(pair(message, &face.authorities, domain, (&own, &carried))?)
    } else {
        None
    };
    let (identifiers, links, subsumed, aside) = match pair {
        Some(pair) => (
            Some(pair.identifiers),
            vec![pid::replaced_by(domain, &own.value)],
            Some(pair.subsumed),
            pair.aside,
        ),
        None => (None, Vec::new(), None, Vec::new()),
    };
    let identifiers = identifiers.as_ref().unwrap_or(&carried);
    let patient = pid::patient(parsed, index, identifiers, links, &face.terminology)
        .await
        .map_err(|error| Box::new(unmapped(&error)))?;
    let condition = subsumed.as_ref().unwrap_or(&own);
    let query = format!("identifier={}", query_part(domain, &condition.value));
    let feed = Feed::from_resource(&query, &patient).map_err(|error| {
        tracing::debug!(%error, "an ITI-8 message is no feed the Manager applies");
        fault_at(
            location("PID", 1, 3, None, None),
            ErrorCode::Application,
            error.to_string(),
        )
    })?;
    let stated = match &feed {
        Feed::Revise(revision) => Some(stated(pid, revision.patient(), event(message))),
        _ => None,
    };
    Ok(Read {
        feed,
        stated,
        own: identifier(domain, &own),
        subsumed: subsumed.as_ref().map(|cx| identifier(domain, cx)),
        carried,
        aside,
    })
}

/// The pair an A40 merges, and what it names beside it.
struct Pair {
    /// MRG-1, the subsumed identifier.
    subsumed: Cx,
    /// The identifiers of the subsumed record: its own, and those of PID-3 in
    /// other domains.
    identifiers: Vec<Cx>,
    /// A warning for each identifier the merge does not take.
    aside: Vec<Error>,
}

/// Reads the pair the A40 `message` merges in `domain`: the first identifier
/// of MRG-1 into `own`, of the identifiers `carried` in PID-3.
fn pair(
    message: &Message,
    authorities: &Authorities,
    domain: &str,
    (own, carried): (&Cx, &[Cx]),
) -> Result<Pair, Box<Settled>> {
    let mrg = segment(message, "MRG").ok_or_else(|| {
        fault_at(
            location("MRG", 1, 1, None, None),
            ErrorCode::RequiredFieldMissing,
            "an A40 carries the subsumed identifier in MRG-1",
        )
    })?;
    let mut listed = pid::identifiers(mrg.field(1), authorities, domain).into_iter();
    let subsumed = listed.next().ok_or_else(|| {
        fault_at(
            location("MRG", 1, 1, None, None),
            ErrorCode::RequiredFieldMissing,
            "MRG-1 carries no identifier",
        )
    })?;
    if subsumed.system.as_deref() != Some(domain) {
        return Err(Box::new(Settled::refused(fault_at(
            location("MRG", 1, 1, Some(1), Some(4)),
            ErrorCode::UnknownKeyIdentifier,
            "MRG-1 is not in the domain the sender feeds",
        ))));
    }
    let mut identifiers = vec![subsumed.clone()];
    let mut aside = Vec::new();
    for cx in carried {
        if cx.system.as_deref() != Some(domain) {
            identifiers.push(cx.clone());
        } else if cx.value != own.value {
            aside.push(beside_the_pair("PID", 3, cx));
        }
    }
    aside.extend(
        listed
            .filter(|cx| (&cx.system, &cx.value) != (&subsumed.system, &subsumed.value))
            .map(|cx| beside_the_pair("MRG", 1, &cx)),
    );
    Ok(Pair {
        subsumed,
        identifiers,
        aside,
    })
}

/// The warning for the PID-3 identifier `cx` when the feed does not hold it
/// under `domains`, the store's, `None` for one it holds.
fn not_held(cx: &Cx, domains: &[Domain]) -> Option<Error> {
    let at = |component| location("PID", 1, 3, Some(cx.repetition), Some(component));
    let Some(domain) = cx
        .system
        .as_deref()
        .and_then(|system| in_use(domains, system))
    else {
        return Some(warning_at(
            at(4),
            ErrorCode::UnknownKeyIdentifier,
            "the identifier is not stored: its assigning authority names no domain in use here",
        ));
    };
    let over = domain.kind == DomainKind::Authoritative
        && cx
            .expires
            .as_deref()
            .is_some_and(|end| ended(end, jiff::Timestamp::now()));
    over.then(|| {
        warning_at(
            at(8),
            ErrorCode::Accepted,
            "the identifier is not stored: its last valid day is over",
        )
    })
}

/// The warning for `cx`, a repetition of field `field` of the segment `id`
/// of an A40 beside the pair it merges.
// NOTE: ITI TF-2 §3.8.4.2.2: "A separate merge message shall be sent for each pair of patient
// records to be merged."
fn beside_the_pair(id: &str, field: usize, cx: &Cx) -> Error {
    warning_at(
        location(id, 1, field, Some(cx.repetition), None),
        ErrorCode::Accepted,
        "the identifier is not taken: a merge joins one pair, so send a message for each pair",
    )
}

/// The warning for a message sent again that left an identifier out when it
/// was applied.
fn again() -> Error {
    Error {
        severity: Severity::Warning,
        ..fault(
            ErrorCode::Accepted,
            "the message was applied before without every identifier it holds and is not applied again; send it with a new MSH-10 to have it read again",
        )
    }
}

/// The answer to a PID that could not be read as a `Patient`: a refusal,
/// or a rejection the same message may pass when the terminology server
/// did not translate a table value.
fn unmapped(error: &PidError) -> Settled {
    match error {
        PidError::BirthDate => Settled::refused(fault_at(
            location("PID", 1, 7, None, None),
            ErrorCode::DataType,
            "PID-7 is no date",
        )),
        PidError::DeathTime => Settled::refused(fault_at(
            location("PID", 1, 29, None, None),
            ErrorCode::DataType,
            "PID-29 is no date",
        )),
        PidError::Terminology(_) => {
            tracing::error!(error = %ferrohealth_server::run::chain(error), "an ITI-8 PID is not mapped: the terminology server did not translate");
            Settled::rejected(
                "the terminology server did not translate a table value; send the message again",
            )
        }
        _ => {
            tracing::error!(error = %ferrohealth_server::run::chain(error), "an ITI-8 PID could not be mapped");
            Settled::refused(fault(ErrorCode::Application, "the PID could not be mapped"))
        }
    }
}

impl From<Error> for Box<Settled> {
    fn from(fault: Error) -> Self {
        Box::new(Settled::refused(fault))
    }
}

/// Returns the records of a message read as `read` that ended in `applied`
/// (ITI TF-2 §3.8.5.1.2: `C` for a new identifier, `U` for a known one;
/// §3.8.5.2.2: a merge's `U` for the survivor and `D` for the subsumed
/// identifier).
fn records(call: &Call, read: &Read, applied: Result<&Applied, &FeedError>) -> Vec<Exchange> {
    match (applied, &read.subsumed) {
        (Ok(applied), None) => {
            let action = match applied.action {
                Action::Create => FeedAction::Create,
                _ => FeedAction::Update,
            };
            vec![records::v2_feed(call, action, &read.own, Outcome::Success)]
        }
        (Ok(_), Some(subsumed)) => vec![
            records::v2_feed(call, FeedAction::Update, &read.own, Outcome::Success),
            records::v2_feed(call, FeedAction::Delete, subsumed, Outcome::Success),
        ],
        (Err(_), subsumed) => vec![records::v2_feed(
            call,
            FeedAction::Update,
            subsumed.as_ref().unwrap_or(&read.own),
            Outcome::MinorFailure,
        )],
    }
}

/// The acknowledgment of a message the feed transaction did not apply.
fn refusal(error: &FeedError) -> Settled {
    let identifier = || location("PID", 1, 3, Some(1), Some(1));
    match error {
        FeedError::UnknownDomain => Settled::refused(fault_at(
            location("PID", 1, 3, Some(1), Some(4)),
            ErrorCode::UnknownKeyIdentifier,
            "the domain the sender feeds is not known to the store",
        )),
        FeedError::Identifier { .. } => Settled::refused(fault_at(
            identifier(),
            ErrorCode::DataType,
            "an identifier is refused by its domain's rule",
        )),
        FeedError::Subsumed(merge) => Settled::refused(fault_at(
            identifier(),
            ErrorCode::Application,
            merge.map_or_else(
                || String::from("the identifier was merged into another and takes no revision"),
                undone::advice,
            ),
        )),
        FeedError::SurvivorNotFound | FeedError::NotFound => Settled::refused(fault_at(
            identifier(),
            ErrorCode::UnknownKeyIdentifier,
            "the surviving identifier names no active record of the domain",
        )),
        FeedError::Demographics(_)
        | FeedError::Evidence
        | FeedError::Notice
        | FeedError::Notification(_) => Settled::refused(fault(
            ErrorCode::Application,
            "the demographics could not be stored",
        )),
        FeedError::Contention => {
            Settled::rejected("concurrent messages moved the same persons; send the message again")
        }
        FeedError::Unrecorded(_) => {
            tracing::error!(error = %ferrohealth_server::run::chain(error), "an ITI-8 message is refused: its audit record could not be kept");
            Settled::rejected(
                "the audit record could not be stored, so the message was not applied",
            )
        }
        _ => {
            tracing::error!(error = %ferrohealth_server::run::chain(error), "an ITI-8 message could not be applied");
            Settled::rejected("the store could not apply the message; send it again")
        }
    }
}

/// Returns when the event of `message` was recorded, its EVN-2.
fn event(message: &Message) -> Option<jiff::Timestamp> {
    let recorded = segment(message, "EVN")?.text(2)?;
    event_at(recorded, jiff::Timestamp::now())
}

/// The first segment `id` of `message`.
fn segment<'m>(message: &'m Message, id: &str) -> Option<&'m Segment> {
    message.segments().iter().find(|segment| segment.id() == id)
}

/// The audit identifier of `cx` in `domain`.
fn identifier(domain: &str, cx: &Cx) -> Identifier {
    Identifier {
        system: domain.to_owned(),
        value: SecretString::from(cx.value.clone()),
    }
}

/// The token `system|value`, its separators escaped (FHIR R4 search,
/// "Escaping Search Parameters") and percent-encoded for a URL query.
#[must_use]
pub(super) fn query_part(system: &str, value: &str) -> String {
    let token = format!("{}|{}", escape(system), escape(value));
    url_encoded(&token)
}

/// `text` percent-encoded for a URL query, a space as `%20`.
#[must_use]
pub(super) fn url_encoded(text: &str) -> String {
    url::form_urlencoded::byte_serialize(text.as_bytes())
        .collect::<String>()
        .replace('+', "%20")
}

#[cfg(test)]
mod tests {
    use fhir_search::escape::escape;

    use super::query_part;

    #[test]
    fn a_condition_token_escapes_its_separators() {
        assert_eq!(escape("a|b,c$d\\e"), "a\\|b\\,c\\$d\\\\e");
        assert_eq!(
            query_part("urn:oid:2.999.1.1", "A 1"),
            "urn%3Aoid%3A2.999.1.1%7CA%201"
        );
    }
}
