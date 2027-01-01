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

use crate::feed::ahead::own_ahead;
use crate::feed::change::Stated;
use crate::feed::unclear::{self, Unclear};
use crate::feed::write::{self, Head, Locked};
use crate::feed::{Applied, FeedError, Feeder, attempt, ended, store, waiting};
use crate::matching::features::{self, Changed};
use crate::matching::subject::Subject;
use crate::matching::{conflict, placeholder};
use crate::store::record::{self, Domain, RecordId};
use crate::store::{StoreError, demographics};

use self::former::{Former, former_holders, said_by, undated, was_said};
use self::little::Death;
use self::periods::{Periods, When, start};

pub(super) mod former;
pub(super) mod little;
pub(super) mod periods;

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
    /// What the message says of the death when it repeats what is held of a patient of whom little
    /// is known. It stores nothing, and gets a removed record back when it says nothing else.
    pub known: Option<Death>,
    /// What its Source is told when nothing of it is stored.
    pub told: Option<Box<Applied>>,
}

impl Target {
    /// Returns that of a message that begins a record, to which `from` passed its identifier.
    pub(in crate::feed) fn next(from: RecordId) -> Self {
        Self {
            from: Some(from),
            ..Self::default()
        }
    }
}

/// What is held of the present holder: the period, whether it may be over, the demographics,
/// when the message was that stated the period, in microseconds, and the period that waits.
type PresentRow = (Option<String>, bool, String, Option<i64>, Option<String>);

/// Reads what is held of the locked record `present`.
async fn present_holder(
    connection: &mut PgConnection,
    present: RecordId,
) -> Result<PresentRow, FeedError> {
    sqlx::query_as(concat!(
        "SELECT r.own_period, coalesce(r.own_doubt_at <= now(), false), v.demographics::text,
                (extract(epoch FROM r.own_stated_at) * 1000000)::bigint, ",
        own_ahead!("r"),
        " FROM pix.source_record r
         JOIN pix.source_record_version v ON v.record_id = r.id AND v.version = r.head_version
         WHERE r.id = $1",
    ))
    .bind(present.uuid())
    .fetch_one(connection)
    .await
    .map_err(store)
}
/// Returns that of a message that is about the former holder `one`, with the head of the record
/// when the message is `completing` it.
async fn former_target(
    connection: &mut PgConnection,
    one: &Former,
    completing: bool,
) -> Result<Target, FeedError> {
    let began = record::began(one.began)?;
    let death = (one.death_kept, one.dead);
    let locked = Locked::former(one.id, one.head, one.person, began, death);
    let head = if completing {
        write::head(connection, &locked).await?
    } else {
        None
    };
    Ok(Target {
        locked: Some(locked),
        head,
        ..Target::default()
    })
}

/// Whether the patient `fed` can be one of two children of one birth who have no name yet: under
/// five, or without a birth date.
fn may_have_a_twin(fed: &Subject) -> bool {
    fed.birth
        .is_none_or(|birth| birth.young_at(Timestamp::now()))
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
        (patient, periods, stated): (&Patient, Option<&Periods>, Option<Stated>),
    ) -> Result<Target, FeedError> {
        let fed = Subject::from_patient(patient, BTreeSet::new());
        let (period, over, text, stated_at, ahead) =
            present_holder(&mut *transaction, present.id).await?;
        let rows = former_holders(transaction, domain, own).await?;
        if present.removed {
            let message = (patient, &fed, stated);
            let agrees = common(&fed, periods, (&text, None), false)?.agrees;
            return self
                .after_removal(
                    transaction,
                    (present, head, &text),
                    (message, agrees),
                    &rows,
                )
                .await;
        }
        let past = present.reissued() || present.returned() || present.lifted();
        // A number that is the patient's again from a later day passes to nobody before it.
        let over = over && ahead.is_none();
        let repeated = |held: &String| periods.is_some_and(|all| all.state(held));
        let period = ahead.filter(repeated).or(period);
        let on_file = period.as_deref();
        let proof = periods
            .zip(on_file)
            .is_some_and(|(all, held)| proves(held, all, past, &rows));
        let holder = common(&fed, periods, (&text, on_file), proof)?;
        let former = rows
            .iter()
            .map(|one| one.in_common(&fed, periods))
            .collect::<Result<Vec<_>, _>>()?;
        let when = periods.map_or(When::Unsaid, |periods| periods.when);
        // Another first day than the one held is a next holder's, or the present one's anew.
        let renewed = !holder.agrees
            && periods
                .zip(on_file)
                .is_some_and(|(all, held)| all.restart(held));
        // An older message about the period held is of the patient it is held of (#1440).
        let earlier = periods.zip(on_file).is_some_and(|(all, held)| {
            all.before(stated.and_then(|one| one.at), (held, stated_at))
                && !rows.iter().any(|one| begin_alike(held, one))
        });
        let found = if earlier {
            Whose::Present
        } else {
            whose(when, (holder, over), &former)
        };
        // A last day that a former holder has, or a day two began on, does not say who.
        let shared = former.iter().any(|one| one.period != Held::Unstated);
        let doubted = found == Whose::Present && (!holder.agrees || shared);
        let refused = match found {
            Whose::Present if renewed => Some(Unclear::Renewed),
            Whose::Present if doubted && was_said(transaction, &rows, (&fed, &text)).await? => {
                Some(late(when))
            }
            Whose::Returned => Some(Unclear::Returned),
            Whose::Unclear => {
                let why = unclear((when, renewed), past);
                (why != Unclear::Whose || !present.lifted()).then_some(why)
            }
            Whose::Present | Whose::Former(_) | Whose::New => None,
        };
        if let Some(why) = refused {
            let message = (patient, &fed, stated);
            let sure = !over && !present.lifted() && !present.question.stands();
            return self
                .known_or(
                    transaction,
                    (present, sure),
                    (&text, head),
                    message,
                    (&rows, why),
                )
                .await;
        }
        match found {
            Whose::Present => Ok(Target {
                locked: Some(present.asked(unclear::Holder::Asked)),
                head,
                ..Target::default()
            }),
            Whose::Former(place) => {
                let one = rows
                    .get(place)
                    .ok_or(FeedError::HolderUnclear(Unclear::Whose))?;
                former_target(transaction, one, head.is_some()).await
            }
            Whose::New => {
                // Boxed, so the other messages do not carry its size.
                Box::pin(self.next(transaction, &present, patient)).await
            }
            Whose::Returned | Whose::Unclear => {
                // Boxed, so the other messages do not carry its size.
                Box::pin(self.lifted(transaction, (present, head), (&fed, patient))).await
            }
        }
    }

    /// Returns the record `present` of a message that repeats what is held of them, who is `sure`
    /// to have the number still, so it is taken as known.
    ///
    /// # Errors
    /// [`FeedError::HolderUnclear`] with `why` for every other one.
    async fn known_or(
        &self,
        transaction: &mut PgConnection,
        (present, sure): (Locked, bool),
        (demographics, head): (&str, Option<Head>),
        message: (&Patient, &Subject, Option<Stated>),
        (former, why): (&[Former], Unclear),
    ) -> Result<Target, FeedError> {
        let known = if sure {
            let holder = (demographics, head.as_ref());
            // Boxed, so the other messages do not carry its size.
            Box::pin(self.repeats(transaction, holder, message, former)).await?
        } else {
            None
        };
        if known.is_none() {
            return Err(FeedError::HolderUnclear(why));
        }
        Ok(Target {
            locked: Some(present),
            head,
            known,
            ..Target::default()
        })
    }

    /// Returns the record a message is a version of under the number of the removed record
    /// `present`, which has the `demographics`: that one when the message `agrees` with it or
    /// repeats it, and else a new one that gets the number.
    async fn after_removal(
        &self,
        transaction: &mut PgConnection,
        (present, head, demographics): (Locked, Option<Head>, &str),
        (message, agrees): ((&Patient, &Subject, Option<Stated>), bool),
        former: &[Former],
    ) -> Result<Target, FeedError> {
        let known = if agrees || may_have_a_twin(message.1) {
            None
        } else {
            // The version then written holds what the message states alone, so what it leaves out is
            // a difference: a death left out would bring the patient back alive.
            let whole = (message.0, message.1, None);
            let holder = (demographics, head.as_ref());
            // Boxed, so the other messages do not carry its size.
            Box::pin(self.repeats(transaction, holder, whole, former)).await?
        };
        if agrees || known.is_some() {
            return Ok(Target {
                locked: Some(present),
                head,
                known,
                ..Target::default()
            });
        }
        ended::pass_on(transaction, &self.store, present.id).await?;
        Ok(Target::next(present.id))
    }

    /// Lets the locked record `present` pass its identifier on to `patient`, the next one, and
    /// ends the question that asked about them.
    async fn next(
        &self,
        transaction: &mut PgConnection,
        present: &Locked,
        patient: &Patient,
    ) -> Result<Target, FeedError> {
        if present.question.stands() {
            waiting::passed(&mut *transaction, self, present.id, patient).await?;
        }
        ended::pass_on(transaction, &self.store, present.id).await?;
        Ok(Target::next(present.id))
    }

    /// Returns the record a message with `patient`, read as `fed`, is a version of that agrees
    /// with nobody under the number of `present`, whose last day was taken back (#1437): that
    /// one when it is an earlier message about them, such as one with the name before a marriage.
    ///
    /// Once a question stands, a version can be another patient's, by an answer that was undone.
    ///
    /// # Errors
    /// [`FeedError::HolderUnclear`] for every other one, which waits for a steward.
    async fn lifted(
        &self,
        transaction: &mut PgConnection,
        (present, head): (Locked, Option<Head>),
        (fed, patient): (&Subject, &Patient),
    ) -> Result<Target, FeedError> {
        let own = vec![present.id.uuid()];
        if !present.question.stands()
            && said_by(&mut *transaction, own, (fed, undated(fed))).await?
        {
            return Ok(Target {
                locked: Some(present.asked(unclear::Holder::Asked)),
                head,
                ..Target::default()
            });
        }
        let keys = self.store.sealer();
        let why = waiting::lifted(transaction, keys, &present, patient).await?;
        Err(FeedError::HolderUnclear(why))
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
