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
use crate::feed::attempt::{self, Revising, Said, announced, authoritative_keys, current, me};
use crate::feed::change::{self, Completed, Part, Stated};
use crate::feed::{ahead, ended, still_dead, waiting};

use crate::feed::gained::{self, Declined};
use crate::feed::link::candidates::{self, Binds};
use crate::feed::link::{passed, withdrawn};
use crate::feed::order::Standing;
use crate::feed::unclear::Holder;
use crate::feed::waiting::death::Heard;
use crate::feed::waiting::person;
use crate::feed::waiting::reports::reported;
use crate::feed::whose::Target;
use crate::feed::whose::periods::Periods;
use crate::feed::write::{self, Carried, Locked, Valid};
use crate::feed::{
    Action, Applied, Context, Fed, FeedError, Feeder, announce, link, master, undone,
};
use crate::matching::features::Changed;
use crate::matching::subject::{IdentifierKey, Subject};
use crate::store::StoreError;
use crate::store::demographics;
use crate::store::identifier::{Ending, Rule};
use crate::store::label;
use crate::store::record::{self, DomainId, Domains, RecordId};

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

    /// Writes the periods `stated` of the identifier `own` the locked record is fed under, and
    /// keeps `later`, the identifiers of its message whose period begins later, beside its `version`: that one
    /// alone when a later message stated the others `since`.
    async fn dated(
        &self,
        transaction: &mut PgConnection,
        (locked, version, own): (&Locked, i32, (DomainId, [u8; 32])),
        (revising, stated, since): (&Revising<'_>, &Standing, bool),
        mut later: Vec<(Carried, bool)>,
    ) -> Result<(), FeedError> {
        stated.file(&mut *transaction, locked.id, revising).await?;
        stated.stay(&mut *transaction, (locked, version)).await?;
        if since && !stated.later() {
            return Ok(());
        }
        if since {
            later.retain(|(one, _alone)| own == (one.domain, one.hmac));
        }
        if !stated.leads() {
            for (one, alone) in &mut later {
                *alone &= own != (one.domain, one.hmac);
            }
        }
        let keys = self.store.sealer();
        let ahead = (later.as_slice(), |one: &Carried| stated.doubt(own, one));
        Ok(ahead::keep(transaction, keys, (locked.id, version), ahead).await?)
    }

    /// Returns the identifiers of `message` whose period begins later, each with whether it states
    /// it alone: none of the same one is among those valid now, which `identity` carries.
    fn later(
        &self,
        message: &Patient,
        domains: &Domains,
        identity: &attempt::Identity,
        context: &Context,
    ) -> Result<Vec<(Carried, bool)>, FeedError> {
        let valid = (Valid::Later, context.zone);
        let later = write::carried(message, &domains.list, self.store.sealer(), valid)?;
        let now = |one: &Carried| identity.carried.iter().any(|other| one.is(other));
        Ok(later
            .into_iter()
            .map(|one| {
                let alone = !now(&one);
                (one, alone)
            })
            .collect())
    }

    /// Puts each identifier that `later` states alone and the record `locked` carries back into
    /// those `identity` carries, with the last day held: it is the patient's until then, as the one
    /// the record is fed under is (#1513). One the `message` does not list at all stays out, and so
    /// does one it lists with a period that is over as well.
    async fn until(
        &self,
        transaction: &mut PgConnection,
        locked: Option<Locked>,
        (later, domains): (&[(Carried, bool)], &[record::Domain]),
        (identity, message, context): (&mut attempt::Identity, &Patient, &Context),
    ) -> Result<(), FeedError> {
        let own = (identity.domain.id, identity.own);
        let alone = |one: &Carried| {
            let named = later.iter().any(|(other, alone)| *alone && one.is(other));
            named && own != (one.domain, one.hmac)
        };
        let Some(record) = locked.filter(|one| !one.removed) else {
            return Ok(());
        };
        if !later.iter().any(|(one, _alone)| alone(one)) {
            return Ok(());
        }
        let now = jiff::Timestamp::now();
        let keys = self.store.sealer();
        let over = write::carried(message, domains, keys, (Valid::Over, context.zone))?;
        // Boxed, so the other messages do not carry its size.
        let (_, held, _) = Box::pin(current(&mut *transaction, keys, record.id, domains)).await?;
        for one in held {
            let listed = identity.carried.iter().chain(&over);
            let there = listed.into_iter().any(|other| one.is(other));
            if alone(&one) && !there && one.over_from() > now {
                // Its Source lists it, so it is none a merge gave.
                identity.carried.push(Carried { given: None, ..one });
            }
        }
        write::advisory(&mut *transaction, authoritative_keys(&identity.carried)).await?;
        Ok(())
    }

    /// Cross-references the record of `me` with the others `read`, and lets its identifier pass
    /// on from the record `from` when it was that one's. Returns whether the patient of `from`
    /// is told of ([`passed::on`]).
    async fn linked(
        &self,
        transaction: &mut PgConnection,
        me: &link::Me<'_>,
        (read, from): (candidates::Read, Option<RecordId>),
        context: &Context,
    ) -> Result<(link::Linked, bool), FeedError> {
        let mut linked =
            link::cross_reference(&mut *transaction, self, me, Some(read), context).await?;
        if me.renumbered {
            // Boxed, so the other messages do not carry its size.
            Box::pin(withdrawn::unshared(&mut *transaction, me, context)).await?;
        }
        let Some(from) = from else {
            return Ok((linked, false));
        };
        // Boxed, so the other messages do not carry its size.
        let passed = passed::on(transaction, self, me, from, (&mut linked, context));
        let passed_on = Box::pin(passed).await?;
        Ok((linked, passed_on))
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
        if let Said::After(from, since) = revising.said {
            let Some(present) = locked.filter(|one| one.id == from && !one.removed) else {
                return Err(FeedError::Contention);
            };
            ended::pass_on(&mut *transaction, &self.store, present.id, Some(since)).await?;
            return Ok(Target::next(present.id));
        }
        // A steward said that both are one patient, so nothing is asked, unless the number had
        // another patient since. Whose such a number is, is a question of its own.
        let settled = |one: &Locked| {
            let said = match revising.said {
                Said::Of(record) => record == one.id && !one.reissued(),
                Said::Has(record) => record == one.id,
                Said::Nothing | Said::After(..) => false,
            };
            said && !one.removed
        };
        if let Some(said) = locked.filter(settled) {
            return Ok(Target {
                locked: Some(said.asked(Holder::Settled)),
                head,
                ..Target::default()
            });
        }
        let now = jiff::Timestamp::now();
        let elsewhen = periods.is_some_and(Periods::elsewhen);
        let numbered = identity.domain.kind == DomainKind::Authoritative;
        let holder = match identity.domain.kind {
            DomainKind::Authoritative => Holder::Asked,
            // A master identity of another manager can come to state another of its records.
            _ if revising.master.is_some() => Holder::Settled,
            _ => Holder::Local,
        };
        let unsure = |locked: &Locked| {
            let past = locked.removed || locked.returned();
            locked.unsure(now) || if past { numbered } else { elsewhen }
        };
        let restarted = match (periods, locked.filter(|one| !unsure(one))) {
            (Some(periods), Some(one)) if !one.removed && one.ending.is_some() => {
                ended::own_period(&mut *transaction, one.id)
                    .await?
                    .is_some_and(|held| periods.restart(&held))
            }
            _ => false,
        };
        let Some(present) = locked.filter(|locked| restarted || unsure(locked)) else {
            return Ok(Target {
                locked: locked.map(|locked| locked.asked(holder)),
                head,
                ..Target::default()
            });
        };
        // Boxed, so the other messages do not carry its size.
        let of = (&identity.domain, &identity.own);
        let message = (patient, periods, revising.stated);
        Box::pin(self.whose(transaction, (present, head), of, message)).await
    }

    /// Returns the record a message of `revising` with `patient` is written on, as [`Self::held`]
    /// does, how its periods stand to the one held of that record, and the message as it is
    /// applied there. A message that waits
    /// with a question that stands on the record is refused here ([`waiting::ask`]).
    async fn standing<'m>(
        &self,
        transaction: &mut PgConnection,
        (revising, patient, context): (&Revising<'m>, &'m Patient, &Context),
        (domains, identity): (&Arc<Domains>, &attempt::Identity),
        under: Option<&str>,
    ) -> Result<(Target, Standing, Heard<'m>), FeedError> {
        let periods = own_periods(identity, patient, context);
        let fed = (revising, patient, periods.as_deref());
        let mut target = self.held(&mut *transaction, fed, identity, under).await?;
        if let (Some(record), Some(death)) = (target.locked, target.known) {
            let (said, under) = ((patient, periods.as_deref()), (domains, identity));
            // Boxed, so the other messages do not carry its size.
            let known = self.known(&mut *transaction, (&record, death), said, under, context);
            let told = Box::pin(known).await?;
            if !record.removed {
                target.told = Some(Box::new(told));
            } else if told.says_more() {
                ended::pass_on(&mut *transaction, &self.store, record.id, None).await?;
                target = Target::next(record.id);
            }
        }
        let asked = |one: &Locked| one.question.stands() && one.holder == Holder::Local;
        if let Some(asked) = target.locked.filter(asked) {
            // Boxed, so the other messages do not carry its size.
            Box::pin(waiting::ask(&mut *transaction, self, &asked, patient)).await?;
        }
        let held = (target.locked.map(|record| record.id), periods);
        let stated = Standing::read(&mut *transaction, held, (revising, identity)).await?;
        let message = (revising, patient, identity.domain.kind);
        let said = self.heard(transaction, target.locked, message).await?;
        Ok((target, stated, said))
    }

    /// Returns the message `patient` of `revising` under a number of a domain of `kind` as it is
    /// applied on `locked`, with a death it does not state.
    async fn heard<'m>(
        &self,
        transaction: &mut PgConnection,
        locked: Option<Locked>,
        (revising, patient, kind): (&Revising<'m>, &'m Patient, DomainKind),
    ) -> Result<Heard<'m>, FeedError> {
        let mut said = Heard::new(*revising, patient, kind);
        let keeps = |one: &Locked| one.question.keeps() && !one.removed && !revising.said.held();
        if let Some(record) = locked.filter(keeps) {
            // Boxed, so the other messages do not carry its size.
            return Box::pin(said.on(transaction, self, &record)).await;
        }
        if let Some(record) = locked.filter(|one| still_dead::can_end(one, revising)) {
            // Boxed, so the other messages do not carry its size.
            let dead = Box::pin(self.still_dead(transaction, &record, (revising, patient)));
            if let Some(dead) = dead.await? {
                said.keep_dead(dead);
            }
        }
        Ok(said)
    }

    /// Returns the domains and the identity the message of `revising` with `patient` is fed under.
    async fn identified(
        &self,
        transaction: &mut PgConnection,
        revising: &Revising<'_>,
        patient: &Patient,
        context: &Context,
    ) -> Result<(Arc<Domains>, attempt::Identity), FeedError> {
        let named = (revising.system, revising.value);
        attempt::identified(transaction, &self.store, named, (patient, context.zone)).await
    }

    /// Writes the revision `revising` with the patient `message` in `transaction`, which
    /// holds the locks of the identity `foreseen` when one is given.
    pub(super) async fn revise_in(
        &self,
        transaction: &mut PgConnection,
        revising: &Revising<'_>,
        message: &Patient,
        context: &Context,
        foreseen: Option<&mut (Arc<Domains>, attempt::Identity)>,
    ) -> Result<Applied, FeedError> {
        gender_read(revising, message)?;
        let opened = foreseen.is_some();
        let mut read;
        let (domains, identity) = if let Some(foreseen) = foreseen {
            foreseen
        } else {
            read = self
                .identified(&mut *transaction, revising, message, context)
                .await?;
            &mut read
        };
        let under = opened.then_some(domains.fingerprint.as_str());
        let sent = (revising, message, context);
        let standing = self.standing(&mut *transaction, sent, (&*domains, &*identity), under);
        let (mut target, mut stated, said) = standing.await?;
        if let Some(told) = target.told.take() {
            return Ok(*told);
        }
        let (locked, head, from) = (target.locked, target.head, target.from);
        let (revising, message) = (&said.revising, said.patient());
        let later = self.later(message, domains, identity, context)?;
        let mut over = stands(&mut *transaction, (locked, &stated), identity).await?;
        let (mut lost, died) = (Vec::new(), person::dying(message, identity, domains));
        let completed = self
            .completed(
                &mut *transaction,
                (locked, head),
                (revising, message),
                &domains.list,
                (&mut identity.carried, &mut lost),
            )
            .await?;
        let since = completed.as_ref().is_some_and(listed_since);
        if since && stated.renew(identity) {
            over = stands(&mut *transaction, (locked, &stated), identity).await?;
        } else if !since {
            let fed = (&mut *identity, message, context);
            self.until(&mut *transaction, locked, (&later, &domains.list), fed)
                .await?;
        }
        let patient = completed.as_ref().map_or(message, |made| &made.patient);
        let (domain, value, carried) = (&identity.domain, &identity.value, &identity.carried);
        let fed = Fed::new(patient, carried, locked)?.stating(completed.as_ref(), revising.stated);
        let fed = asking(fed, message, locked, revising);
        let locked = match locked {
            Some(locked) => locked,
            None => write::insert(&mut *transaction, &self.store, domain, value, &fed).await?,
        };
        unmerged(&mut *transaction, revising, &locked).await?;
        let mut me = me(
            locked.id,
            following(&locked)?,
            &fed.subject,
            carried,
            (&domains.local, &domains.numbers),
            domain.kind == DomainKind::Master,
        );
        me.own = valid_own(domain, identity.own, stated.periods.as_deref()).filter(|_own| !over);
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
        let dead = (patient, died, &said);
        answered(&mut *transaction, (&locked, &me), written.changed, dead).await?;
        label::state(&mut *transaction, locked.id, label::stated(message)).await?;
        let mine = (&locked, me.version, (domain.id, identity.own));
        let periods = (revising, &stated, since);
        self.dated(&mut *transaction, mine, periods, later).await?;
        if written.partial && !locked.removed {
            // Boxed, so the other messages do not carry its size.
            let dropped = gained::dropped(&mut *transaction, &locked, carried, &domains.list);
            lost = Box::pin(dropped).await?;
        }
        me = me.after(&written, revising.said.held());
        let read = candidates::others(written.rows, &me)?;
        let (linked, passed_on) = self
            .linked(&mut *transaction, &me, (read, from), context)
            .await?;
        let created = revising.master.is_some_and(|master| !master.known) && locked.created;
        let changes = announced(linked.person, (&linked.merged, linked.left), created);
        announce::announce(&mut *transaction, &self.store, &changes).await?;
        Ok(Applied {
            declined: lost,
            passed_on,
            period: stated.told(since, over),
            changed: written.changed,
            ..applied((&locked, said.still_dead), linked, Arc::clone(domains))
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

/// Whether a newer message than the one `made` is made of stated the identifiers.
fn listed_since(made: &Completed) -> bool {
    !made.stated.parts.has(Part::Identifiers)
}

/// Holds the end sent before of the identifier of `identity`, which `locked` is fed under,
/// against its message, when that states no period of it or one that begins later: one that ends later is carried with that
/// end, and one that is over is carried no more. Returns whether it is over.
///
/// What a message leaves out says nothing of the end, and a repeat of an old message leaves
/// it out as well. No specification governs this: our own design.
async fn stands(
    transaction: &mut PgConnection,
    (locked, stated): (Option<Locked>, &Standing),
    identity: &mut attempt::Identity,
) -> Result<bool, FeedError> {
    stated.keep(identity);
    let (domain, own) = (identity.domain.id, identity.own);
    let is_own = |one: &Carried| one.domain == domain && one.hmac == own;
    if locked.is_some() && stated.ended().is_some() {
        identity.carried.retain(|one| !is_own(one));
        return Ok(true);
    }
    let undated = |record: &Locked| stated.stands() && record.ending.is_some();
    let Some(record) = locked.filter(undated) else {
        return Ok(false);
    };
    // Boxed, so the other messages do not carry its size.
    let Some(end) = Box::pin(ended::held(transaction, record.id)).await? else {
        return Ok(false);
    };
    let over = end
        .over_from
        .is_some_and(|over| over <= jiff::Timestamp::now());
    if over {
        identity.carried.retain(|one| !is_own(one));
    } else if let Some(one) = identity.carried.iter_mut().find(|one| is_own(one)) {
        one.validity = Some(Box::new(end));
    }
    Ok(over)
}

/// Returns `fed` with the patient `message` states itself when the record `locked` is asked
/// and newer messages than that of `revising` stated the name or the birth date of the version.
fn asking<'a>(
    fed: Fed<'a>,
    message: &Patient,
    locked: Option<Locked>,
    revising: &Revising<'_>,
) -> Fed<'a> {
    let has = |stated: Option<Stated>, part| stated.is_some_and(|all| all.parts.has(part));
    let older = |part| has(revising.stated, part) && !has(fed.stated, part);
    let asked = locked.is_some_and(|locked| locked.holder != Holder::Settled);
    if !asked || ![Part::Names, Part::BirthDate].into_iter().any(older) {
        return fed;
    }
    Fed {
        message: Some(Box::new(Subject::from_patient(message, BTreeSet::new()))),
        ..fed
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
/// the longest of `periods` says that it is over: it is no number of the patient any more.
fn valid_own(
    domain: &record::Domain,
    own: [u8; 32],
    periods: Option<&Periods>,
) -> Option<IdentifierKey> {
    let now = jiff::Timestamp::now();
    let ending = periods.and_then(|all| all.longest.as_ref());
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

/// Refuses a message of `revising` that states the whole `patient` and a gender this server does
/// not read.
fn gender_read(revising: &Revising<'_>, patient: &Patient) -> Result<(), FeedError> {
    let sent = patient
        .gender
        .as_ref()
        .is_some_and(|code| code.value.is_some());
    if revising.stated.is_none() && sent && !Part::Gender.read_in(patient) {
        return Err(FeedError::Gender);
    }
    Ok(())
}

/// Refuses a message that has to wait for a steward or is another patient's, as [`told_apart`]
/// and [`Heard::settle`] say.
async fn answered(
    transaction: &mut PgConnection,
    (locked, me): (&Locked, &link::Me<'_>),
    changed: Changed,
    (patient, stated, said): (&Patient, Option<BTreeSet<IdentifierKey>>, &Heard<'_>),
) -> Result<(), FeedError> {
    let dead = (patient, stated);
    told_apart(&mut *transaction, (locked, me), changed, dead).await?;
    let died = reported(patient).is_some();
    said.settle(transaction, locked, died).await
}

/// Refuses a message under a number a system gives itself that `changed` the name or the birth
/// date of the patient `locked` holds, when its national number is another as well
/// ([`person::numbered`]), and in every domain one that makes the `patient` a dead one, with the
/// numbers it `stated` itself, when one of the three is another ([`person::died`]).
async fn told_apart(
    transaction: &mut PgConnection,
    (locked, me): (&Locked, &link::Me<'_>),
    changed: Changed,
    (patient, stated): (&Patient, Option<BTreeSet<IdentifierKey>>),
) -> Result<(), FeedError> {
    if locked.created || locked.removed || locked.holder == Holder::Settled {
        return Ok(());
    }
    if let Some(mine) = stated.filter(|_mine| reported(patient).is_some()) {
        let stated = (&mine, me.numbers);
        // Boxed, so the other messages do not carry its size.
        Box::pin(person::died(
            &mut *transaction,
            locked,
            stated,
            changed.differs,
        ))
        .await?;
    }
    if !changed.differs || locked.holder != Holder::Local {
        return Ok(());
    }
    // Boxed, so the other messages do not carry its size.
    Box::pin(person::numbered(transaction, locked, me)).await
}

/// Returns what the revision of `locked` did, which `linked` it, its
/// identifiers read under `domains`, and whether its patient is `still_dead`.
fn applied(
    (locked, still_dead): (&Locked, bool),
    linked: link::Linked,
    domains: Arc<Domains>,
) -> Applied {
    let action = if locked.created {
        Action::Create
    } else {
        Action::Update
    };
    Applied {
        merged: linked.merged,
        minted: linked.minted,
        candidates: linked.candidates,
        scored: linked.scored,
        domains: Some(domains),
        standing: locked.question.stands() && !locked.removed,
        still_dead,
        ..Applied::of(action, locked.id, linked.person)
    }
}
