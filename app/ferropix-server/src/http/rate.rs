// SPDX-FileCopyrightText: Cadasto B.V.
// SPDX-License-Identifier: BUSL-1.1

//! The HTTP API's request rate, which the operator overview shows.
//!
//! It is the requests the request log finished in the last whole minute,
//! counted in two minute buckets that keep nothing about a request but its
//! minute. No specification governs the rate: our own design.

use std::sync::{Mutex, PoisonError};
use std::time::Instant;

use ferrohealth_telemetry::request_log::{Completed, Recorder};

/// The requests finished in the current minute and the one before it.
#[derive(Debug)]
pub struct RequestRate {
    /// The instant minute 0 began.
    started: Instant,
    /// The two buckets.
    minutes: Mutex<Minutes>,
}

/// The current minute's bucket and the previous one's.
#[derive(Debug, Default, Clone, Copy)]
struct Minutes {
    /// The minute `current` counts, since [`RequestRate::started`].
    minute: u64,
    /// The requests finished in `minute`.
    current: u64,
    /// The requests finished in the minute before `minute`.
    previous: u64,
}

impl Minutes {
    /// Returns the buckets as they stand at `minute`: unchanged within the
    /// same minute, shifted by one the minute after, empty later.
    const fn at(self, minute: u64) -> Self {
        match minute.saturating_sub(self.minute) {
            0 => self,
            1 => Self {
                minute,
                current: 0,
                previous: self.current,
            },
            _ => Self {
                minute,
                current: 0,
                previous: 0,
            },
        }
    }
}

impl Default for RequestRate {
    fn default() -> Self {
        Self {
            started: Instant::now(),
            minutes: Mutex::new(Minutes::default()),
        }
    }
}

impl RequestRate {
    /// Counts one request finished in `minute`.
    pub fn count_at(&self, minute: u64) {
        let mut minutes = self.minutes.lock().unwrap_or_else(PoisonError::into_inner);
        let mut shifted = minutes.at(minute);
        shifted.current = shifted.current.saturating_add(1);
        *minutes = shifted;
    }

    /// Returns the requests finished in the whole minute before `minute`.
    #[must_use]
    pub fn last_minute_at(&self, minute: u64) -> u64 {
        self.minutes
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .at(minute)
            .previous
    }

    /// Returns the requests finished in the last whole minute.
    #[must_use]
    pub fn last_minute(&self) -> u64 {
        self.last_minute_at(self.minute())
    }

    /// Returns the minute it is now, counted from [`RequestRate::started`].
    fn minute(&self) -> u64 {
        self.started.elapsed().as_secs().div_euclid(60)
    }
}

impl Recorder for RequestRate {
    fn record(&self, _completed: &Completed<'_>) {
        self.count_at(self.minute());
    }
}

#[cfg(test)]
mod tests {
    use super::RequestRate;

    #[test]
    fn the_last_minute_is_the_whole_minute_before_this_one() {
        let rate = RequestRate::default();
        rate.count_at(3);
        rate.count_at(3);
        assert_eq!(
            rate.last_minute_at(3),
            0,
            "the minute still running is not counted"
        );
        rate.count_at(4);
        assert_eq!(rate.last_minute_at(4), 2);
        assert_eq!(rate.last_minute_at(5), 1);
    }

    #[test]
    fn a_quiet_minute_empties_both_buckets() {
        let rate = RequestRate::default();
        rate.count_at(0);
        assert_eq!(rate.last_minute_at(2), 0);
        rate.count_at(2);
        assert_eq!(rate.last_minute_at(3), 1);
    }

    #[test]
    fn a_minute_behind_the_buckets_reads_them_unchanged() {
        let rate = RequestRate::default();
        rate.count_at(5);
        rate.count_at(6);
        rate.count_at(4);
        assert_eq!(
            rate.last_minute_at(6),
            1,
            "a late count joins the current minute"
        );
    }
}
