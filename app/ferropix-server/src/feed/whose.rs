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

use crate::feed::unclear::Unclear;
use crate::feed::write::{self, Head, Locked};
use crate::feed::{FeedError, Feeder, attempt, ended, store};
use crate::matching::conflict;
use crate::matching::subject::Subject;

use crate::store::demographics;
use crate::store::identifier::Ending;
use crate::store::record::{self, Domain, RecordId};

/// What a message states of the periods of the identifier it is fed under.
#[derive(Debug, Clone, Default)]
pub(super) struct Periods {
    /// The one that lasts longest, `None` when it states none.
    pub longest: Option<Ending>,
    /// When the identifier is the patient's.
    when: When,
    /// The first moment of the period of now, `None` when it states no start.
    begins: Option<Timestamp>,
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
        let mut begins = Some(Timestamp::MAX);
        for ending in stated {
            let Some(ending) = ending else {
                without = true;
                continue;
            };
            if when(&ending, now) == When::Now {
                valid = true;
                begins = begins.min(ending.begins_from);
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
        periods.begins = begins.filter(|_begins| valid);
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

    /// Whether the period of now begins where that of a former holder may be over, at
    /// `over` in microseconds.
    fn follow(&self, over: Option<i64>) -> bool {
        let begins = self.begins.map(Timestamp::as_microsecond);
        begins
            .zip(over)
            .is_some_and(|(begins, over)| over <= begins)
    }

    /// Whether the message states the identifier for now from another start than the one of
    /// the `period` held of its patient.
    pub(super) fn restart(&self, period: &str) -> bool {
        let held = start(period);
        let stated = self.longest.as_ref().map_or("", |one| start(&one.period));
        let both = !held.is_empty() && !stated.is_empty();
        self.when == When::Now && both && held != stated && !self.state(period)
    }

    /// Whether the message states the identifier for another time than now.
    pub(super) const fn elsewhen(&self) -> bool {
        matches!(self.when, When::Before | When::Later)
    }
}

/// Returns the start of the stored `period`, empty when it has none.
fn start(period: &str) -> &str {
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

/// What the message has in common with a holder of the identifier.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Holder {
    /// Whether it states the period that is held of them.
    period: bool,
    /// Whether they agree on what a shared number asks before it joins two records
    /// ([`conflict::may_link_alone`]).
    agrees: bool,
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
/// that the identifier of the present holder may be over, and `follows` that the period of
/// now begins after those of the former holders: a former holder can state it for now too,
/// in a message that was sent before their period ended and comes late.
///
/// A period is no proof of a patient, since one insurer gives all its patients the same
/// one: the holder it points to stands only while no other holder agrees better.
fn whose(
    (when, follows): (When, bool),
    (present, over): (Holder, bool),
    former: &[Holder],
) -> Whose {
    let agrees = former.iter().any(|holder| holder.agrees);
    let mut stated = former.iter().enumerate().filter(|(_, one)| one.period);
    let stated = match (stated.next(), stated.next()) {
        (Some(one), None) => Some(one),
        (Some(_), Some(_)) => return Whose::Unclear,
        (None, _) => None,
    };
    let (whose, holder) = match (stated, when) {
        _ if present.period && stated.is_some() => return Whose::Unclear,
        _ if present.period => (Whose::Present, present),
        (Some((place, one)), When::Before) => (Whose::Former(place), *one),
        _ if present.agrees => (Whose::Present, present),
        (_, When::Now) if over => return Whose::New,
        (None, When::Now) if follows => (Whose::Present, present),
        (None, When::Unsaid | When::Before) if over && !agrees => return Whose::New,
        _ => return Whose::Unclear,
    };
    match when {
        _ if holder.agrees || !(present.agrees || agrees) => whose,
        When::Now => Whose::Returned,
        _ => Whose::Unclear,
    }
}

/// Returns why it cannot be told whose record a message means that states the identifier for
/// `when`, by whether it had another holder before.
const fn unclear(when: When, reissued: bool) -> Unclear {
    match when {
        When::Later => Unclear::Early,
        When::Now if !reissued => Unclear::Renewed,
        When::Unsaid | When::Before | When::Now => Unclear::Whose,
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
    /// The first moment at which that may be over, in microseconds.
    over: Option<i64>,
    /// Its demographics.
    demographics: String,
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
        (patient, periods): (&Patient, Option<&Periods>),
    ) -> Result<Target, FeedError> {
        let stated = |period: &String| periods.is_some_and(|all| all.state(period));
        let fed = Subject::from_patient(patient, BTreeSet::new());
        let common = |demographics: &str, period: Option<&String>| -> Result<_, FeedError> {
            let theirs = demographics::patient(demographics)?;
            let theirs = Subject::from_patient(&theirs, BTreeSet::new());
            Ok(Holder {
                period: period.is_some_and(stated),
                agrees: conflict::may_link_alone(&theirs, &fed),
            })
        };
        let (period, over, text): (Option<String>, bool, String) = sqlx::query_as(
            "SELECT r.own_period, coalesce(r.own_doubt_at <= now(), false), v.demographics::text
             FROM pix.source_record r
             JOIN pix.source_record_version v ON v.record_id = r.id AND v.version = r.head_version
             WHERE r.id = $1",
        )
        .bind(present.id.uuid())
        .fetch_one(&mut *transaction)
        .await
        .map_err(store)?;
        if present.removed {
            return if common(&text, None)?.agrees {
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
        let rows: Vec<Former> = sqlx::query_as(
            "SELECT r.id, r.head_version AS head,
                    (SELECT l.person_id FROM pix.link l
                     WHERE l.record_id = r.id AND upper_inf(l.valid)) AS person,
                    extract(epoch FROM r.created_at)::bigint AS began,
                    CASE WHEN r.removed_at IS NULL THEN r.own_period END AS period,
                    (extract(epoch FROM r.own_doubt_at) * 1000000)::bigint AS over,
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
        .fetch_all(&mut *transaction)
        .await
        .map_err(store)?;
        // A period that begins as a former holder's does can be the one theirs was at first.
        let begins = |period: &String| rows.iter().any(|one| begin_alike(period, one));
        let holder = common(&text, period.as_ref().filter(|period| !begins(period)))?;
        let former = rows
            .iter()
            .map(|one| common(&one.demographics, one.period.as_ref()))
            .collect::<Result<Vec<_>, _>>()?;
        let when = periods.map_or(When::Unsaid, |periods| periods.when);
        // With no former holder the store knows, nothing says that the period is not theirs.
        let follows = !rows.is_empty()
            && periods.is_some_and(|all| rows.iter().all(|one| all.follow(one.over)));
        // Another first day than the one held is a next holder's, or the present one's anew.
        let renewed = !holder.agrees
            && periods
                .zip(period.as_deref())
                .is_some_and(|(all, held)| all.restart(held));
        match whose((when, follows), (holder, over), &former) {
            Whose::Present if renewed => Err(FeedError::HolderUnclear(Unclear::Renewed)),
            Whose::Present => Ok(Target {
                locked: Some(present.asked()),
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
            Whose::Unclear => {
                let why = unclear(when, present.reissued());
                Err(FeedError::HolderUnclear(why))
            }
        }
    }

    /// Holds that the locked records `subsumed`, of which the message states `patient`,
    /// and `kept` are one patient, when the identifier of one of them may be another's by
    /// now.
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
        if ![subsumed, kept].iter().any(|one| one.unsure(now)) {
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

#[cfg(test)]
mod tests {
    use super::{Holder, When, Whose, whose};

    const NOTHING: Holder = Holder {
        period: false,
        agrees: false,
    };
    const PERIOD: Holder = Holder {
        period: true,
        agrees: false,
    };
    const AGREES: Holder = Holder {
        period: false,
        agrees: true,
    };
    const ALL: [When; 4] = [When::Unsaid, When::Before, When::Now, When::Later];

    #[test]
    fn a_message_that_agrees_or_states_the_period_held_is_of_the_present_holder() {
        for when in ALL {
            for over in [false, true] {
                for present in [PERIOD, AGREES] {
                    assert_eq!(
                        Whose::Present,
                        whose((when, true), (present, over), &[]),
                        "{when:?}"
                    );
                    let former = [NOTHING, NOTHING];
                    assert_eq!(
                        Whose::Present,
                        whose((when, true), (present, over), &former)
                    );
                }
                let former = [NOTHING, AGREES];
                assert_eq!(Whose::Present, whose((when, true), (AGREES, over), &former));
            }
        }
    }

    #[test]
    fn a_former_holder_is_never_written_on_the_present_one() {
        assert_eq!(
            Whose::Returned,
            whose((When::Now, true), (NOTHING, false), &[AGREES])
        );
        for over in [false, true] {
            let present = (PERIOD, over);
            assert_eq!(
                Whose::Returned,
                whose((When::Now, true), present, &[AGREES])
            );
            for when in [When::Unsaid, When::Before, When::Later] {
                assert_eq!(
                    Whose::Unclear,
                    whose((when, true), present, &[AGREES]),
                    "{when:?}"
                );
            }
        }
    }

    #[test]
    fn a_period_of_one_former_holder_is_no_proof_where_another_one_agrees() {
        let present = (NOTHING, false);
        let former = [AGREES, PERIOD];
        assert_eq!(
            Whose::Unclear,
            whose((When::Before, true), present, &former)
        );
    }

    #[test]
    fn when_the_number_may_be_over_another_patient_is_a_new_one() {
        for when in [When::Unsaid, When::Before, When::Now] {
            assert_eq!(
                Whose::New,
                whose((when, true), (NOTHING, true), &[]),
                "{when:?}"
            );
            let former = [NOTHING, NOTHING];
            assert_eq!(
                Whose::New,
                whose((when, true), (NOTHING, true), &former),
                "{when:?}"
            );
        }
        assert_eq!(
            Whose::New,
            whose((When::Now, true), (NOTHING, true), &[AGREES])
        );
        for when in [When::Unsaid, When::Before] {
            assert_eq!(
                Whose::Unclear,
                whose((when, true), (NOTHING, true), &[AGREES])
            );
        }
    }

    #[test]
    fn a_patient_whose_period_has_not_begun_is_never_written_on_another() {
        for over in [false, true] {
            assert_eq!(
                Whose::Unclear,
                whose((When::Later, true), (NOTHING, over), &[])
            );
        }
    }

    #[test]
    fn after_the_number_passed_on_a_message_says_whose_it_is_by_its_period() {
        let before = [NOTHING, PERIOD];
        for over in [false, true] {
            let present = (NOTHING, over);
            assert_eq!(
                Whose::Former(1),
                whose((When::Before, true), present, &before)
            );
        }
        let present = (NOTHING, false);
        assert_eq!(
            Whose::Unclear,
            whose((When::Before, true), present, &[PERIOD, PERIOD])
        );
        let both = Holder {
            period: true,
            agrees: true,
        };
        assert_eq!(
            Whose::Unclear,
            whose((When::Before, true), (AGREES, false), &[PERIOD])
        );
        assert_eq!(
            Whose::Former(0),
            whose((When::Before, true), (AGREES, false), &[both])
        );
        assert_eq!(
            Whose::Unclear,
            whose((When::Unsaid, true), present, &[NOTHING])
        );
        assert_eq!(
            Whose::Unclear,
            whose((When::Unsaid, true), present, &[AGREES])
        );
        assert_eq!(
            Whose::Unclear,
            whose((When::Before, true), present, &[NOTHING])
        );
        assert_eq!(
            Whose::Present,
            whose((When::Now, true), present, &[NOTHING])
        );
        assert_eq!(Whose::Unclear, whose((When::Now, true), present, &[PERIOD]));
    }

    #[test]
    fn a_period_of_now_that_a_former_holder_could_have_stated_says_nothing() {
        let present = (NOTHING, false);
        assert_eq!(
            Whose::Unclear,
            whose((When::Now, false), present, &[NOTHING])
        );
        for of_now in [PERIOD, AGREES] {
            let present = (of_now, false);
            let told = whose((When::Now, false), present, &[NOTHING]);
            assert_eq!(Whose::Present, told);
        }
    }
}
