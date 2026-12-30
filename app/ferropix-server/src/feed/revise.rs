// SPDX-FileCopyrightText: Cadasto B.V.
// SPDX-License-Identifier: BUSL-1.1

//! The revision of one record inside the feed transaction: the record locked
//! or inserted, a message that states only what changed completed from the
//! record's current version, and the version written and cross-referenced
//! (`docs/architecture.md` §4.3). No specification governs the steps: our own
//! design.

use std::sync::Arc;

use fhir_types::r4::patient::Patient;
use sqlx::PgConnection;

use crate::config::section::domain::DomainKind;
use crate::feed::ahead;
use crate::feed::attempt::{self, Revising, announced, authoritative_keys, current, me};
use crate::feed::change::{self, Completed, Part, Stated};

use crate::feed::gained::{self, Declined};
use crate::feed::link::candidates::{self, Binds};
use crate::feed::link::passed;
use crate::feed::whose::{Periods, Target};
use crate::feed::write::{self, Carried, Locked, Valid};
use crate::feed::{
    Action, Applied, Context, Fed, FeedError, Feeder, announce, link, master, undone,
};
use crate::matching::features::Changed;
use crate::matching::subject::IdentifierKey;
use crate::store::StoreError;
use crate::store::demographics;
use crate::store::identifier::{Ending, Rule};
use crate::store::label;
use crate::store::record::{self, Domains, RecordId};

impl Feeder {
    /// Locks the record `identity` names for `revising`, `None` when the store
    /// holds none, with its head when the revision states only what changed.
    ///
    /// `under` is the fingerprint of the domains the identity was read under,
    /// when the transaction opened with its locks.
    async fn locked(
        &self,
        transaction: &mut PgConnection,
        revising: &Revising<'_>,
        identity: &attempt::Identity,
        under: Option<&str>,
    ) -> Result<(Option<Locked>, Option<write::Head>), FeedError> {
        let (domain, own) = (&identity.domain, &identity.own);
        let completing = revising.stated.is_some();
        if let Some(fingerprint) = under {
            let read = write::lock_under(&mut *transaction, (domain, fingerprint), own, completing)
                .await?;
            let Some(read) = read else {
                self.store.domains().read(&mut *transaction).await?;
                return Err(FeedError::Contention);
            };
            return Ok(read);
        }
        let locked = write::lock(&mut *transaction, domain.id, own).await?;
        if revising.master.is_some_and(|master| master.known)
            && locked.is_none_or(|locked| locked.removed)
        {
            return Err(FeedError::NotFound);
        }
        let head = match &locked {
            Some(locked) if completing => write::head(&mut *transaction, locked).await?,
            _ => None,
        };
        Ok((locked, head))
    }

    /// Returns the version `patient` makes of the locked record `locked`, whose
    /// current version is `head`, and makes `carried` the identifiers it then
    /// holds, `lost` those merges gave it and the message leaves out.
    ///
    /// `None` when `revising` states the whole record, and for a record the
    /// store does not hold or removed, which begins anew.
    async fn completed(
        &self,
        transaction: &mut PgConnection,
        (locked, head): (Option<Locked>, Option<write::Head>),
        (revising, patient): (&Revising<'_>, &Patient),
        domains: &[record::Domain],
        numbers: (&mut Vec<Carried>, &mut Vec<Declined>),
    ) -> Result<Option<Completed>, FeedError> {
        let locked = locked.filter(|locked| !locked.removed);
        let (Some(locked), Some(stated)) = (locked, revising.stated) else {
            return Ok(None);
        };
        // NOTE: PostgreSQL 18 §13.2.1: a statement that waited for the row lock still
        // reads other tables as of its start, so a version just committed is not seen.
        let head = head.ok_or(FeedError::Contention)?;
        let stated = match &head.stated {
            // A version that states no list may hold identifiers merges gave. Boxed, so
            // most messages do not carry the size of the steps these take.
            Some(before)
                if stated.needs_history(before) || !before.parts.has(Part::Identifiers) =>
            {
                Box::pin(self.listed(&mut *transaction, locked.id, stated, domains, numbers))
                    .await?
            }
            Some(before) => stated.take(&[*before]),
            None => stated.take(&[]),
        };
        let before = demographics::patient(&head.demographics)?;
        Ok(Some(change::complete(
            before,
            head.stated.as_ref(),
            patient,
            stated,
        )))
    }

    /// Returns what a message of `record` still gives after newer ones, and makes
    /// `carried` the identifiers the record then holds: its own when a newer
    /// message stated them, and else the message's with those newer merges gave.
    /// `lost` takes the given ones it does not keep.
    async fn listed(
        &self,
        transaction: &mut PgConnection,
        record: RecordId,
        stated: Stated,
        domains: &[record::Domain],
        (carried, lost): (&mut Vec<Carried>, &mut Vec<Declined>),
    ) -> Result<Stated, FeedError> {
        let stated = stated.take(&write::history(&mut *transaction, record).await?);
        let keys = self.store.sealer();
        let (_, held, _) = current(&mut *transaction, keys, record, domains).await?;
        if stated.parts.has(Part::Identifiers) {
            *lost = gained::keep(carried, held, stated.at, domains);
        } else {
            *carried = held;
        }
        write::advisory(&mut *transaction, authoritative_keys(carried)).await?;
        Ok(stated)
    }

    /// Keeps the identifiers `message` states whose period begins later beside the
    /// record of `me`, unless `completed` says that a newer message stated the
    /// identifiers.
    async fn keep_ahead(
        &self,
        transaction: &mut PgConnection,
        me: &link::Me<'_>,
        (message, completed): (&Patient, Option<&Completed>),
        (domains, context): (&[record::Domain], &Context),
    ) -> Result<(), FeedError> {
        if completed.is_some_and(|made| !made.stated.parts.has(Part::Identifiers)) {
            return Ok(());
        }
        let keys = self.store.sealer();
        let later = (Valid::Later, context.zone);
        let ahead = write::carried(message, domains, keys, later)?;
        Ok(ahead::keep(transaction, keys, (me.record, me.version), &ahead).await?)
    }

    /// Locks the record a message is a revision of as `locked` does, none when it begins
    /// one: the store holds none, or the one it holds passes its identifier on.
    async fn held(
        &self,
        transaction: &mut PgConnection,
        (revising, patient, periods): (&Revising<'_>, &Patient, Option<&Periods>),
        identity: &attempt::Identity,
        under: Option<&str>,
    ) -> Result<Target, FeedError> {
        let (locked, head) = self
            .locked(&mut *transaction, revising, identity, under)
            .await?;
        if let Some(subsumed) = locked.filter(|locked| !locked.active) {
            let merge = undone::standing(&mut *transaction, subsumed.id).await?;
            return Err(FeedError::Subsumed(merge));
        }
        let now = jiff::Timestamp::now();
        let elsewhen = periods.is_some_and(Periods::elsewhen);
        let unsure = |locked: &Locked| locked.unsure(now) || (!locked.removed && elsewhen);
        let Some(present) = locked.filter(unsure) else {
            let numbered = identity.domain.kind == DomainKind::Authoritative;
            return Ok(Target {
                locked: locked.map(|locked| if numbered { locked.asked() } else { locked }),
                head,
                from: None,
            });
        };
        // Boxed, so the other messages do not carry its size.
        let of = (&identity.domain, &identity.own);
        Box::pin(self.whose(transaction, (present, head), of, (patient, periods))).await
    }

    /// Writes the end `ending` the message states of the identifier `locked` is fed
    /// under, unless `completed` says that a newer message stated the identifiers.
    async fn end_own(
        &self,
        transaction: &mut PgConnection,
        locked: &Locked,
        completed: Option<&Completed>,
        ending: Option<&Ending>,
    ) -> Result<(), FeedError> {
        let newer = completed.is_some_and(|made| !made.stated.parts.has(Part::Identifiers));
        if !newer && (ending.is_some() || locked.ending.is_some()) {
            write::end_own(transaction, locked.id, ending).await?;
        }
        Ok(())
    }

    /// Writes the revision `revising` with `patient` in `transaction`, which
    /// holds the locks of the identity `foreseen` when one is given.
    pub(super) async fn revise_in(
        &self,
        transaction: &mut PgConnection,
        revising: &Revising<'_>,
        patient: &Patient,
        context: &Context,
        foreseen: Option<(Arc<Domains>, attempt::Identity)>,
    ) -> Result<Applied, FeedError> {
        if revising.stated.is_none() && unread_gender(patient) {
            return Err(FeedError::Gender);
        }
        let opened = foreseen.is_some();
        let (domains, mut identity) = match foreseen {
            Some(foreseen) => foreseen,
            None => {
                attempt::identified(
                    &mut *transaction,
                    &self.store,
                    (revising.system, revising.value),
                    (patient, context.zone),
                )
                .await?
            }
        };
        let under = opened.then_some(domains.fingerprint.as_str());
        let periods = own_periods(&identity, patient, context);
        let fed = (revising, patient, periods.as_deref());
        let Target { locked, head, from } =
            self.held(&mut *transaction, fed, &identity, under).await?;
        let ending = periods.as_ref().and_then(|all| all.longest.as_ref());
        let (mut lost, confidentiality) = (Vec::new(), label::stated(patient));
        let completed = self
            .completed(
                &mut *transaction,
                (locked, head),
                (revising, patient),
                &domains.list,
                (&mut identity.carried, &mut lost),
            )
            .await?;
        let message = patient;
        let patient = completed.as_ref().map_or(patient, |made| &made.patient);
        let attempt::Identity {
            domain,
            value,
            carried,
            own,
        } = identity;
        let domain = &domain;
        let fed = Fed::new(patient, &carried, locked)?.stating(completed.as_ref(), revising.stated);
        let locked = match locked {
            Some(locked) => locked,
            None => write::insert(&mut *transaction, &self.store, domain, &value, &fed).await?,
        };
        unmerged(&mut *transaction, revising, &locked).await?;
        let mut me = me(
            locked.id,
            following(&locked)?,
            &fed.subject,
            &carried,
            (&domains.local, &domains.numbers),
            domain.kind == DomainKind::Master,
        );
        me.own = valid_own(domain, own, ending);
        me.identity = revising.master.map(|master| master.identity);
        me.current = link::Current::Read(locked.person);
        if locked.reissued() {
            me.holders = Box::pin(passed::holders(&mut *transaction, locked.id)).await?;
        }
        let binds = Binds::of(self, &me, locked.person);
        let written = self
            .write_version(
                &mut *transaction,
                (&locked, &fed),
                Some("feed"),
                binds.as_ref(),
                context,
            )
            .await?;
        label::state(&mut *transaction, locked.id, confidentiality).await?;
        let states = (message, completed.as_ref());
        self.end_own(&mut *transaction, &locked, states.1, ending)
            .await?;
        self.keep_ahead(&mut *transaction, &me, states, (&domains.list, context))
            .await?;
        if written.partial && !locked.removed {
            // Boxed, so the other messages do not carry its size.
            let dropped = gained::dropped(&mut *transaction, &locked, &carried, &domains.list);
            lost = Box::pin(dropped).await?;
        }
        let read = candidates::others(written.rows, &me)?;
        me.unchanged = written.unchanged;
        let mut linked =
            link::cross_reference(&mut *transaction, self, &me, Some(read), context).await?;
        if let Some(from) = from {
            // Boxed, so the other messages do not carry its size.
            let passed = passed::on(&mut *transaction, self, &me, from, (&mut linked, context));
            Box::pin(passed).await?;
        }
        let created = revising.master.is_some_and(|master| !master.known) && locked.created;
        let changes = announced(linked.person, (&linked.merged, linked.left), created);
        announce::announce(&mut *transaction, &self.store, &changes).await?;
        Ok(Applied {
            declined: lost,
            passed_on: from.is_some(),
            changed: written.changed,
            ..applied(&locked, linked, domains)
        })
    }
}

/// Holds that the master identity `revising` names, whose record is `locked`, was not
/// merged into another.
async fn unmerged(
    transaction: &mut PgConnection,
    revising: &Revising<'_>,
    locked: &Locked,
) -> Result<(), FeedError> {
    if let Some(master) = revising.master
        && master::merged(&mut *transaction, master.identity).await?
    {
        let merge = undone::standing(&mut *transaction, locked.id).await?;
        return Err(FeedError::Subsumed(merge));
    }
    Ok(())
}

/// Returns the version that follows the head of `locked`.
fn following(locked: &Locked) -> Result<i32, StoreError> {
    locked
        .head
        .checked_add(1)
        .ok_or(StoreError::VersionOverflow)
}

/// Returns the key of the identifier `own` of `domain` a record is fed under, `None` when
/// `ending` says that it is over: it is no number of the patient any more.
fn valid_own(
    domain: &record::Domain,
    own: [u8; 32],
    ending: Option<&Ending>,
) -> Option<IdentifierKey> {
    let now = jiff::Timestamp::now();
    let over = ending.and_then(|ending| ending.over_from);
    over.is_none_or(|over| over > now)
        .then(|| IdentifierKey::new(domain.id.uuid(), own))
}

/// Returns the periods `patient` states of the identifier of `identity` it is fed under,
/// none in a domain that is not `authoritative`, whose numbers are the keys of a system's
/// own records.
fn own_periods(
    identity: &attempt::Identity,
    patient: &Patient,
    context: &Context,
) -> Option<Box<Periods>> {
    let domain = &identity.domain;
    if domain.kind != DomainKind::Authoritative {
        return None;
    }
    let zone = domain.zone(context.zone);
    let now = jiff::Timestamp::now();
    let stated = patient.identifier.iter().filter(|identifier| {
        let system = identifier.system.as_ref().and_then(|s| s.value.as_deref());
        let value = identifier.value.as_ref().and_then(|v| v.value.as_deref());
        system == Some(domain.system.as_str())
            && value
                .and_then(|value| Rule::of(&domain.system).normalise(value).ok())
                .is_some_and(|value| value.expose() == identity.value.expose())
    });
    Periods::of(
        stated.map(|identifier| Ending::of(identifier, now, zone.as_ref())),
        now,
    )
}

/// Whether `patient` states a gender this server does not read.
fn unread_gender(patient: &Patient) -> bool {
    let sent = patient
        .gender
        .as_ref()
        .is_some_and(|code| code.value.is_some());
    sent && !Part::Gender.read_in(patient)
}

/// Returns what the revision of `locked` did, which `linked` it, its
/// identifiers read under `domains`.
fn applied(locked: &Locked, linked: link::Linked, domains: Arc<Domains>) -> Applied {
    Applied {
        action: if locked.created {
            Action::Create
        } else {
            Action::Update
        },
        record: locked.id,
        person: linked.person,
        merged: linked.merged,
        candidates: linked.candidates,
        scored: linked.scored,
        domains: Some(domains),
        declined: Vec::new(),
        passed_on: false,
        changed: Changed::default(),
    }
}
