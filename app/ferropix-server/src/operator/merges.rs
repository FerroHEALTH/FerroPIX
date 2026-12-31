// SPDX-FileCopyrightText: Cadasto B.V.
// SPDX-License-Identifier: BUSL-1.1

//! A steward's merge and its revert, and the preview of either
//! (`docs/architecture.md` §4.3, §12.3 and §12.4).
//!
//! The preview answers the whole effect and changes nothing, and records a
//! `view` steward action and a BALP Patient Read of each person it shows. A merge and a revert carry the
//! versions the steward read and a reason; each is one steward action and
//! one BALP Patient Update of the person it leaves standing, written before
//! the transaction commits. A revert that is not of the survivor's latest
//! merge is refused `409` and names the merge to revert first. No
//! specification governs the screens: our own design; PMIR 1.6.0
//! §2:3.93.4.1.3 admits the local unmerge policy.

use crate::outcome::body;
use axum::extract::Request;
use axum::response::Response;
use ferropix_operator_api::candidate::PersonIdentifier;
use ferropix_operator_api::merge::{
    NewMerge, Outcome as MergeOutcome, Party, Preview, PreviewQuery, PseudonymMove, Revert,
};
use ferropix_operator_api::patient::{DomainRef, Masked, Summary};
use ferropix_operator_api::person::Whose;
use http::StatusCode;
use http::request::Parts;
use ihe_atna::balp::{Exchange, Outcome};
use serde::de::DeserializeOwned;
use sqlx::PgConnection;
use uuid::Uuid;

use crate::audit::records::{self, operator::StewardAction};
use crate::feed::apart::held_records;
use crate::feed::belonging::{self, Minted};
use crate::feed::merging::{self, Change, MergeRequest, RevertError, Undo};
use crate::feed::steward::DecideError;
use crate::feed::{Context, undone};
use crate::operator::candidates::TWO_IDENTIFIERS;
use crate::operator::change::requested;
use crate::operator::person::{UTC, carried, leading, records as person_records};
use crate::operator::questions::STILL_JOINED;
use crate::operator::{
    Operator, OperatorError, demographics, domain_kind, merged, opened, pair, snapshot, wire,
};
use crate::problem::{self, Kind};
use crate::store::record::{Channel, PersonId};
use crate::store::seal::Sealer;

/// The detail of an id that names no person or no merge.
pub const NOT_FOUND: &str = "no person or merge has this id";

/// The detail of a change made on what moved since it was read.
pub const STALE: &str =
    "a person changed or the merge was reverted since it was read; reload the preview";

/// The detail of a change that leaves a pseudonym of either patient.
pub(super) const WHOSE_PSEUDONYM: &str = "a pseudonym was made while the two patients were one person, so what is filed under it can be of either; nothing was changed: say in `pseudonyms` whose it is, or `unknown`";

/// The detail of a preview or a merge that does not name two
/// different persons, or names a merge too.
pub const NOT_TWO: &str = "a merge names two different persons, survivor and merged, and a revert preview names one merge";

/// The detail of a revert of a merge that is not the survivor's latest.
pub const NOT_LATEST: &str =
    "a later merge of the survivor has to be reverted first; the revert preview names it";

/// The detail of a change without a reason, or one too long.
pub const NO_REASON: &str =
    "a merge, a revert and a separation need a reason of at most 500 characters";

/// The longest reason a change takes, in characters.
const REASON: usize = 500;

/// Answers the preview of the merge or the revert the query names.
pub async fn preview(operator: &Operator, request: Request) -> Response {
    let (parts, _body) = request.into_parts();
    let query: PreviewQuery = match wire::query(&parts) {
        Ok(query) => query,
        Err(refused) => return *refused,
    };
    let ids = |text: &Option<String>| text.as_deref().map(wire::uuid);
    let read = match (ids(&query.survivor), ids(&query.merged), ids(&query.revert)) {
        (Some(Some(survivor)), Some(Some(merged)), None) if survivor != merged => {
            read_merge(operator, survivor, merged).await
        }
        (None, None, Some(Some(merge))) => read_revert(operator, merge).await,
        _ => return problem::refuse(Kind::InvalidRequest, NOT_TWO),
    };
    let preview = match read {
        Ok(Some(preview)) => preview,
        Ok(None) => return problem::refuse(Kind::NotFound, NOT_FOUND),
        Err(error) => return wire::failed(&error),
    };
    let shown: Vec<&String> = std::iter::once(&preview.survivor)
        .chain(&preview.merged)
        .map(|party| &party.id)
        .collect();
    if let Err(error) = wire::record_views(operator, &parts, &shown).await {
        return wire::failed(&error);
    }
    let call = records::Call::of_request(&parts, &operator.endpoint);
    let exchanges = shown
        .iter()
        .map(|person| {
            records::operator::steward(
                &call,
                StewardAction::View,
                &format!("Patient/{person}"),
                Outcome::Success,
            )
        })
        .collect();
    if let Err(error) = wire::record(operator, &parts, exchanges).await {
        return wire::unaudited(&error);
    }
    body(StatusCode::OK, &preview, wire::JSON)
}

/// Merges the two persons the request posts.
pub async fn create(operator: &Operator, request: Request) -> Response {
    let (parts, body) = request.into_parts();
    let (posted, _bytes) = match wire::posted::<NewMerge>(&parts, body).await {
        Ok(posted) => posted,
        Err(refused) => return *refused,
    };
    let reason = match reason(&posted.reason) {
        Ok(reason) => reason,
        Err(refused) => return *refused,
    };
    let (Some(survivor), Some(merged)) = (wire::uuid(&posted.survivor), wire::uuid(&posted.merged))
    else {
        return problem::refuse(Kind::InvalidRequest, NOT_TWO);
    };
    if survivor == merged {
        return problem::refuse(Kind::InvalidRequest, NOT_TWO);
    }
    let merge_request = MergeRequest {
        survivor: PersonId::from_uuid(survivor),
        survivor_version: posted.survivor_version,
        merged: PersonId::from_uuid(merged),
        merged_version: posted.merged_version,
        reason,
    };
    let made = merging::merge(&operator.store, &merge_request, &context(&parts)).await;
    let (transaction, change) = match made {
        Ok(made) => made,
        Err(error) => return refused(&error),
    };
    finish(operator, &parts, transaction, &change, change.survivor).await
}

/// Reverts the merge the matched route's `{id}` names.
pub async fn revert(operator: &Operator, request: Request) -> Response {
    let (parts, body) = request.into_parts();
    let Some(merge) = wire::path_id(&parts) else {
        return problem::refuse(Kind::NotFound, NOT_FOUND);
    };
    let (posted, _bytes) = match wire::posted::<Revert>(&parts, body).await {
        Ok(posted) => posted,
        Err(refused) => return *refused,
    };
    let reason = match reason(&posted.reason) {
        Ok(reason) => reason,
        Err(refused) => return *refused,
    };
    let asked = Undo {
        merge,
        read: posted.survivor_version,
        reason,
        whose: posted.pseudonyms.map(whose),
    };
    let made = merging::revert(&operator.store, &asked, &context(&parts)).await;
    let (transaction, change) = match made {
        Ok(made) => made,
        Err(RevertError::NotLatest { .. }) => {
            return problem::refuse(Kind::LaterMerge, NOT_LATEST);
        }
        Err(RevertError::Decide(error)) => return refused(&error),
    };
    let restored = change.merged.unwrap_or(change.survivor);
    finish(operator, &parts, transaction, &change, restored).await
}

/// Writes the BALP record of `change` on `person`, commits, and answers.
async fn finish(
    operator: &Operator,
    parts: &Parts,
    transaction: sqlx::Transaction<'static, sqlx::Postgres>,
    change: &Change,
    person: PersonId,
) -> Response {
    let call = records::Call::of_request(parts, &operator.endpoint);
    let exchange = records::operator::steward(
        &call,
        StewardAction::Decide,
        &format!("Patient/{}", person.uuid()),
        Outcome::Success,
    );
    let mut exchanges = vec![exchange];
    exchanges.extend(made_for(&call, &change.minted));
    if let Err(refused) = wire::commit(operator, transaction, &exchanges).await {
        return *refused;
    }
    operator.store.announced();
    tracing::info!(
        moved = change.moved,
        "a steward merged or unmerged two persons"
    );
    body(
        StatusCode::OK,
        &MergeOutcome {
            merge: change.merge.to_string(),
            action: change.action.to_string(),
            survivor: change.survivor.uuid().to_string(),
            merged: change.merged.map(|merged| merged.uuid().to_string()),
            moved: change.moved,
            removed: change.removed,
        },
        wire::JSON,
    )
}

/// Whose a pseudonym is, as the operator document says it.
pub(super) const fn whose(stated: Whose) -> belonging::Whose {
    match stated {
        Whose::ThisPatient => belonging::Whose::Staying,
        Whose::OtherPatient => belonging::Whose::Leaving,
        Whose::Unknown => belonging::Whose::Unknown,
    }
}

/// The BALP record of each pseudonym `minted` for a person taken apart from another.
pub(super) fn made_for(call: &records::Call, minted: &[Minted]) -> Vec<Exchange> {
    let made = |one: &Minted| {
        let person = format!("Patient/{}", one.person.uuid());
        records::pseudonym_minted(call, &person, &one.namespace, Outcome::Success)
    };
    minted.iter().map(made).collect()
}

/// The actor, channel and request of `parts`.
pub(super) fn context(parts: &Parts) -> Context {
    Context {
        actor: wire::actor(parts),
        channel: Channel::Fhir,
        zone: None,
        request_id: wire::request_id(parts),
    }
}

/// Returns the trimmed `posted` reason, refusing a blank or a long one.
pub(super) fn reason(posted: &str) -> Result<String, Box<Response>> {
    let reason = posted.trim();
    if reason.is_empty() || reason.chars().count() > REASON {
        return Err(Box::new(problem::refuse(Kind::ReasonRequired, NO_REASON)));
    }
    Ok(reason.to_owned())
}

/// Returns the parts, the id of the path, the body `T` a `POST` posts and the reason that
/// `stated` finds in it.
///
/// # Errors
///
/// As [`requested`], and the refusal of a blank or a long reason.
pub(super) async fn reasoned<T: DeserializeOwned>(
    request: Request,
    missing: &'static str,
    stated: impl Fn(&T) -> String,
) -> Result<(Parts, Uuid, T, String), Box<Response>> {
    let (parts, id, posted) = requested::<T>(request, missing).await?;
    let reason = reason(&stated(&posted))?;
    Ok((parts, id, posted, reason))
}

/// The answer of a change the store did not make.
pub(super) fn refused(error: &DecideError) -> Response {
    match error {
        DecideError::NotFound => problem::refuse(Kind::NotFound, NOT_FOUND),
        DecideError::Stale => problem::refuse(Kind::Stale, STALE),
        DecideError::IdentifierConflict => {
            problem::refuse(Kind::IdentifierConflict, TWO_IDENTIFIERS)
        }
        DecideError::StillJoined => problem::refuse(Kind::StillOnePerson, STILL_JOINED),
        DecideError::WhosePseudonym => problem::refuse(Kind::WhosePseudonym, WHOSE_PSEUDONYM),
        // NOTE: docs/architecture.md §4.3, a deadlock the database broke changed nothing, and the
        // persons moved with the transaction that won it.
        DecideError::Feed(error) if error.retryable() => problem::refuse(Kind::Stale, STALE),
        DecideError::Feed(error) => {
            tracing::error!(error = %ferrohealth_server::run::chain(error), "a merge or a revert could not be made");
            wire::failed(&OperatorError::Unadmitted("merge"))
        }
    }
}

/// Reads the preview of merging `merged` into `survivor`, or `None` when
/// either is unknown.
async fn read_merge(
    operator: &Operator,
    survivor: Uuid,
    merged: Uuid,
) -> Result<Option<Preview>, OperatorError> {
    let mut snapshot = snapshot(&operator.store).await?;
    let sealer = operator.store.sealer();
    let shown = [
        leading(&mut snapshot, survivor).await?,
        leading(&mut snapshot, merged).await?,
    ]
    .map(|served| served.map_or_default(demographics::shown));
    let [survivor_shown, merged_shown] = shown;
    let (Some(survivor_party), Some(merged_party)) = (
        party(&mut snapshot, sealer, survivor, survivor_shown).await?,
        party(&mut snapshot, sealer, merged, merged_shown).await?,
    ) else {
        return Ok(None);
    };
    let conflicts = pair::conflicts(&mut snapshot, sealer, survivor, merged).await?;
    let pseudonyms = pseudonyms_of(&mut snapshot, merged).await?;
    let candidates: Vec<Uuid> = sqlx::query_scalar(concat!(
        "WITH RECURSIVE ",
        held_records!(),
        " SELECT c.id FROM pix.candidate c
         JOIN held a ON a.id = c.record_a
         JOIN held b ON b.id = c.record_b AND b.person <> a.person
         WHERE c.status IN ('open', 'deferred')
         ORDER BY c.id"
    ))
    .bind([survivor, merged])
    .fetch_all(&mut *snapshot)
    .await?;
    Ok(Some(Preview {
        survivor: survivor_party,
        revert: None,
        reason: None,
        first_revert: None,
        conflicts,
        identifiers: merged_party.identifiers.clone(),
        stays: Vec::new(),
        removes: Vec::new(),
        merged: Some(merged_party),
        pseudonyms,
        subscriptions: subscriptions(&mut snapshot).await?,
        candidates: candidates.iter().map(Uuid::to_string).collect(),
    }))
}

/// Reads the preview of reverting the merge `merge`, or `None` when the
/// store holds no such merge.
async fn read_revert(operator: &Operator, merge: Uuid) -> Result<Option<Preview>, OperatorError> {
    let mut snapshot = snapshot(&operator.store).await?;
    let row: Option<(Uuid, Option<Uuid>, Option<String>)> =
        sqlx::query_as("SELECT survivor_id, merged_id, reason FROM pix.merge WHERE id = $1")
            .bind(merge)
            .fetch_optional(&mut *snapshot)
            .await?;
    let Some((survivor, merged, reason)) = row else {
        return Ok(None);
    };
    let sealer = operator.store.sealer();
    let (survivor_shown, merged_shown) = merged::summaries(&mut snapshot, merge).await?;
    let Some(survivor_party) = party(&mut snapshot, sealer, survivor, survivor_shown).await? else {
        return Ok(None);
    };
    let (merged_party, pseudonyms) = match merged {
        Some(merged) => (
            party(&mut snapshot, sealer, merged, merged_shown).await?,
            pseudonyms_of(&mut snapshot, merged).await?,
        ),
        None => (None, Vec::new()),
    };
    let moved = undone::records(&mut snapshot, merge).await?;
    let records = records_of(&mut snapshot, sealer, &moved.back).await?;
    let stays = records_of(&mut snapshot, sealer, &moved.stay).await?;
    let removes = records_of(&mut snapshot, sealer, &moved.removed).await?;
    let first_revert = merging::latest(&mut snapshot, PersonId::from_uuid(survivor))
        .await?
        .filter(|latest| *latest != merge);
    Ok(Some(Preview {
        survivor: survivor_party,
        merged: merged_party,
        revert: Some(merge.to_string()),
        reason,
        first_revert: first_revert.map(|merge| merge.to_string()),
        conflicts: Vec::new(),
        identifiers: records,
        stays,
        removes,
        pseudonyms,
        subscriptions: subscriptions(&mut snapshot).await?,
        candidates: Vec::new(),
    }))
}

/// Reads `person` as a party of a merge that shows `summary`, or `None` when it
/// is unknown.
async fn party(
    connection: &mut PgConnection,
    sealer: &Sealer,
    person: Uuid,
    summary: Summary,
) -> Result<Option<Party>, OperatorError> {
    let Some(version) = merging::version(connection, PersonId::from_uuid(person))
        .await
        .map_err(|_error| OperatorError::Unadmitted("person version"))?
    else {
        return Ok(None);
    };
    let created_at: String = sqlx::query_scalar(sqlx::AssertSqlSafe(format!(
        "SELECT to_char(created_at AT TIME ZONE 'UTC', '{UTC}') FROM pix.person WHERE id = $1"
    )))
    .bind(person)
    .fetch_one(&mut *connection)
    .await?;
    Ok(Some(Party {
        id: person.to_string(),
        version,
        summary,
        created_at,
        identifiers: identifiers_of(connection, sealer, person).await?,
    }))
}

/// Reads every identifier of `person`, masked.
pub(super) async fn identifiers_of(
    connection: &mut PgConnection,
    sealer: &Sealer,
    person: Uuid,
) -> Result<Vec<PersonIdentifier>, OperatorError> {
    let (own, _records) = person_records(connection, sealer, person).await?;
    let carried = carried(connection, sealer, &[person]).await?;
    Ok(own
        .into_iter()
        .filter(|row| row.link.is_some())
        .chain(carried)
        .map(|row| PersonIdentifier {
            domain: row.domain,
            last: row.last,
        })
        .collect())
}

/// One record's identifier as the store holds it.
type RecordIdentifier = (
    Uuid,
    String,
    String,
    String,
    Option<Vec<u8>>,
    Option<String>,
);

/// Reads the identifiers of the records `ids`, masked.
pub(super) async fn records_of(
    connection: &mut PgConnection,
    sealer: &Sealer,
    ids: &[Uuid],
) -> Result<Vec<PersonIdentifier>, OperatorError> {
    let rows: Vec<RecordIdentifier> = sqlx::query_as(
        "SELECT d.id, d.system, d.name, d.kind, r.identifier_sealed, r.identifier_value
         FROM pix.source_record r JOIN pix.identifier_domain d ON d.id = r.domain_id
         WHERE r.id = ANY($1) ORDER BY d.system, r.id",
    )
    .bind(ids)
    .fetch_all(&mut *connection)
    .await?;
    rows.into_iter()
        .map(|(domain, system, name, kind, sealed, plain)| {
            let value = opened(sealer, domain, sealed.as_deref(), plain.as_deref())?;
            Ok(PersonIdentifier {
                domain: DomainRef {
                    id: domain.to_string(),
                    system,
                    name,
                    kind: domain_kind(&kind)?,
                },
                last: Masked::of(value.expose()),
            })
        })
        .collect()
}

/// Reads the pseudonyms `person` holds, masked.
pub(super) async fn pseudonyms_of(
    connection: &mut PgConnection,
    person: Uuid,
) -> Result<Vec<PseudonymMove>, OperatorError> {
    let rows: Vec<(String, String, Uuid)> = sqlx::query_as(
        "SELECT d.namespace, d.name, p.value
         FROM pix.pseudonym p JOIN pix.pseudonym_domain d ON d.id = p.domain_id
         WHERE p.person_id = $1 ORDER BY d.namespace",
    )
    .bind(person)
    .fetch_all(&mut *connection)
    .await?;
    Ok(rows
        .into_iter()
        .map(|(namespace, name, value)| PseudonymMove {
            namespace,
            name,
            last: Masked::of(&value.to_string()),
        })
        .collect())
}

/// Counts the PMIR subscriptions a change is announced to.
async fn subscriptions(connection: &mut PgConnection) -> Result<u64, OperatorError> {
    let active: i64 =
        sqlx::query_scalar("SELECT count(*) FROM pix.subscription WHERE status = 'active'")
            .fetch_one(&mut *connection)
            .await?;
    Ok(active.unsigned_abs())
}
