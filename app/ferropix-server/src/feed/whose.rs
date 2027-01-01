// SPDX-FileCopyrightText: Cadasto B.V.
// SPDX-License-Identifier: BUSL-1.1

//! Whose record a message means that is fed under an identifier of an `authoritative`
//! domain (#1374).
//!
//! Such an identifier can pass from one patient to another. A message then names a
//! number that two patients had, and nothing in ITI-104 or ITI-8 says which of them it is
//! about. So it is asked, when the identifier may be over, when it had another holder and
//! when the message states a period that is not now. Two records can be joined and
//! one written over is lost: when it cannot be told, no record is written over and the
//! Source is told. No specification governs this: our own design.

use std::collections::BTreeSet;

use fhir_types::r4::patient::Patient;
use jiff::Timestamp;
use sqlx::PgConnection;
use uuid::Uuid;

use crate::feed::unclear::{self, Unclear};
use crate::feed::write::{self, Head, Locked};
use crate::feed::{FeedError, Feeder, attempt, ended, store};
use crate::matching::features::{self, Changed};
use crate::matching::subject::Subject;
use crate::matching::{conflict, placeholder};

use crate::store::identifier::Ending;
use crate::store::record::{self, Domain, RecordId};
use crate::store::{StoreError, demographics};

/// What a message states of the periods of the identifier it is fed under.
#[derive(Debug, Clone, Default)]
pub(super) struct Periods {
    /// The one that lasts longest, `None` when it states none.
    pub longest: Option<Ending>,
    /// When the identifier is the patient's.
    when: When,
    /// Every one that has an end, as it was stated.
    ended: BTreeSet<String>,
}

impl Periods {
    /// Returns the periods `stated`, one for each time the message lists the identifier,
    /// at `now`.
    /// `None` when it states none, as nearly every message does.
    pub(super) fn of(
        stated: impl Iterator<Item = Option<Ending>>,
        now: Timestamp,
    ) -> Option<Box<Self>> {
        let mut periods = Self::default();
        let (mut without, mut valid) = (false, false);
        for ending in stated {
            let Some(ending) = ending else {
                without = true;
                continue;
            };
            if when(&ending, now) == When::Now {
                valid = true;
            }
            if ending.over_from.is_some() && ending.period != "/" {
                periods.ended.insert(ending.period.clone());
            }
            let lasts = |one: &Ending| one.over_from.unwrap_or(Timestamp::MAX);
            if periods
                .longest
                .as_ref()
                .is_none_or(|longest| lasts(longest) < lasts(&ending))
            {
                periods.longest = Some(ending);
            }
        }
        // One without a period lasts longer than one with an end.
        if without {
            periods.longest = periods.longest.filter(|one| one.over_from.is_none());
        }
        periods.when = match &periods.longest {
            _ if valid => When::Now,
            Some(longest) if !without => when(longest, now),
            _ => When::Unsaid,
        };
        let any = periods.longest.is_some() || !periods.ended.is_empty();
        any.then(|| Box::new(periods))
    }

    /// Whether the message states the `period` held of a holder, which has an end, or which
    /// has a start when it is the one that lasts longest.
    fn state(&self, period: &str) -> bool {
        let open = self
            .longest
            .as_ref()
            .is_some_and(|one| one.period == period);
        self.ended.contains(period) || (open && !start(period).is_empty())
    }

    /// Whether the message states the identifier for now from another start than the one of
    /// the `period` held of its patient.
    pub(super) fn restart(&self, period: &str) -> bool {
        let held = start(period);
        let stated = self.longest.as_ref().map_or("", |one| start(&one.period));
        let both = !held.is_empty() && !stated.is_empty();
        self.when == When::Now && both && held != stated && !self.state(period)
    }

    /// Whether the message states the identifier for now by another period than the `period`
    /// held of its patient.
    fn now_beside(&self, period: &str) -> bool {
        let longest = self.longest.as_ref();
        self.when == When::Now && longest.is_none_or(|one| one.period != period)
    }

    /// Whether the message is `at` an earlier moment than the one `stated_at` which stated the
    /// `period` held, and states it from the same first day.
    fn before(&self, at: Option<Timestamp>, (period, stated_at): (&str, Option<i64>)) -> bool {
        let stated = self.longest.as_ref().map_or("", |one| start(&one.period));
        let older = at.zip(stated_at);
        !stated.is_empty()
            && stated == start(period)
            && older.is_some_and(|(at, held)| at.as_microsecond() < held)
    }

    /// Whether the message states the identifier for another time than now.
    pub(super) const fn elsewhen(&self) -> bool {
        matches!(self.when, When::Before | When::Later)
    }
}

/// Returns the start of the stored `period`, empty when it has none.
pub(super) fn start(period: &str) -> &str {
    period.split_once('/').map_or("", |(start, _end)| start)
}

/// Returns when the period `stated` is, at `now`.
fn when(stated: &Ending, now: Timestamp) -> When {
    if stated.begins_from.is_some_and(|begins| begins > now) {
        When::Later
    } else if stated.over_from.is_some_and(|over| over <= now) {
        When::Before
    } else {
        When::Now
    }
}

/// When the identifier is the patient's, as the message states it.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
enum When {
    /// It states no period.
    #[default]
    Unsaid,
    /// Its period is over.
    Before,
    /// Its period is now.
    Now,
    /// Its period has not begun.
    Later,
}

/// What the period that is held of a holder says of the message.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Held {
    /// Nothing: the message does not state it.
    Unstated,
    /// The message states it, and another patient could have it too.
    Shared,
    /// The message states it, and is of the holder unless it agrees better with another.
    Proof,
}

/// What the message has in common with a holder of the identifier.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Holder {
    /// What the period that is held of them says.
    period: Held,
    /// Whether they agree on what a shared number asks before it joins two records
    /// ([`conflict::may_link_alone`]).
    agrees: bool,
}

/// Returns what `fed`, which states `periods`, has in common with the holder of `demographics`
/// and the period held of them, which `proves` whose the message is when it is stated.
fn common(
    fed: &Subject,
    periods: Option<&Periods>,
    (demographics, period): (&str, Option<&str>),
    proves: bool,
) -> Result<Holder, FeedError> {
    let theirs = demographics::patient(demographics)?;
    let theirs = Subject::from_patient(&theirs, BTreeSet::new());
    let stated = periods
        .zip(period)
        .is_some_and(|(all, held)| all.state(held));
    Ok(Holder {
        period: if !stated {
            Held::Unstated
        } else if proves {
            Held::Proof
        } else {
            Held::Shared
        },
        agrees: conflict::may_link_alone(&theirs, fed),
    })
}

/// Whose record a message means.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Whose {
    /// That of the present holder.
    Present,
    /// That of the former holder at this place.
    Former(usize),
    /// That of a patient who has none yet.
    New,
    /// That of a former holder, who states the identifier for now while another patient has it.
    Returned,
    /// It cannot be told.
    Unclear,
}

/// Returns whose record a message means that states the identifier for `when`, by what
/// it has in common with the `present` holder and with the `former` ones. `over` says
/// that the identifier of the present holder may be over.
///
/// A period is no proof of a patient, since one insurer gives all its patients the same
/// one: the holder it points to stands only while no other holder agrees better. The last
/// day alone of a former holder says nothing of a message that agrees with neither (#1435).
fn whose(when: When, (present, over): (Holder, bool), former: &[Holder]) -> Whose {
    let agrees = former.iter().any(|holder| holder.agrees);
    let has_period = |one: &Holder| one.period != Held::Unstated;
    let mut stated = former.iter().enumerate().filter(|(_, one)| has_period(one));
    let stated = match (stated.next(), stated.next()) {
        (Some(one), None) => Some(one),
        (Some(_), Some(_)) => return Whose::Unclear,
        (None, _) => None,
    };
    let (whose, holder) = match (stated, when) {
        (Some(_), _) if present.period == Held::Proof => return Whose::Unclear,
        // Two holders with one last day: it is of the one who alone agrees.
        (Some((_, one)), _) if has_period(&present) && one.agrees == present.agrees => {
            return Whose::Unclear;
        }
        (Some(_), _) if has_period(&present) && present.agrees => (Whose::Present, present),
        (Some((_, one)), _) if one.period == Held::Shared && !one.agrees && !present.agrees => {
            return Whose::Unclear;
        }
        _ if present.period == Held::Proof => (Whose::Present, present),
        (Some((place, one)), When::Before) => (Whose::Former(place), *one),
        _ if present.agrees => (Whose::Present, present),
        (_, When::Now) if over => return Whose::New,
        (None, When::Unsaid | When::Before) if over && !agrees => return Whose::New,
        (None, When::Now) if agrees => return Whose::Returned,
        _ => return Whose::Unclear,
    };
    match when {
        _ if holder.agrees || !(present.agrees || agrees) => whose,
        When::Now => Whose::Returned,
        _ => Whose::Unclear,
    }
}

/// Returns why it cannot be told whose record a message means that states the identifier for
/// `when`, by whether that is `renewed`, with another first day than the one held, and by
/// whether it had another holder or was removed before.
const fn unclear((when, renewed): (When, bool), past: bool) -> Unclear {
    match when {
        When::Later => Unclear::Early,
        When::Now if renewed || !past => Unclear::Renewed,
        When::Unsaid | When::Before | When::Now => Unclear::Whose,
    }
}

/// Returns what the Source of an earlier message about a former holder is told, which states
/// the identifier for `when`.
const fn late(when: When) -> Unclear {
    match when {
        When::Now => Unclear::Returned,
        When::Unsaid | When::Before | When::Later => Unclear::Whose,
    }
}

/// The record a message is written on, with its head when the message states only what
/// changed, and the record that passed the identifier on to a new one.
#[derive(Default)]
pub(super) struct Target {
    /// The record, `None` when the message begins one.
    pub locked: Option<Locked>,
    /// Its head.
    pub head: Option<Head>,
    /// The record whose identifier the new one has.
    pub from: Option<RecordId>,
}

impl Target {
    /// Returns that of a message that begins a record, to which `from` passed its identifier.
    fn next(from: RecordId) -> Self {
        Self {
            from: Some(from),
            ..Self::default()
        }
    }
}

/// What is held of the present holder: the period, whether it may be over, the demographics
/// and when the message was that stated the period, in microseconds.
type PresentRow = (Option<String>, bool, String, Option<i64>);

/// A former holder.
#[derive(sqlx::FromRow)]
struct Former {
    /// The record.
    id: Uuid,
    /// Its head version.
    head: i32,
    /// Its person.
    person: Option<Uuid>,
    /// When it began, as [`record::began`] reads it.
    began: i64,
    /// The period held of it, `None` for a record that was removed.
    period: Option<String>,
    /// Its demographics.
    demographics: String,
}

/// Whether the `period` held of the present holder says who a message means that states it among
/// `periods`, beside the `former` ones. `past` says that the identifier had another holder or was
/// removed once.
///
/// A period that begins as a former holder's does can be the one theirs was at first. A whole
/// insurer can state one last day, so without a first day it is a proof only where nobody else
/// had the identifier and no other period of now stands beside it: a next holder does not get
/// one with a last day that is over, and the card of the patient is sent on after its end.
fn proves(period: &str, periods: &Periods, past: bool, former: &[Former]) -> bool {
    if start(period).is_empty() {
        !past && !periods.now_beside(period)
    } else {
        !former.iter().any(|one| begin_alike(period, one))
    }
}

/// Whether `period` begins as the one held of `former` does.
fn begin_alike(period: &str, former: &Former) -> bool {
    let held = former.period.as_deref().map(start);
    held.is_some_and(|held| !held.is_empty() && held == start(period))
}

impl Feeder {
    /// Returns the record `patient` is a version of, of those that have or had the
    /// identifier the locked record `present` is fed under in `domain`, for which it
    /// states `periods`. The present holder's `head` is given when the message states only
    /// what changed. A record that was removed is of the patient who agrees with it, and
    /// passes the identifier on to any other.
    ///
    /// # Errors
    /// [`FeedError::HolderUnclear`] when it cannot be told.
    pub(super) async fn whose(
        &self,
        transaction: &mut PgConnection,
        (present, head): (Locked, Option<Head>),
        (domain, own): (&Domain, &[u8; 32]),
        (patient, periods, at): (&Patient, Option<&Periods>, Option<Timestamp>),
    ) -> Result<Target, FeedError> {
        let fed = Subject::from_patient(patient, BTreeSet::new());
        let (period, over, text, stated_at): PresentRow = sqlx::query_as(
            "SELECT r.own_period, coalesce(r.own_doubt_at <= now(), false), v.demographics::text,
                    (extract(epoch FROM r.own_stated_at) * 1000000)::bigint
             FROM pix.source_record r
             JOIN pix.source_record_version v ON v.record_id = r.id AND v.version = r.head_version
             WHERE r.id = $1",
        )
        .bind(present.id.uuid())
        .fetch_one(&mut *transaction)
        .await
        .map_err(store)?;
        if present.removed {
            return if common(&fed, periods, (&text, None), false)?.agrees {
                Ok(Target {
                    locked: Some(present),
                    head,
                    from: None,
                })
            } else {
                ended::pass_on(transaction, &self.store, present.id).await?;
                Ok(Target::next(present.id))
            };
        }
        let rows = former_holders(transaction, domain, own).await?;
        let past = present.reissued() || present.returned();
        let on_file = period.as_deref();
        let proof = periods
            .zip(on_file)
            .is_some_and(|(all, held)| proves(held, all, past, &rows));
        let holder = common(&fed, periods, (&text, on_file), proof)?;
        let former = rows
            .iter()
            .map(|one| {
                common(
                    &fed,
                    periods,
                    (&one.demographics, one.period.as_deref()),
                    one.period
                        .as_deref()
                        .is_some_and(|held| !start(held).is_empty()),
                )
            })
            .collect::<Result<Vec<_>, _>>()?;
        let when = periods.map_or(When::Unsaid, |periods| periods.when);
        // Another first day than the one held is a next holder's, or the present one's anew.
        let renewed = !holder.agrees
            && periods
                .zip(on_file)
                .is_some_and(|(all, held)| all.restart(held));
        // An older message about the period held is of the patient it is held of (#1440).
        let earlier = periods.zip(on_file).is_some_and(|(all, held)| {
            all.before(at, (held, stated_at)) && !rows.iter().any(|one| begin_alike(held, one))
        });
        let found = if earlier {
            Whose::Present
        } else {
            whose(when, (holder, over), &former)
        };
        // A last day that a former holder has too, or a day two began on, does not say who.
        let stated = |one: &Holder| one.period != Held::Unstated;
        let shared = stated(&holder) && former.iter().any(stated);
        let doubted = found == Whose::Present && (!holder.agrees || shared);
        match found {
            Whose::Present if renewed => Err(FeedError::HolderUnclear(Unclear::Renewed)),
            Whose::Present if doubted && was_said(transaction, &rows, (&fed, &text)).await? => {
                Err(FeedError::HolderUnclear(late(when)))
            }
            Whose::Present => Ok(Target {
                locked: Some(present.asked(unclear::Holder::Asked)),
                head,
                from: None,
            }),
            Whose::Former(place) => {
                let one = rows
                    .get(place)
                    .ok_or(FeedError::HolderUnclear(Unclear::Whose))?;
                let began = record::began(one.began)?;
                let locked = Locked::former(one.id, one.head, one.person, began);
                let head = match head {
                    Some(_) => write::head(&mut *transaction, &locked).await?,
                    None => None,
                };
                Ok(Target {
                    locked: Some(locked),
                    head,
                    from: None,
                })
            }
            Whose::New => {
                ended::pass_on(transaction, &self.store, present.id).await?;
                Ok(Target::next(present.id))
            }
            Whose::Returned => Err(FeedError::HolderUnclear(Unclear::Returned)),
            Whose::Unclear => Err(FeedError::HolderUnclear(unclear((when, renewed), past))),
        }
    }

    /// Holds that the locked records `subsumed`, of which the message states `patient`,
    /// and `kept` are one patient, when the identifier of one of them may be another's by
    /// now, or was removed once.
    ///
    /// # Errors
    /// [`FeedError::HolderUnclear`] when they do not agree.
    pub(super) async fn one_patient(
        &self,
        transaction: &mut PgConnection,
        (subsumed, patient): (&Locked, &Patient),
        kept: &Locked,
        domains: &[Domain],
    ) -> Result<(), FeedError> {
        let now = Timestamp::now();
        let mut unsure = false;
        for one in [subsumed, kept] {
            unsure |= one.unsure(now) || one.returned();
        }
        if !unsure {
            return Ok(());
        }
        let keys = self.store.sealer();
        let merged = if subsumed.created {
            Subject::from_patient(patient, BTreeSet::new())
        } else {
            let read = attempt::current(&mut *transaction, keys, subsumed.id, domains);
            Box::pin(read).await?.0
        };
        let read = attempt::current(&mut *transaction, keys, kept.id, domains);
        let survivor = Box::pin(read).await?.0;
        if conflict::may_link_alone(&merged, &survivor) {
            Ok(())
        } else {
            Err(FeedError::HolderUnclear(Unclear::Merge))
        }
    }
}

/// Reads and locks the former holders of the identifier `own` in `domain`, the last one first.
async fn former_holders(
    connection: &mut PgConnection,
    domain: &Domain,
    own: &[u8; 32],
) -> Result<Vec<Former>, FeedError> {
    sqlx::query_as(
        "SELECT r.id, r.head_version AS head,
                (SELECT l.person_id FROM pix.link l
                 WHERE l.record_id = r.id AND upper_inf(l.valid)) AS person,
                extract(epoch FROM r.created_at)::bigint AS began,
                CASE WHEN r.removed_at IS NULL THEN r.own_period END AS period,
                v.demographics::text
         FROM pix.source_record r
         JOIN pix.source_record_version v ON v.record_id = r.id AND v.version = r.head_version
         WHERE r.domain_id = $1 AND r.identifier_hmac = $2 AND r.former > 0
           AND r.active
         ORDER BY r.former
         FOR UPDATE OF r",
    )
    .bind(domain.id.uuid())
    .bind(own.as_slice())
    .fetch_all(connection)
    .await
    .map_err(store)
}

/// Whether `fed` agrees with a stored version of one of the `former` holders, those of a
/// removed record too: it is then an earlier message about them that came late.
///
/// One without a full birth date agrees with nobody, so its name decides: it is one of theirs
/// when it has their name and not that of the `present` holder (#1431).
async fn was_said(
    connection: &mut PgConnection,
    former: &[Former],
    (fed, present): (&Subject, &str),
) -> Result<bool, FeedError> {
    if former.is_empty() {
        return Ok(false);
    }
    let present = Subject::from_patient(&demographics::patient(present)?, BTreeSet::new());
    let by_name =
        fed.birth.is_none_or(|birth| birth.day.is_none()) && !conflict::may_be_named(&present, fed);
    let records: Vec<Uuid> = former.iter().map(|one| one.id).collect();
    let versions: Vec<String> = sqlx::query_scalar(
        "SELECT DISTINCT demographics::text FROM pix.source_record_version
         WHERE record_id = ANY($1)",
    )
    .bind(records)
    .fetch_all(connection)
    .await
    .map_err(store)?;
    for version in versions {
        let theirs = demographics::patient(&version)?;
        let theirs = Subject::from_patient(&theirs, BTreeSet::new());
        if conflict::may_link_alone(&theirs, fed)
            || (by_name && conflict::may_be_named(&theirs, fed))
        {
            return Ok(true);
        }
    }
    Ok(false)
}

/// Returns what the patient `fed` changes of the `features` of the head of `record`, and
/// whether the one its `message` states itself, when newer ones stated some of `fed`, is
/// another.
pub(super) async fn compared(
    connection: &mut PgConnection,
    record: &Locked,
    features: &[u8],
    (fed, message): (&Subject, Option<&Subject>),
) -> Result<Changed, StoreError> {
    let mut asked = features::year_alone(features, fed)? || !fed.placeholders.is_empty();
    if let Some(message) = message {
        asked |= features::year_alone(features, message)? || !message.placeholders.is_empty();
    }
    let mut held = if asked {
        Some(held(connection, record).await?)
    } else {
        None
    };
    let month = held.as_ref().and_then(|held| held.birth_month);
    let mut changed = features::changed(features, fed, month)?;
    let own = message
        .map(|message| features::changed(features, message, month))
        .transpose()?;
    // The features do not say which name was given for want of one.
    if held.is_none() && (changed.given || own.is_some_and(|own| own.given)) {
        held = Some(self::held(connection, record).await?);
    }
    if let Some(held) = &held {
        changed = placeholder::apart(changed, held, fed)?;
    }
    if let (Some(message), Some(mut own)) = (message, own) {
        if let Some(held) = &held {
            own = placeholder::apart(own, held, message)?;
        }
        changed.another = changed.another.max(own.another);
        changed.differs |= own.differs;
    }
    Ok(changed)
}

/// Returns the patient the head of `record` states, of whom its features do not hold the month
/// of a birth date without its day, nor which name was given for want of one.
pub(super) async fn held(
    connection: &mut PgConnection,
    record: &Locked,
) -> Result<Subject, StoreError> {
    let text: String = sqlx::query_scalar(
        "SELECT demographics::text FROM pix.source_record_version
         WHERE record_id = $1 AND version = $2",
    )
    .bind(record.id.uuid())
    .bind(record.head)
    .fetch_one(connection)
    .await?;
    let patient = demographics::patient(&text)?;
    Ok(Subject::from_patient(&patient, BTreeSet::new()))
}

#[cfg(test)]
mod tests {
    use super::{Held, Holder, When, Whose, whose};

    const NOTHING: Holder = Holder {
        period: Held::Unstated,
        agrees: false,
    };
    const PERIOD: Holder = Holder {
        period: Held::Proof,
        agrees: false,
    };
    const AGREES: Holder = Holder {
        period: Held::Unstated,
        agrees: true,
    };
    /// The holder states a last day that another patient could have too.
    const SHARED: Holder = Holder {
        period: Held::Shared,
        agrees: false,
    };
    const ALL: [When; 4] = [When::Unsaid, When::Before, When::Now, When::Later];

    #[test]
    fn a_message_that_agrees_or_states_the_period_held_is_of_the_present_holder() {
        for when in ALL {
            for over in [false, true] {
                for present in [PERIOD, AGREES] {
                    assert_eq!(
                        Whose::Present,
                        whose(when, (present, over), &[]),
                        "{when:?}"
                    );
                    let former = [NOTHING, NOTHING];
                    assert_eq!(Whose::Present, whose(when, (present, over), &former));
                }
                let former = [NOTHING, AGREES];
                assert_eq!(Whose::Present, whose(when, (AGREES, over), &former));
            }
        }
    }

    #[test]
    fn a_former_holder_is_never_written_on_the_present_one() {
        assert_eq!(
            Whose::Returned,
            whose(When::Now, (NOTHING, false), &[AGREES])
        );
        for over in [false, true] {
            let present = (PERIOD, over);
            assert_eq!(Whose::Returned, whose(When::Now, present, &[AGREES]));
            for when in [When::Unsaid, When::Before, When::Later] {
                assert_eq!(Whose::Unclear, whose(when, present, &[AGREES]), "{when:?}");
            }
        }
    }

    #[test]
    fn a_period_of_one_former_holder_is_no_proof_where_another_one_agrees() {
        let present = (NOTHING, false);
        let former = [AGREES, PERIOD];
        assert_eq!(Whose::Unclear, whose(When::Before, present, &former));
    }

    #[test]
    fn when_the_number_may_be_over_another_patient_is_a_new_one() {
        for when in [When::Unsaid, When::Before, When::Now] {
            assert_eq!(Whose::New, whose(when, (NOTHING, true), &[]), "{when:?}");
            let former = [NOTHING, NOTHING];
            assert_eq!(
                Whose::New,
                whose(when, (NOTHING, true), &former),
                "{when:?}"
            );
        }
        assert_eq!(Whose::New, whose(When::Now, (NOTHING, true), &[AGREES]));
        for when in [When::Unsaid, When::Before] {
            assert_eq!(Whose::Unclear, whose(when, (NOTHING, true), &[AGREES]));
        }
    }

    #[test]
    fn a_patient_whose_period_has_not_begun_is_never_written_on_another() {
        for over in [false, true] {
            assert_eq!(Whose::Unclear, whose(When::Later, (NOTHING, over), &[]));
        }
    }

    #[test]
    fn after_the_number_passed_on_a_message_says_whose_it_is_by_its_period() {
        let before = [NOTHING, PERIOD];
        for over in [false, true] {
            let present = (NOTHING, over);
            assert_eq!(Whose::Former(1), whose(When::Before, present, &before));
        }
        let present = (NOTHING, false);
        assert_eq!(
            Whose::Unclear,
            whose(When::Before, present, &[PERIOD, PERIOD])
        );
        let both = Holder {
            period: Held::Proof,
            agrees: true,
        };
        assert_eq!(
            Whose::Unclear,
            whose(When::Before, (AGREES, false), &[PERIOD])
        );
        assert_eq!(
            Whose::Former(0),
            whose(When::Before, (AGREES, false), &[both])
        );
        assert_eq!(Whose::Unclear, whose(When::Unsaid, present, &[NOTHING]));
        assert_eq!(Whose::Unclear, whose(When::Unsaid, present, &[AGREES]));
        assert_eq!(Whose::Unclear, whose(When::Before, present, &[NOTHING]));
        assert_eq!(Whose::Unclear, whose(When::Now, present, &[NOTHING]));
        assert_eq!(Whose::Unclear, whose(When::Now, present, &[PERIOD]));
    }

    #[test]
    fn a_last_day_two_holders_have_is_of_the_one_who_alone_agrees() {
        let (shared, held) = (
            Holder {
                agrees: true,
                ..SHARED
            },
            Holder {
                agrees: true,
                ..PERIOD
            },
        );
        for over in [false, true] {
            for when in ALL {
                let told = whose(when, (SHARED, over), &[PERIOD]);
                assert_eq!(Whose::Unclear, told, "{when:?}: a change of either");
                let told = whose(when, (shared, over), &[held]);
                assert_eq!(Whose::Unclear, told, "{when:?}: both agree");
            }
            let told = whose(When::Before, (SHARED, over), &[held]);
            assert_eq!(Whose::Former(0), told);
            let told = whose(When::Before, (shared, over), &[PERIOD]);
            assert_eq!(Whose::Present, told);
        }
    }

    #[test]
    fn a_last_day_alone_of_a_former_holder_is_theirs_only_when_they_agree() {
        let theirs = Holder {
            agrees: true,
            ..SHARED
        };
        for over in [false, true] {
            for when in ALL {
                let told = whose(when, (NOTHING, over), &[SHARED]);
                assert_eq!(Whose::Unclear, told, "{when:?}");
            }
            let told = whose(When::Before, (NOTHING, over), &[theirs]);
            assert_eq!(Whose::Former(0), told);
        }
    }

    #[test]
    fn a_period_of_now_that_is_not_the_one_held_says_nothing() {
        for former in [&[][..], &[NOTHING]] {
            assert_eq!(Whose::Unclear, whose(When::Now, (NOTHING, false), former));
        }
        for of_now in [PERIOD, AGREES] {
            let present = (of_now, false);
            let told = whose(When::Now, present, &[NOTHING]);
            assert_eq!(Whose::Present, told);
        }
    }
}
