// SPDX-FileCopyrightText: Cadasto B.V.
// SPDX-License-Identifier: BUSL-1.1

//! The revision of one record inside the feed transaction: the record locked
//! or inserted, a message that states only what changed completed from the
//! record's current version, and the version written and cross-referenced
//! (`docs/architecture.md` §4.3). No specification governs the steps: our own
//! design.

use std::collections::BTreeSet;
use std::sync::Arc;

use fhir_types::r4::patient::Patient;
use sqlx::PgConnection;

use crate::config::section::domain::DomainKind;
use crate::feed::ahead;
use crate::feed::attempt::{self, Revising, announced, authoritative_keys, current, me};
use crate::feed::change::{self, Completed, Part, Stated};
use crate::feed::ended;
use crate::feed::gained::{self, Declined};
use crate::feed::link::candidates::{self, Binds};
use crate::feed::write::{self, Carried, Locked, Valid};
use crate::feed::{
    Action, Applied, Context, Fed, FeedError, Feeder, announce, link, master, undone,
};
use crate::matching::conflict;
use crate::matching::subject::{IdentifierKey, Subject};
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

    /// Locks the record a message is a revision of as `locked` does, `None` when
    /// it begins one: the store holds none, or the one it holds passes its identifier on.
    async fn held(
        &self,
        transaction: &mut PgConnection,
        (revising, patient, ending): (&Revising<'_>, &Patient, Option<&Ending>),
        identity: &attempt::Identity,
        under: Option<&str>,
    ) -> Result<(Option<Locked>, Option<write::Head>), FeedError> {
        let (locked, head) = self
            .locked(&mut *transaction, revising, identity, under)
            .await?;
        if let Some(subsumed) = locked.filter(|locked| !locked.active) {
            let merge = undone::standing(&mut *transaction, subsumed.id).await?;
            return Err(FeedError::Subsumed(merge));
        }
        let now = jiff::Timestamp::now();
        let may_be_over = |locked: &Locked| {
            let from = locked.ending.filter(|_from| !locked.removed);
            from.is_some_and(|from| from <= now.as_microsecond())
        };
        let Some(former) = locked.filter(may_be_over) else {
            return Ok((locked, head));
        };
        if ending.is_some_and(|ending| ending.may_be_over(now)) {
            return Ok((locked, head));
        }
        // Boxed, so the other messages do not carry its size.
        let found = (&former, head.as_ref());
        if Box::pin(self.passes_on(transaction, found, (revising, patient))).await? {
            return Ok((None, None));
        }
        Ok((locked, head))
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

    /// Lets `locked`, whose identifier may be over, pass it on when the message is of
    /// another patient, and returns whether it did (#1374).
    ///
    /// The message is of its former holder
    /// when it says so by an end of its own, when its event was before that end, or when
    /// the two agree on what the matching asks before a shared number joins two records
    /// ([`conflict::may_link_alone`]). Too little to tell is another patient: a patient who
    /// is there twice can be joined, and one written over is lost. No specification
    /// governs this: our own design.
    async fn passes_on(
        &self,
        transaction: &mut PgConnection,
        (locked, head): (&Locked, Option<&write::Head>),
        (revising, patient): (&Revising<'_>, &Patient),
    ) -> Result<bool, FeedError> {
        let event = revising.stated.and_then(|stated| stated.at);
        let from = locked.ending.unwrap_or(i64::MIN);
        if event.is_some_and(|at| at.as_microsecond() < from) {
            return Ok(false);
        }
        let read;
        let head = if let Some(head) = head {
            head
        } else {
            read = write::head(&mut *transaction, locked)
                .await?
                .ok_or(FeedError::Contention)?;
            &read
        };
        let before = demographics::patient(&head.demographics)?;
        let former = Subject::from_patient(&before, BTreeSet::new());
        let fed = match revising.stated {
            Some(stated) => {
                let made = change::complete(before, head.stated.as_ref(), patient, stated);
                Subject::from_patient(&made.patient, BTreeSet::new())
            }
            None => Subject::from_patient(patient, BTreeSet::new()),
        };
        if conflict::may_link_alone(&former, &fed) {
            return Ok(false);
        }
        ended::pass_on(&mut *transaction, &self.store, locked.id).await?;
        Ok(true)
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
        let keys = self.store.sealer();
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
        let ending = own_ending(&identity, patient, context);
        let fed = (revising, patient, ending.as_ref());
        let (locked, head) = self.held(&mut *transaction, fed, &identity, under).await?;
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
        let fed = Fed::new(patient, &carried)?.stating(completed.as_ref(), revising.stated);
        let locked = match locked {
            Some(locked) => locked,
            None => write::insert(&mut *transaction, keys, &domain, &value, &fed).await?,
        };
        if let Some(master) = revising.master
            && master::merged(&mut *transaction, master.identity).await?
        {
            let merge = undone::standing(&mut *transaction, locked.id).await?;
            return Err(FeedError::Subsumed(merge));
        }
        let mut me = me(
            locked.id,
            following(&locked)?,
            &fed.subject,
            &carried,
            (&domains.local, &domains.numbers),
            domain.kind == DomainKind::Master,
        );
        me.own = valid_own(&domain, own, ending.as_ref());
        me.identity = revising.master.map(|master| master.identity);
        me.current = link::Current::Read(locked.person);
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
        self.end_own(
            &mut *transaction,
            &locked,
            completed.as_ref(),
            ending.as_ref(),
        )
        .await?;
        let states = (message, completed.as_ref());
        self.keep_ahead(&mut *transaction, &me, states, (&domains.list, context))
            .await?;
        if written.partial && !locked.removed {
            // Boxed, so the other messages do not carry its size.
            let dropped = gained::dropped(&mut *transaction, &locked, &carried, &domains.list);
            lost = Box::pin(dropped).await?;
        }
        let read = candidates::others(&written.rows, &me)?;
        me.unchanged = written.unchanged;
        let linked =
            link::cross_reference(&mut *transaction, self, &me, Some(read), context).await?;
        let created = revising.master.is_some_and(|master| !master.known) && locked.created;
        let changes = announced(linked.person, &linked.merged, created);
        announce::announce(&mut *transaction, &self.store, &changes).await?;
        Ok(Applied {
            declined: lost,
            ..applied(&locked, linked, domains)
        })
    }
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

/// Returns the end `patient` states of the identifier of `identity` it is fed under,
/// `None` in a domain that is not `authoritative`, whose numbers are the keys of a
/// system's own records.
fn own_ending(
    identity: &attempt::Identity,
    patient: &Patient,
    context: &Context,
) -> Option<Ending> {
    let domain = &identity.domain;
    if domain.kind != DomainKind::Authoritative {
        return None;
    }
    let zone = domain.zone(context.zone);
    let now = jiff::Timestamp::now();
    let stated = patient.identifier.iter().find(|identifier| {
        let system = identifier.system.as_ref().and_then(|s| s.value.as_deref());
        let value = identifier.value.as_ref().and_then(|v| v.value.as_deref());
        system == Some(domain.system.as_str())
            && value
                .and_then(|value| Rule::of(&domain.system).normalise(value).ok())
                .is_some_and(|value| value.expose() == identity.value.expose())
    })?;
    Ending::of(stated, now, zone.as_ref())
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
    }
}
