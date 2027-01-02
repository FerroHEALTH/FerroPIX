// SPDX-FileCopyrightText: Cadasto B.V.
// SPDX-License-Identifier: BUSL-1.1

//! A resolved duplicate: the record of the subsumed identifier replaced by the
//! survivor's, its references with it (`docs/architecture.md` §4.3).

use std::sync::Arc;

use fhir_types::r4::patient::Patient;
use sqlx::PgConnection;
use uuid::Uuid;

use crate::config::section::domain::DomainKind;
use crate::feed::ahead;
use crate::feed::attempt::{
    Resolving, announced, authoritative_keys, condition, current, identity_keys, me,
};
use crate::feed::gained::Gift;
use crate::feed::write::{Carried, Locked, Subjects, Valid};
use crate::feed::{
    Action, Applied, Context, Fed, FeedError, Feeder, announce, gained, link, store, undone, write,
};
use crate::matching::subject::IdentifierKey;
use crate::store::Store;
use crate::store::held::{self, Held};
use crate::store::label;
use crate::store::record::{self, Domain, PersonId, RecordId};
use crate::store::seal::IdentifierValue;
use crate::store::shared_number::Numbers;

impl Feeder {
    /// Writes the resolved duplicate `resolving` with `patient` in
    /// `transaction`.
    pub(super) async fn resolve_in(
        &self,
        transaction: &mut PgConnection,
        resolving: &Resolving<'_>,
        patient: &Patient,
        context: &Context,
    ) -> Result<Applied, FeedError> {
        let keys = self.store.sealer();
        let domains = record::domains_seen(&mut *transaction).await?;
        let (domain, subsumed) = condition(&domains.list, resolving.system, resolving.subsumed)?;
        let (_, survivor) = condition(&domains.list, resolving.system, resolving.survivor)?;
        let now = (Valid::Now, context.zone);
        let carried = write::carried(patient, &domains.list, keys, now)?;
        let stated = match resolving.states {
            Some(states) => write::carried(&states.identifiers, &domains.list, keys, now)?,
            None => Vec::new(),
        };
        let subsumed_hmac = keys.hmac(domain.id.uuid(), &subsumed);
        let survivor_hmac = keys.hmac(domain.id.uuid(), &survivor);
        let mut identities = identity_keys(&subsumed_hmac, &carried);
        identities.push(record::identity_key(&survivor_hmac));
        identities.extend(authoritative_keys(&stated));
        write::advisory(&mut *transaction, identities).await?;
        let named = (domain, &survivor, &survivor_hmac);
        let kept = surviving(&mut *transaction, &self.store, named).await?;
        // The identifiers of the domain fed are records of their own.
        let beside = |mut numbers: Vec<Carried>| {
            numbers.retain(|number| number.domain != domain.id);
            numbers
        };
        let fed = Fed::new(patient, &carried, None)?;
        let locked =
            write::lock_or_insert(&mut *transaction, &self.store, domain, &subsumed, &fed).await?;
        // Boxed, so the other messages do not carry its size.
        let dead = Box::pin(self.dead_when_replaced(&mut *transaction, &locked, patient)).await?;
        let patient = dead.as_deref().unwrap_or(patient);
        let fed = Fed::new(patient, &carried, None)?;
        self.one_patient(&mut *transaction, (&locked, patient), &kept, &domains.list)
            .await?;
        let before = if locked.active && !locked.created && !locked.removed {
            beside(
                current(&mut *transaction, keys, locked.id, &domains.list)
                    .await?
                    .1,
            )
        } else {
            Vec::new()
        };
        self.write_version(&mut *transaction, (&locked, &fed), None, None, context)
            .await?;
        let (action, former, waiting) =
            replace(&mut *transaction, (&locked, patient), &kept, context).await?;
        let named = beside(carried.clone());
        let (mut subject, mut numbers, mut version) =
            current(&mut *transaction, keys, kept.id, &domains.list).await?;
        let locks = [&numbers, &named, &before].map(|list| authoritative_keys(list));
        write::advisory(&mut *transaction, locks.concat()).await?;
        let (person, known) = known(&mut *transaction, kept.id, &domains.numbers).await?;
        let (merge, joined) = undone::keep_announced(
            &mut *transaction,
            (&locked, action, former),
            (kept.id, person),
            context,
        )
        .await?;
        let gift = Gift {
            merge,
            at: resolving.states.and_then(|states| states.at),
            stated: &stated,
            subsumed: [&named, &before],
            person: &known,
        };
        let holds = (&kept, numbers.clone());
        let (given, mut declined) =
            gained::give(&mut *transaction, keys, holds, gift, &domains.list, context).await?;
        if given {
            (subject, numbers, version) =
                current(&mut *transaction, keys, kept.id, &domains.list).await?;
        }
        if waiting {
            ahead::left(&mut *transaction, &locked, &mut declined).await?;
        }
        let mut me = me(
            kept.id,
            version,
            &subject,
            &numbers,
            (&domains.local, &domains.numbers),
            domain.kind == DomainKind::Master,
        );
        me.own = Some(IdentifierKey::new(domain.id.uuid(), survivor_hmac));
        let linked = link::cross_reference(&mut *transaction, self, &me, None, context).await?;
        let merged: Vec<PersonId> = joined.into_iter().chain(linked.merged).collect();
        let changes = announced(linked.person, (&merged, linked.left), false);
        announce::announce(&mut *transaction, &self.store, &changes).await?;
        Ok(Applied {
            merged,
            minted: linked.minted,
            candidates: linked.candidates,
            scored: linked.scored,
            domains: Some(Arc::new(domains)),
            declined,
            ..Applied::of(Action::ResolveDuplicate, locked.id, linked.person)
        })
    }
}

/// Returns the person `record` is in, and the identifiers that person holds.
async fn known(
    connection: &mut PgConnection,
    record: RecordId,
    numbers: &Numbers,
) -> Result<(Option<PersonId>, Held), FeedError> {
    let Some(person) = link::open_person(&mut *connection, record).await? else {
        return Ok((None, Held::default()));
    };
    let mut held = held::of_persons(connection, &[person.uuid()], numbers).await?;
    let held = held.remove(&person.uuid()).unwrap_or_default();
    Ok((Some(person), held))
}

/// Locks the record of `value` in `domain`, whose HMAC is `hmac` and which is to survive.
async fn surviving(
    connection: &mut PgConnection,
    store: &Store,
    (domain, value, hmac): (&Domain, &IdentifierValue, &[u8; 32]),
) -> Result<Locked, FeedError> {
    match write::lock(&mut *connection, domain.id, hmac).await? {
        Some(kept) if kept.active && !kept.removed => Ok(kept),
        Some(_) => Err(FeedError::SurvivorNotFound),
        None => {
            write::admit(connection, store, domain, value).await?;
            Err(FeedError::SurvivorNotFound)
        }
    }
}

/// Makes the record `kept` replace `locked`, whose link closes, and returns the
/// action that records it, the person the link was to, and whether an identifier
/// of `locked` whose period begins later was kept ([`ahead`]).
///
/// `locked` keeps the stricter of its confidentiality and `stated`, what the message
/// states of it, and gives it to `kept` with what its own merges gave it (#1356).
async fn replace(
    connection: &mut PgConnection,
    (locked, stated): (&Locked, &Patient),
    kept: &Locked,
    context: &Context,
) -> Result<(Uuid, Option<PersonId>, bool), FeedError> {
    let subjects = Subjects {
        record: Some(locked.id),
        ..Subjects::default()
    };
    let action = write::recorded(
        &mut *connection,
        "resolve-duplicate",
        context,
        subjects,
        None,
    )
    .await?;
    let (held, waiting): (Option<i16>, Option<bool>) = sqlx::query_as(
        "WITH block AS (UPDATE pix.record_block SET active = false WHERE record_id = $1)
         UPDATE pix.source_record SET active = false, replaced_by = $2 WHERE id = $1
         RETURNING confidentiality, dated AND EXISTS (
             SELECT 1 FROM pix.identifier_ahead a WHERE a.record_id = $1 AND a.due_at IS NOT NULL
         )",
    )
    .bind(locked.id.uuid())
    .bind(kept.id.uuid())
    .fetch_one(&mut *connection)
    .await
    .map_err(store)?;
    let stated = label::stated(stated);
    if held.is_some() || stated.is_some() {
        label::give(&mut *connection, locked.id, stated, kept.id).await?;
    }
    let former = link::close_link(connection, locked.id, action).await?;
    Ok((action, former, waiting.unwrap_or(false)))
}
