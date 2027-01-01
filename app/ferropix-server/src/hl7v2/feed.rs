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
//! An identifier the patient is not found by is named in the `AA` by an ERR of
//! severity `W` (HL7 v2.5.1 §2.15.5.4). So is a sex, a death or a multiple birth that
//! is not read, and a number outside PID-3. ITI-8 has no rule for one: our own design. The
//! numbers of PID-3 in an A40 are the surviving patient's
//! ([`crate::feed::gained`]).

use ferrobridge_hl7v2::ack::{Code, Error, Header, Severity};
use ferrobridge_hl7v2::parse::{Field, Message, Parsed, Segment};
use fhir_search::escape::escape;
use ihe_atna::balp::{Exchange, Outcome};
use ihe_iti::pixm::audit::FeedAction;
use ihe_iti::pixm::refusal::FeedRefusal;
use ihe_iti::pixm::server::feed::Feed;
use jiff::tz::Offset;
use secrecy::{ExposeSecret as _, SecretString};

use crate::audit::records::{self, Call, Identifier};
use crate::config::section::hl7v2::Sender;
use crate::config::section::hl7v2::authority::Authorities;
use crate::feed::change::Stated;
use crate::feed::erase::trace::ERASED;
use crate::feed::gained::Survivor;
use crate::feed::untaken::{Fed, Listed, Why, untaken, zone};
use crate::feed::{Action, Applied, Context, FeedError, Recording, minted_records, undone};
use crate::fhir::pixm::feed_case;
use crate::hl7v2::{
    Answer, Face, acknowledge, acknowledged, application_code, receipt, sender_key,
};
use crate::hl7v2::{fault, fault_at, location, warning_at};
use crate::matching::features::{Born, Changed};
use crate::store::identifier::{begins_later, ended};
use crate::store::record::{Channel, PersonId};
use crate::v2::pid::{self, Cx, PidError};
use crate::v2::stamped::{Stamped, event_at, offset, sent_at};
use crate::v2::stated::{stated, unread};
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
    /// Why the feed refused it, `None` for any other answer.
    refusal: Option<FeedRefusal>,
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
            refusal: None,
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
            refusal: None,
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
        error: noted(&settled.faults),
    };
    if settled.final_outcome
        && let Err(error) = receipt::record(face.store.pool(), &written).await
    {
        tracing::warn!(error = %ferrohealth_server::run::chain(&error), "the receipt of a message could not be written");
    }
    let faults = settled.faults.iter();
    let errors = faults.map(|fault| application_code::segment(fault, settled.refusal));
    acknowledged(header, settled.code, errors, stamped)
}

/// The code a receipt keeps of `faults`: an unknown identifier or domain, which
/// a source's page counts, before any other.
fn noted(faults: &[Error]) -> Option<&'static str> {
    faults
        .iter()
        .find(|fault| fault.code == ErrorCode::UnknownKeyIdentifier)
        .or(faults.first())
        .map(|fault| fault.code.code())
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
    let mut read = match read(face, parsed, domain, merge).await {
        Ok(read) => read,
        Err(settled) => return *settled,
    };
    let context = Context {
        actor: sender_key(sender),
        channel: Channel::V2,
        request_id: message.control_id().map(str::to_owned),
        zone: read.zone,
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
                .resolve_duplicate(resolved, read.states.as_ref(), &context, recording)
                .await
        }
        _ => Err(FeedError::Evidence),
    };
    match applied {
        Ok(applied) => {
            let mut warnings = left_out(face, &read, &applied, domain);
            warnings.append(&mut read.aside);
            tracing::info!(action = ?applied.action, left_out = warnings.len(), "an ITI-8 message is applied");
            Settled {
                code: Code::Accept,
                faults: warnings,
                final_outcome: true,
                refusal: None,
                person: applied.person,
            }
        }
        Err(error) => Settled {
            refusal: feed_case(&error, false).refusal(),
            ..refusal(&error)
        },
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
    /// The offset from UTC MSH-7 names, which the dates of a domain without a time zone
    /// are days in.
    // NOTE: HL7 v2.5.1 §2.15.9.7, MSH-7: its time zone is the default of the whole message, and
    // without one a time is the sender's local time.
    zone: Option<Offset>,
    /// What a merge states of the patient who survives.
    states: Option<Survivor>,
    /// A warning for each identifier of MRG-1 beside the one merged, and for each
    /// value of an add or revise that is not read or not stored.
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
    if merge {
        one_pair(message)?;
    }
    let pair = if merge {
        Some(pair(message, &face.authorities, domain, &carried)?)
    } else {
        None
    };
    let (links, survivor, subsumed, aside) = match pair {
        Some(pair) => (
            vec![pid::replaced_by(domain, &own.value)],
            Some(pair.states),
            Some(pair.subsumed),
            pair.aside,
        ),
        None => (Vec::new(), None, None, Vec::new()),
    };
    let identifiers = subsumed.as_ref().map_or(&*carried, std::slice::from_ref);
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
    let (stated, aside) = match &feed {
        Feed::Revise(revision) => (
            Some(stated(pid, revision.patient(), event(message))),
            unread(pid, revision.patient())
                .into_iter()
                .map(not_read)
                .chain(elsewhere(pid, &carried))
                .collect(),
        ),
        _ => (None, aside),
    };
    let zone = message
        .header()
        .and_then(|header| header.text(7))
        .and_then(offset);
    Ok(Read {
        feed,
        stated,
        own: identifier(domain, &own),
        subsumed: subsumed.as_ref().map(|cx| identifier(domain, cx)),
        carried,
        zone,
        states: survivor,
        aside,
    })
}

/// Refuses an A40 of more than one pair whole, before any of it is applied.
// NOTE: ITI TF-2 §3.8.4.2.2: "A separate merge message shall be sent for each pair of patient
// records to be merged."
fn one_pair(message: &Message) -> Result<(), Box<Settled>> {
    for (id, field) in [("PID", 3), ("MRG", 1)] {
        let segments = message.segments().iter();
        if segments.filter(|segment| segment.id() == id).count() > 1 {
            return Err(Box::new(Settled::refused(fault_at(
                location(id, 2, field, None, None),
                ErrorCode::SegmentSequence,
                "nothing is merged: the message holds more than one pair of patients, so send an A40 for each pair",
            ))));
        }
    }
    Ok(())
}

/// The pair an A40 merges, and what it names beside it.
struct Pair {
    /// MRG-1, the subsumed identifier.
    subsumed: Cx,
    /// The identifiers of PID-3 in other domains, the surviving patient's.
    states: Survivor,
    /// A warning for each further identifier of MRG-1.
    aside: Vec<Error>,
}

/// Reads the pair the A40 `message` merges in `domain`, `carried` the
/// identifiers of its PID-3.
fn pair(
    message: &Message,
    authorities: &Authorities,
    domain: &str,
    carried: &[Cx],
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
    let aside = listed
        .filter(|cx| (&cx.system, &cx.value) != (&subsumed.system, &subsumed.value))
        .map(|cx| {
            warning_at(
                location("MRG", 1, 1, Some(cx.repetition), None),
                ErrorCode::Accepted,
                "the identifier is not merged: a merge takes the first one of MRG-1, so send an A40 for each other one",
            )
        })
        .collect();
    let others = carried
        .iter()
        .filter(|cx| cx.system.as_deref() != Some(domain));
    Ok(Pair {
        subsumed,
        states: Survivor {
            identifiers: pid::holding(others),
            at: event(message),
        },
        aside,
    })
}

/// The warnings for the identifiers the patient is not found by after
/// `applied`, the message `read` of a sender that feeds `domain`: those of
/// PID-3, and then those a merge named that PID-3 does not hold; and those for a change
/// of who the patient is.
fn left_out(face: &Face, read: &Read, applied: &Applied, domain: &str) -> Vec<Error> {
    let now = jiff::Timestamp::now();
    let listed = read.carried.iter().map(|cx| {
        let system = cx.system.as_deref();
        let zone = zone(applied, system, read.zone);
        let (begins, expires) = (cx.begins.as_deref(), cx.expires.as_deref());
        Listed {
            system,
            value: Some(&cx.value),
            over: expires.is_some_and(|end| ended(end, now, zone.as_ref())),
            early: begins.is_some_and(|start| begins_later(start, now, zone.as_ref())),
        }
    });
    let values = &[read.own.value.expose_secret()];
    let (system, sealer) = (domain, face.store.sealer());
    untaken(applied, sealer, &Fed { system, values }, listed)
        .into_iter()
        .map(|untaken| {
            let cx = untaken.place.and_then(|place| read.carried.get(place));
            let at = |component| location("PID", 1, 3, cx.map(|cx| cx.repetition), component);
            let day;
            let (at, code, text) = match untaken.why {
                Why::Unnamed | Why::UnknownDomain => (
                    at(Some(4)),
                    ErrorCode::UnknownKeyIdentifier,
                    "the identifier is not stored: its assigning authority names no domain in use here, or its name and its OID name two",
                ),
                Why::NotFed => (
                    at(None),
                    ErrorCode::Accepted,
                    "the patient is not found by this identifier unless it was fed or merged on its own: a message feeds one identifier of the sender's domain",
                ),
                Why::Over => (
                    at(Some(8)),
                    ErrorCode::Accepted,
                    "the identifier is not stored: its last valid day is over",
                ),
                Why::Ended => (
                    at(Some(8)),
                    ErrorCode::Accepted,
                    "the patient is not found by this identifier any more: its last valid day is over; the record is kept",
                ),
                Why::Older => (
                    at(None),
                    ErrorCode::Accepted,
                    "the first and the last valid day are not stored: a message with a later EVN-2 stated others; to change them, send them again with a new EVN-2",
                ),
                Why::Before => (
                    at(Some(8)),
                    ErrorCode::Accepted,
                    "the last valid day is not stored: it is before the first valid day held, so it ended the period before; if the first day held is wrong, send the right one alone, and then the last day",
                ),
                Why::Unordered => (
                    at(None),
                    ErrorCode::Accepted,
                    "the first and the last valid day are not stored: others are held, a message with a later EVN-2 came before this one, and which days are the later ones is not known; if these are right, send them again with a new EVN-2",
                ),
                Why::Lifted => (
                    at(Some(8)),
                    ErrorCode::Accepted,
                    "the last valid day sent before is taken away: this message has none, and its EVN-2 does not say that it is the later one; if the identifier does end, send the last day again",
                ),
                Why::Replaced(replaced) => {
                    day = format!("{DAY_REPLACED}; it was {replaced}");
                    (at(Some(8)), ErrorCode::Accepted, day.as_str())
                }
                Why::KnownDays => (at(None), ErrorCode::Accepted, DAYS_NOT_STORED),
                Why::Known => (at(None), ErrorCode::Accepted, NUMBER_NOT_STORED),
                Why::PassedOn => (
                    at(None),
                    ErrorCode::Accepted,
                    "another patient had this identifier, and this message began a new patient; if it is the same person, let a steward join them; to keep one patient from the start, list the identifier twice in PID-3, with the last day it had and with its new first day",
                ),
                Why::Early => (
                    at(Some(7)),
                    ErrorCode::Accepted,
                    "the identifier is not given to the surviving patient: its first valid day has not begun; send an A08 of that patient with it",
                ),
                Why::Declined if cx.is_some() => (
                    at(None),
                    ErrorCode::Accepted,
                    "the identifier is not stored: the surviving patient has another one of its domain, the message names two of it, or a newer message stated the list; send the list in an A08 of that patient",
                ),
                Why::Declined => (
                    location("MRG", 1, 1, None, None),
                    ErrorCode::Accepted,
                    "an identifier of the merged patient is not given to the surviving record: the surviving patient has another one of that domain, or a newer message stated its list; send the list in an A08 of that patient",
                ),
                Why::Dropped => (
                    at(None),
                    ErrorCode::Accepted,
                    "this record no longer holds an identifier of a patient merged into it: PID-3 does not list it; if it is the patient's, send an A08 with it",
                ),
            };
            warning_at(at, code, text)
        })
        .chain(read.carried.iter().flat_map(undated))
        .chain(changes(applied.changed))
        .chain(death_not_stored(applied))
        .chain(still_dead(applied))
        .collect()
}

/// What the last day of the identifier fed is told that takes the place of another one.
const DAY_REPLACED: &str = "the last valid day sent before is replaced by the one of this message, and its EVN-2 does not say that it is the later one; if the day sent before was right, send it again";

/// What the days of the identifier fed are told that a message taken as known states.
const DAYS_NOT_STORED: &str = "the valid days are not stored: the patient held has no given name or full birth date, so this message stores nothing; only if nobody else had the number: remove it over ITI-104, then send the patient with the first valid day and a new MSH-10";

/// What another identifier is told that such a message states.
const NUMBER_NOT_STORED: &str = "the number or its days are not stored: the patient held has no given name or full birth date, so nothing is; only if nobody else had the first number: remove that one over ITI-104, then send all with its first valid day and a new MSH-10";

/// What a death is told that a message taken as known states.
const DEATH_NOT_STORED: &str = "the death is not stored as stated: the patient held has no given name or full birth date, so nothing is; only if nobody else had the number: remove it over ITI-104, then send all with its first valid day and a new MSH-10";

/// The warning for the death the message of `applied` states that is not stored.
fn death_not_stored(applied: &Applied) -> Option<Error> {
    let stated = applied.known.is_some_and(|known| known.death);
    let at = || location("PID", 1, 30, None, None);
    stated.then(|| warning_at(at(), ErrorCode::Accepted, DEATH_NOT_STORED))
}

/// What a message is told that says nothing of a death from before a removal.
const STILL_DEAD: &str = "the patient still counts as dead: this number was removed while the patient had died, and the message does not say that they live; if they do, send PID-30 N with a new MSH-10";

/// The warning for the death of before a removal that stays after the message of `applied`.
fn still_dead(applied: &Applied) -> Option<Error> {
    let at = || location("PID", 1, 30, None, None);
    let warning = || warning_at(at(), ErrorCode::Accepted, STILL_DEAD);
    applied.still_dead.then(warning)
}

/// What a changed given name is told.
const GIVEN_CHANGED: &str = "the given name of this record was changed; if it is another patient, the one who had the identifier was written over: check it, send that patient again, and this one under their own identifier, each with a new MSH-10";

/// What a family name changed with the birth date is told.
const FAMILY_CHANGED: &str = "the family name and the birth date were changed together; if it is another patient, the one who had the identifier was written over: check it, send that patient again, and this one under their own identifier, each with a new MSH-10";

/// What a changed birth date is told.
const BORN_CHANGED: &str = "the birth date of this record was changed; if it is another patient, the one who had the identifier was written over: check it, send that patient again, and this one under their own identifier, each with a new MSH-10";

/// The warnings for what a message `changed` of who the patient of its record is.
fn changes(changed: Changed) -> impl Iterator<Item = Error> {
    let given = changed.given.then_some((5, GIVEN_CHANGED));
    // A changed given name is told at the same place, and says the same.
    let family = changed.born == Born::WithFamily && !changed.given;
    let family = family.then_some((5, FAMILY_CHANGED));
    let born = (changed.born != Born::Kept).then_some((7, BORN_CHANGED));
    let all = given.into_iter().chain(family).chain(born);
    all.map(|(field, text)| {
        let at = location("PID", 1, field, None, None);
        warning_at(at, ErrorCode::Accepted, text)
    })
}

/// The warnings for the dates of `cx` that are not read, so the number is valid
/// without that limit.
// NOTE: HL7 v2.5.1 §2.A.14.7 and §2.A.14.8: CX-7 and CX-8 are a DT, the first and the last
// date on which the identifier is valid.
fn undated(cx: &Cx) -> impl Iterator<Item = Error> + '_ {
    cx.unread.iter().map(|component| {
        warning_at(
            location("PID", 1, 3, Some(cx.repetition), Some(*component)),
            ErrorCode::DataType,
            "the date is not read: the identifier is taken as one valid without this limit; send a date as YYYYMMDD",
        )
    })
}

/// The warning for `field` of PID, whose value is not read ([`unread`]).
// NOTE: HL7 v2.5.1 §3.4.2.8, PID-8, takes its codes from table 0001, §3.4.2.30, PID-30, and
// §3.4.2.24, PID-24, from table 0136, and §3.4.2.25 has PID-25 a number.
fn not_read(field: usize) -> Error {
    let (code, text) = match field {
        8 => (
            ErrorCode::TableValue,
            "PID-8 is not read: the terminology server does not translate its code to a sex; what was known stays, and if none was, this record may wait for a data steward instead of joining one that states a sex; send a code of table 0001, or \"\" when you know none: an empty field does not end this",
        ),
        24 => (
            ErrorCode::TableValue,
            "PID-24 is not stored: it does not read as yes or no; unless this record is known as one of a multiple birth, it may wait for a data steward instead of joining another; send Y or N, and PID-25, or \"\" when you do not know: an empty field does not end this",
        ),
        25 => (
            ErrorCode::DataType,
            "the birth order is not stored: PID-25 is no number from 1; an order stored before goes, and this record may wait for a data steward instead of joining another; send the order from 1, or \"\" when you do not know: an empty field does not end this",
        ),
        _ => (
            ErrorCode::TableValue,
            "PID-30 is not stored and changes nothing: it does not read as yes or no; send Y or N, or the time of death in PID-29",
        ),
    };
    warning_at(location("PID", 1, field, None, None), code, text)
}

/// The warnings for the numbers `pid` states outside PID-3, which alone feeds
/// `carried`: a patient number PID-3 does not repeat, and the mother's.
// NOTE: HL7 v2.5.1 §3.4.2 retains PID-2, PID-4, PID-19 and PID-20 for backward compatibility
// only, in favor of PID-3; PID-21 is the mother's identifier.
fn elsewhere(pid: &Segment, carried: &[Cx]) -> Vec<Error> {
    const NUMBER: &str = "the number is not stored: a patient is found by the numbers of PID-3 alone, so send it there with its assigning authority";
    const MOTHER: &str = "the mother's identifier is not stored";
    let unlisted = |field: usize| {
        let stated = pid.field(field)?;
        let mut values = stated
            .repetitions()
            .iter()
            .filter(|repetition| repetition.is_valued())
            .map(|repetition| repetition.component(1)?.subcomponent(1));
        values
            .any(|value| !carried.iter().any(|cx| Some(cx.value.as_str()) == value))
            .then_some((field, NUMBER))
    };
    let mother = pid.field(21).is_some_and(Field::is_valued);
    [2, 4, 19, 20]
        .into_iter()
        .filter_map(unlisted)
        .chain(mother.then_some((21, MOTHER)))
        .map(|(field, text)| {
            let at = location("PID", 1, field, None, None);
            warning_at(at, ErrorCode::Accepted, text)
        })
        .collect()
}

/// The warning for a message sent again that left something out when it was
/// applied.
fn again() -> Error {
    Error {
        severity: Severity::Warning,
        ..fault(
            ErrorCode::Accepted,
            "the message was applied before without everything it holds and is not applied again; once what was left out can be stored, send it with a new MSH-10",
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
/// identifier), and of each pseudonym it made.
fn records(call: &Call, read: &Read, applied: Result<&Applied, &FeedError>) -> Vec<Exchange> {
    let made = applied.map_or(&[][..], |applied| &applied.minted);
    let mut exchanges = match (applied, &read.subsumed) {
        (Ok(applied), None) => {
            let action = match applied.action {
                Action::Create => FeedAction::Create,
                _ => FeedAction::Update,
            };
            let exchange = records::v2_feed(call, action, &read.own, Outcome::Success);
            let changes = std::iter::once((applied.person, applied.changed));
            vec![records::telling(exchange, changes)]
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
    };
    exchanges.extend(minted_records(call, made));
    exchanges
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
        FeedError::Erased(_) => {
            Settled::refused(fault_at(identifier(), ErrorCode::Application, ERASED))
        }
        FeedError::SurvivorNotFound | FeedError::NotFound => Settled::refused(fault_at(
            identifier(),
            ErrorCode::UnknownKeyIdentifier,
            "the surviving identifier names no active record of the domain",
        )),
        // NOTE: HL7 v2.5.1 §2.3.2: a receiver may acknowledge a message it placed in a queue as
        // safe as its database and has yet to process, and an AE can stop a sender's queue (#1428).
        FeedError::HolderUnclear(why) if why.waits() => Settled {
            code: Code::Accept,
            faults: vec![warning_at(
                identifier(),
                ErrorCode::Application,
                why.in_v2(),
            )],
            final_outcome: true,
            refusal: None,
            person: None,
        },
        FeedError::HolderUnclear(why) => {
            Settled::refused(fault_at(identifier(), ErrorCode::Application, why.in_v2()))
        }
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
