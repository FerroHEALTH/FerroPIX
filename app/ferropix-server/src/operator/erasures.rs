// SPDX-FileCopyrightText: Cadasto B.V.
// SPDX-License-Identifier: BUSL-1.1

//! An administrator erases one record of a Source (#1352, GDPR Art. 17(1)).
//!
//! `POST {base}/operator/erasures/preview` says what goes with the record, by ids alone,
//! since an administrator may not read a person. `POST {base}/operator/erasures` states
//! that again with the ground and the case number, and erases it
//! ([`crate::feed::erase`]). Both are for the body that answers for the records of the
//! domain, and neither is answered without a journal of erasures. The audit record names
//! the record, the act and its line, and is committed with the erasure. No specification
//! governs the routes: our own design (IHE has a removal and no erasure).

use std::collections::{BTreeMap, BTreeSet};

use axum::extract::Request;
use axum::response::Response;
use ferropix_operator_api::erasure::{
    ErasureDone, ErasureGround, ErasurePreview, ErasureQuestion, NewErasure, Stays,
    SubscriptionEnded,
};
use http::StatusCode;
use http::request::Parts;

use crate::audit::records;
use crate::feed::erase::journal::Journal;
use crate::feed::erase::reach::{self, Goes};
use crate::feed::erase::{self, EraseError, Erased, Erasure, Ground, Recipients, Told};
use crate::operator::merges::context;
use crate::operator::{Operator, OperatorError, wire};
use crate::outcome;
use crate::problem::{self, Kind};
use crate::store::record::{PersonId, RecordId};
use crate::store::seal::IdentifierValue;
use crate::store::subscription::address;

/// The most characters of a case number.
const CASE: usize = 100;

/// The refusal of a server that keeps no journal of erasures.
pub(super) const NO_JOURNAL: &str =
    "the configuration names no journal of erasures, so nothing is erased";

/// The refusal while the journal cannot take a line.
const JOURNAL: &str =
    "the journal of erasures cannot be used, so nothing was erased; the log of the server says why";

/// The answer when the commit broke.
const UNKNOWN: &str = "nobody knows whether the record was erased: ask for the preview again, which finds the record when it was not";

/// The refusal of a body that names no erasure.
const NOT_AN_ERASURE: &str = "an erasure names the body it is for, one record by its id and its number, what goes with it by id and version, and a case number of at most 100 characters";

/// The refusal of a record that the domain does not hold.
const NO_RECORD: &str = "the domain holds no record of this id with this number";

/// The refusal of a number that is not refused.
const NOT_REFUSED: &str =
    "no erased number of this domain has this value, so there is nothing to accept";

/// The refusal of what changed since the preview.
const STALE: &str = "the record or its person changed since the preview, so nothing was erased";

/// The refusal while a message about the record is on its way.
const SENDING: &str = "a message about the record is being sent at this moment, so nothing was erased: ask again, within five minutes at the latest it is over";

/// The refusal of a body that does not answer for the domain.
const NOT_ANSWERED: &str = "the identifier domain does not name this body as the one that answers for its records (`answered_by`)";

/// The refusal of a record its Source replaced.
const REPLACED: &str = "its Source replaced the record: it goes with the one that replaced it";

/// The refusal of a held record.
const HELD: &str = "a hold stands on the record";

/// The refusal of a master identity's own record.
const MASTER: &str =
    "the record is the master identity of a person who has other records, which go first";

/// The refusal of a person whose pseudonyms the request does not state as they are.
const PSEUDONYMS: &str = "the pseudonymisation domains the request says are dealt with are not those the person has a pseudonym in: ask for the preview again, which names them";

/// The refusal of an erasure whose exceptions nobody checked.
const UNCHECKED: &str = "the request does not say that the exceptions were checked (`exceptions_checked`): a legal claim or a request for restriction keeps a record (GDPR Art. 17(3) and 18(1))";

/// The refusal of a case number that would keep a number of the patient.
const NAMES_PATIENT: &str = "the case number holds a number of the patient, and it stays after the erasure: give one that names nobody";

/// The refusal of a waiting message that does not open.
const UNREADABLE: &str = "a waiting message does not open, so nobody can say whom it tells of; the log names it, and it has to be passed over first";

/// The refusal of a record that something still names.
const NAMED: &str = "the store would still name the record; the log says where";

/// The detail of a number that a record left standing still has.
const STANDING: &str = "a record of the domain still has the number, and the next message for another person would be written over it: erase that record first";

/// What nobody checks but the administrator (GDPR Art. 17(3)(e), 18(1)(c), #1360).
const NO_HOLD: &str = "FerroPIX cannot put a hold on a record yet: check yourself that no legal claim and no request for restriction needs it (GDPR Art. 17(3)(e) and 18(1))";

/// What an unsafe line asks.
const UNSAFE: &str = "the line of this erasure is not safe yet: restore no backup until the journal of erasures is whole again, or the record comes back unseen";

/// What stays after an erasure, and why.
const STAYS: [(&str, &str); 5] = [
    (
        "the act: when, who, for which domain, the ground, the case number and how many",
        "the body has to be able to show it (GDPR Art. 5(2))",
    ),
    (
        "an HMAC of each erased number and pseudonym",
        "a source that sends the number again would undo the erasure (GDPR Art. 9(2)(h), 17(3))",
    ),
    (
        "the line in the journal of erasures, until its time is over",
        "a restored backup is erased again from it (GDPR Art. 32(1)(c))",
    ),
    (
        "the audit trail and the actions of the stewards, without their reasons",
        "the duty to keep an access log (GDPR Art. 17(3)(b))",
    ),
    (
        "the same number at a record of another source, and the backups made before",
        "the other source answers for its own; a backup goes with its own time",
    ),
];

impl From<ErasureGround> for Ground {
    fn from(posted: ErasureGround) -> Self {
        match posted {
            ErasureGround::NoLongerNecessary => Self::NoLongerNecessary,
            ErasureGround::ConsentWithdrawn => Self::ConsentWithdrawn,
            ErasureGround::Objection => Self::Objection,
            ErasureGround::Unlawful => Self::Unlawful,
            ErasureGround::LegalObligation => Self::LegalObligation,
            ErasureGround::Child => Self::Child,
        }
    }
}

/// Answers what goes with the record the body names.
pub async fn preview(operator: &Operator, request: Request) -> Response {
    let (parts, body) = request.into_parts();
    let (asked, _bytes) = match wire::posted::<ErasureQuestion>(&parts, body).await {
        Ok(asked) => asked,
        Err(refused) => return *refused,
    };
    if operator.store.journal().is_none() {
        return problem::refuse(Kind::JournalUnavailable, NO_JOURNAL);
    }
    let Some(record) = wire::uuid(&asked.record) else {
        return problem::refuse(Kind::InvalidRequest, NOT_AN_ERASURE);
    };
    let record = RecordId::from_uuid(record);
    let read = reach::asked(
        &operator.store,
        (&asked.body, &asked.system, &asked.number),
        record,
    )
    .await;
    let (goes, pseudonym_domains) = match read {
        Ok(read) => read,
        Err(error) => return refused(&error),
    };
    let call = records::Call::of_request(&parts, &operator.endpoint);
    let exchange = records::operator::erasure_preview(&call, &record.uuid().to_string());
    if let Err(error) = wire::record(operator, &parts, vec![exchange]).await {
        return wire::unaudited(&error);
    }
    let versions = goes.records.iter();
    let answer = ErasurePreview {
        records: versions
            .map(|(record, version)| (record.uuid().to_string(), version.unsigned_abs()))
            .collect(),
        persons: goes
            .persons
            .iter()
            .map(|one| one.uuid().to_string())
            .collect(),
        pseudonym_domains,
        warnings: vec![NO_HOLD.to_owned()],
    };
    outcome::body(StatusCode::OK, &answer, wire::JSON)
}

/// Reads `posted` as the erasure it asks for, `None` when it names none. That its
/// exceptions were checked is asked before ([`create`]).
fn read(posted: &NewErasure) -> Option<Erasure> {
    let case_number = posted.case_number.trim();
    if case_number.is_empty() || case_number.chars().count() > CASE {
        return None;
    }
    let records: Option<BTreeMap<RecordId, i32>> = posted
        .records
        .iter()
        .map(|(id, version)| {
            let version = i32::try_from(*version).ok()?;
            wire::uuid(id).map(|id| (RecordId::from_uuid(id), version))
        })
        .collect();
    let persons: Option<BTreeSet<PersonId>> = posted
        .persons
        .iter()
        .map(|id| wire::uuid(id).map(PersonId::from_uuid))
        .collect();
    Some(Erasure {
        body: posted.body.clone(),
        system: posted.system.clone(),
        record: RecordId::from_uuid(wire::uuid(&posted.record)?),
        number: IdentifierValue::new(posted.number.clone())?,
        goes: Goes {
            records: records?,
            persons: persons?,
        },
        ground: posted.ground.into(),
        case_number: case_number.to_owned(),
        pseudonym_domains: posted.pseudonym_domains.clone(),
    })
}

/// Erases the record the body names with all it says goes with it.
pub async fn create(operator: &Operator, request: Request) -> Response {
    let (parts, body) = request.into_parts();
    let (posted, _bytes) = match wire::posted::<NewErasure>(&parts, body).await {
        Ok(posted) => posted,
        Err(refused) => return *refused,
    };
    let Some(journal) = operator.store.journal() else {
        return problem::refuse(Kind::JournalUnavailable, NO_JOURNAL);
    };
    if !posted.exceptions_checked {
        return problem::refuse(Kind::InvalidRequest, UNCHECKED);
    }
    let Some(asked) = read(&posted) else {
        return problem::refuse(Kind::InvalidRequest, NOT_AN_ERASURE);
    };
    match erased(operator, &parts, journal, &asked).await {
        Ok(done) => outcome::body(StatusCode::OK, &done, wire::JSON),
        Err(refused) => *refused,
    }
}

/// Erases as `asked`, with the audit record in the same commit.
async fn erased(
    operator: &Operator,
    parts: &Parts,
    journal: &Journal,
    asked: &Erasure,
) -> Result<ErasureDone, Box<Response>> {
    let refuse = |error: EraseError| Box::new(refused(&error));
    let store = &operator.store;
    let erasing = erase::erase(store, asked, &context(parts)).await;
    let mut lined = erasing
        .map_err(refuse)?
        .lined(journal)
        .await
        .map_err(refuse)?;
    let ((done, line), told) = (lined.done(), lined.told().clone());
    let call = records::Call::of_request(parts, &operator.endpoint);
    let details = details(asked, done, line, &told.recipients);
    let mut exchanges = vec![records::operator::erasure(&call, &details)];
    exchanges.extend(told.records(&call));
    let audited = operator.audit.enlist(lined.connection(), &exchanges).await;
    audited.map_err(|error| Box::new(wire::unaudited(&error)))?;
    let line_safe = lined.commit().await.map_err(refuse)?;
    operator.audit.committed();
    store.announced();
    tracing::info!(act = %done.act, line, line_safe, "an administrator erased a record");
    Ok(answer(done, (line, line_safe), &told))
}

/// What the audit record says of the erasure: enough to do it again without the journal,
/// and its recipients, whom the patient can ask for (GDPR Art. 19).
fn details(
    asked: &Erasure,
    done: Erased,
    line: u64,
    recipients: &Recipients,
) -> Vec<(&'static str, String)> {
    let mut details = vec![
        ("act", done.act.to_string()),
        ("line", line.to_string()),
        ("system", asked.system.clone()),
        ("ground", asked.ground.point().to_owned()),
        ("case", asked.case_number.clone()),
        ("exceptions-checked", String::from("true")),
    ];
    let records = asked.goes.records.keys();
    details.extend(records.map(|one| ("record", one.uuid().to_string())));
    let untold = recipients.untold.iter();
    details.extend(untold.map(|one| ("not-told", one.clone())));
    let waiting = recipients.waiting.iter();
    details.extend(waiting.map(|one| ("waiting-for", one.clone())));
    details
}

/// What the administrator is told of `done`, whose line is safe or not.
fn answer(done: Erased, (line, line_safe): (u64, bool), told: &Told) -> ErasureDone {
    let count = |many: usize| u64::try_from(many).unwrap_or(u64::MAX);
    let mut warnings = vec![NO_HOLD.to_owned()];
    if !line_safe {
        warnings.insert(0, UNSAFE.to_owned());
    }
    ErasureDone {
        act: done.act.to_string(),
        line,
        line_safe,
        records: count(done.records),
        persons: count(done.persons),
        messages_withdrawn: count(done.messages),
        waiting_for: told.recipients.waiting.iter().cloned().collect(),
        tell_yourself: told.recipients.untold.iter().cloned().collect(),
        subscriptions_ended: told
            .ended
            .iter()
            .map(|one| SubscriptionEnded {
                id: one.id.to_string(),
                client_id: one.client.clone(),
                endpoint: address(&one.endpoint),
            })
            .collect(),
        stays: STAYS
            .iter()
            .map(|(what, why)| Stays {
                what: (*what).to_owned(),
                why: (*why).to_owned(),
            })
            .collect(),
        warnings,
    }
}

/// Answers why nothing was erased, or that nobody knows.
pub(super) fn refused(error: &EraseError) -> Response {
    let (kind, detail) = match error {
        EraseError::NotFound => (Kind::NotFound, NO_RECORD),
        EraseError::Stale => (Kind::Stale, STALE),
        EraseError::Feed(feed) if feed.retryable() => (Kind::Stale, STALE),
        EraseError::NotRefused => (Kind::NotFound, NOT_REFUSED),
        EraseError::Standing => (Kind::ErasureRefused, STANDING),
        EraseError::NotAnswered => (Kind::ErasureRefused, NOT_ANSWERED),
        EraseError::Replaced(_) => (Kind::ErasureRefused, REPLACED),
        EraseError::Sending(_) => (Kind::Stale, SENDING),
        EraseError::NamesPatient => (Kind::InvalidRequest, NAMES_PATIENT),
        EraseError::Held => (Kind::ErasureRefused, HELD),
        EraseError::Master => (Kind::ErasureRefused, MASTER),
        EraseError::Pseudonyms(_) => (Kind::ErasureRefused, PSEUDONYMS),
        EraseError::Unreadable { .. } => (Kind::ErasureRefused, UNREADABLE),
        EraseError::Named(_) | EraseError::Since | EraseError::Beside => {
            (Kind::ErasureRefused, NAMED)
        }
        EraseError::Journal(_) => (Kind::JournalUnavailable, JOURNAL),
        EraseError::Unknown(_) => (Kind::OutcomeUnknown, UNKNOWN),
        EraseError::Feed(_) => {
            tracing::error!(error = %ferrohealth_server::run::chain(error), "a record could not be erased");
            return wire::failed(&OperatorError::Unadmitted("erasure"));
        }
    };
    tracing::warn!(error = %ferrohealth_server::run::chain(error), "an erasure was refused");
    problem::refuse(kind, detail)
}
