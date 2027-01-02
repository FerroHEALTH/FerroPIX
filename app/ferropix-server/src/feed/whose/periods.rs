// SPDX-FileCopyrightText: Cadasto B.V.
// SPDX-License-Identifier: BUSL-1.1

//! The periods a message states of the identifier it is fed under, and when the identifier is
//! the patient's by them. No specification governs this: our own design.

use std::collections::BTreeSet;

use jiff::Timestamp;

use crate::store::identifier::Ending;

/// What a message states of the periods of the identifier it is fed under.
#[derive(Debug, Clone, Default)]
pub(in crate::feed) struct Periods {
    /// The one that lasts longest, `None` when it states none.
    pub longest: Option<Ending>,
    /// The one that was over last, `None` when it states none that is over.
    pub over: Option<Ending>,
    /// When the identifier is the patient's.
    pub(super) when: When,
    /// Every one that has an end, as it was stated.
    ended: BTreeSet<String>,
}

impl Periods {
    /// Returns the periods `stated`, one for each time the message lists the identifier,
    /// at `now`.
    /// `None` when it states none, as nearly every message does.
    pub(in crate::feed) fn of(
        stated: impl Iterator<Item = Option<Ending>>,
        now: Timestamp,
    ) -> Option<Box<Self>> {
        let mut periods = Self::default();
        let (mut without, mut valid) = (false, false);
        let mut began = Vec::new();
        for ending in stated {
            let Some(ending) = ending else {
                without = true;
                continue;
            };
            match when(&ending, now) {
                When::Now => {
                    valid = true;
                    began.push(ending.begins_from);
                }
                When::Before => {
                    let last = periods.over.as_ref().and_then(|one| one.over_from);
                    if last < ending.over_from {
                        periods.over = Some(ending.clone());
                    }
                }
                When::Unsaid | When::Later => {}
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
        // A patient who has it now has it from the first of them on, also when the longest begins
        // later, and nobody knows from when without a start.
        if let Some(longest) = periods.longest.as_mut()
            && (valid || without)
        {
            let first = began.into_iter().min().flatten();
            longest.begins_from = first.filter(|_start| !without);
        }
        let any = periods.longest.is_some() || !periods.ended.is_empty();
        any.then(|| Box::new(periods))
    }

    /// Whether the message states the `period` held of a holder, which has an end, or which
    /// has a start when it is the one that lasts longest.
    pub(super) fn state(&self, period: &str) -> bool {
        let open = self
            .longest
            .as_ref()
            .is_some_and(|one| one.period == period);
        self.ended.contains(period) || (open && !start(period).is_empty())
    }

    /// Whether the message states a day of the identifier that is not one of the period `held`,
    /// `None` when none is, or takes the last day of that one away.
    pub(in crate::feed) fn other(&self, held: Option<&str>) -> bool {
        let longest = self.longest.as_ref().map(|one| one.period.as_str());
        match held {
            Some(held) => longest != Some(held) && !self.state(held),
            None => !self.ended.is_empty() || longest.is_some_and(|one| one != "/"),
        }
    }

    /// Whether the message states the identifier for now from another start than the one of
    /// the `period` held of its patient.
    pub(in crate::feed) fn restart(&self, period: &str) -> bool {
        let held = start(period);
        let stated = self.longest.as_ref().map_or("", |one| start(&one.period));
        let both = !held.is_empty() && !stated.is_empty();
        self.when == When::Now && both && held != stated && !self.state(period)
    }

    /// Whether the message states the identifier for now by another period than the `period`
    /// held of its patient.
    pub(super) fn now_beside(&self, period: &str) -> bool {
        let longest = self.longest.as_ref();
        self.when == When::Now && longest.is_none_or(|one| one.period != period)
    }

    /// Whether the message is `at` an earlier moment than the one `stated_at` which stated the
    /// `period` held, and states it from the same first day.
    pub(super) fn before(
        &self,
        at: Option<Timestamp>,
        (period, stated_at): (&str, Option<i64>),
    ) -> bool {
        let stated = self.longest.as_ref().map_or("", |one| start(&one.period));
        let older = at.zip(stated_at);
        !stated.is_empty()
            && stated == start(period)
            && older.is_some_and(|(at, held)| at.as_microsecond() < held)
    }

    /// Whether every period the message states that is not over has still to begin.
    pub(in crate::feed) const fn later(&self) -> bool {
        matches!(self.when, When::Later)
    }

    /// Whether the message states the identifier for another time than now.
    pub(in crate::feed) const fn elsewhen(&self) -> bool {
        matches!(self.when, When::Before | When::Later)
    }
}

/// Returns the start of the stored `period`, empty when it has none.
pub(in crate::feed) fn start(period: &str) -> &str {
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
pub(super) enum When {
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
