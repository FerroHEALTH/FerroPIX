// SPDX-FileCopyrightText: Cadasto B.V.
// SPDX-License-Identifier: BUSL-1.1

//! A resolved duplicate: the record of the subsumed identifier replaced by the
//! survivor's, its references with it (`docs/architecture.md` §4.3).

use std::sync::Arc;

use fhir_types::r4::patient::Patient;
use sqlx::PgConnection;
use uuid::Uuid;

use crate::config::section::domain::DomainKind;
use crate::feed::attempt::{
    Resolving, announced, authoritative_keys, condition, current, identity_keys, me,
};
use crate::feed::gained::Gift;
use crate::feed::write::{Carried, Locked, Subjects};
use crate::feed::{
    Action, Applied, Context, Fed, FeedError, Feeder, announce, gained, link, store, undone, write,
};
use crate::store::held::{self, Held};
use crate::store::label::{self, Confidentiality};
use crate::store::record::{self, PersonId};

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
        let carried = write::carried(patient, &domains.list, keys)?;
        let stated = match resolving.states {
            Some(states) => write::carried(&states.identifiers, &domains.list, keys)?,
            None => Vec::new(),
        };
        let subsumed_hmac = keys.hmac(domain.id.uuid(), &subsumed);
        let survivor_hmac = keys.hmac(domain.id.uuid(), &survivor);
        let mut identities = identity_keys(&subsumed_hmac, &carried);
        identities.push(record::identity_key(&survivor_hmac));
        identities.extend(authoritative_keys(&stated));
        write::advisory(&mut *transaction, identities).await?;
        let Some(kept) = write::lock(&mut *transaction, domain.id, &survivor_hmac).await? else {
            return Err(FeedError::SurvivorNotFound);
        };
        if !kept.active || kept.removed {
            return Err(FeedError::SurvivorNotFound);
        }
        // The identifiers of the domain fed are records of their own.
        let beside = |mut numbers: Vec<Carried>| {
            numbers.retain(|number| number.domain != domain.id);
            numbers
        };
        let fed = Fed::new(patient, &carried)?;
        let locked =
            write::lock_or_insert(&mut *transaction, keys, domain, &subsumed, &fed).await?;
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
        let (action, former) =
            replace(&mut *transaction, (&locked, patient), &kept, context).await?;
        let named = beside(carried.clone());
        let (mut subject, mut numbers, mut version) =
            current(&mut *transaction, keys, kept.id, &domains.list).await?;
        let locks = [&numbers, &named, &before].map(|list| authoritative_keys(list));
        write::advisory(&mut *transaction, locks.concat()).await?;
        let person = link::open_person(&mut *transaction, kept.id).await?;
        let known = match person {
            Some(person) => held::of_persons(&mut *transaction, &[person.uuid()], &domains.numbers)
                .await?
                .remove(&person.uuid())
                .unwrap_or_default(),
            None => Held::default(),
        };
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
        let (given, declined) =
            gained::give(&mut *transaction, keys, holds, gift, &domains.list, context).await?;
        if given {
            (subject, numbers, version) =
                current(&mut *transaction, keys, kept.id, &domains.list).await?;
        }
        let mut merged: Vec<PersonId> = joined.into_iter().collect();
        let me = me(
            kept.id,
            version,
            &subject,
            &numbers,
            (&domains.local, &domains.numbers),
            domain.kind == DomainKind::Master,
        );
        let linked = link::cross_reference(&mut *transaction, self, &me, None, context).await?;
        merged.extend(linked.merged);
        let changes = announced(linked.person, &merged, false);
        announce::announce(&mut *transaction, &self.store, &changes).await?;
        Ok(Applied {
            action: Action::ResolveDuplicate,
            record: locked.id,
            person: linked.person,
            merged,
            candidates: linked.candidates,
            scored: linked.scored,
            domains: Some(Arc::new(domains)),
            declined,
        })
    }
}

/// Makes the record `kept` replace `locked`, whose link closes, and returns the
/// action that records it and the person the link was to.
///
/// `locked` keeps the stricter of its confidentiality and `stated`, what the message
/// states of it, and gives it to `kept` with what its own merges gave it (#1356).
async fn replace(
    connection: &mut PgConnection,
    (locked, stated): (&Locked, &Patient),
    kept: &Locked,
    context: &Context,
) -> Result<(Uuid, Option<PersonId>), FeedError> {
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
    sqlx::query(
        "WITH block AS (
             UPDATE pix.record_block SET active = false WHERE record_id = $1
         ), replaced AS (
             UPDATE pix.source_record
             SET active = false, replaced_by = $2,
                 confidentiality = CASE
                     WHEN pix.confidentiality_rank($3)
                          > coalesce(pix.confidentiality_rank(confidentiality), 0) THEN $3
                     ELSE confidentiality END
             WHERE id = $1
             RETURNING id, confidentiality, confidentiality_given
         )
         UPDATE pix.source_record k
         SET confidentiality_given = coalesce(k.confidentiality_given, '{}')
             || coalesce(r.confidentiality_given, '{}')
             || CASE WHEN r.confidentiality IS NULL THEN '{}'
                     ELSE jsonb_build_object(r.id, r.confidentiality) END
         FROM replaced r
         WHERE k.id = $2
           AND (r.confidentiality IS NOT NULL OR r.confidentiality_given IS NOT NULL)",
    )
    .bind(locked.id.uuid())
    .bind(kept.id.uuid())
    .bind(label::stated(stated).map(Confidentiality::code))
    .execute(&mut *connection)
    .await
    .map_err(store)?;
    let former = link::close_link(connection, locked.id, action).await?;
    Ok((action, former))
}
