// SPDX-FileCopyrightText: Cadasto B.V.
// SPDX-License-Identifier: BUSL-1.1

//! The control id and the time an answer of the face carries of its own.

use ferrobridge_hl7v2::ack::Stamp;
use jiff::tz::Offset;

/// An answer's own MSH-10 and MSH-7.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Stamped {
    /// MSH-10: twenty hexadecimal digits of a random UUID.
    pub control_id: String,
    /// MSH-7: the instant in UTC, as a v2 `DTM` with its offset.
    pub timestamp: String,
}

impl Stamped {
    /// Returns the stamp of an answer written now.
    #[must_use]
    #[expect(
        clippy::disallowed_methods,
        reason = "an answer's stamp is non-key randomness, a random version 4 UUID"
    )]
    pub fn now() -> Self {
        let uuid = uuid::Uuid::new_v4().simple().to_string();
        // NOTE: no specification governs this: our own design; twenty characters
        // fit the MSH-10 of every 2.x version the face reads, as FerroBRIDGE's does.
        let control_id = uuid.get(..20).map_or_else(|| uuid.clone(), str::to_owned);
        let timestamp = format!("{}+0000", jiff::Timestamp::now().strftime("%Y%m%d%H%M%S"));
        Self {
            control_id,
            timestamp,
        }
    }

    /// Returns the stamp `ferrobridge-hl7v2`'s acknowledgment renders.
    #[must_use]
    pub fn stamp(&self) -> Stamp<'_> {
        Stamp {
            control_id: &self.control_id,
            timestamp: &self.timestamp,
        }
    }
}

/// Returns the instant a sender's MSH-7 names, `None` when it names none.
///
/// A `DTM` (HL7 v2.5 §2A.3.22) is read to the minute at least, with its
/// seconds and up to four fractional digits when present, and with its
/// offset: a time with no offset is the sender's local time, which is no
/// instant, and a time cut to the hour or coarser says too little for a
/// lag.
#[must_use]
pub fn sent_at(dtm: &str) -> Option<jiff::Timestamp> {
    let sign = dtm.find(['+', '-'])?;
    let (time, _) = dtm.split_at(sign);
    let (whole, fraction) = time.split_once('.').unwrap_or((time, ""));
    let digits = |text: &str| !text.is_empty() && text.bytes().all(|byte| byte.is_ascii_digit());
    if !digits(whole) || (whole.len() != 12 && whole.len() != 14) {
        return None;
    }
    if !fraction.is_empty() && (!digits(fraction) || fraction.len() > 4 || whole.len() != 14) {
        return None;
    }
    let number = |range: std::ops::Range<usize>| whole.get(range)?.parse::<i16>().ok();
    let small = |range: std::ops::Range<usize>| i8::try_from(number(range)?).ok();
    let second = if whole.len() == 14 { small(12..14)? } else { 0 };
    let nanosecond = if fraction.is_empty() {
        0
    } else {
        let scale = 10_i32.checked_pow(9_u32.checked_sub(u32::try_from(fraction.len()).ok()?)?)?;
        fraction.parse::<i32>().ok()?.checked_mul(scale)?
    };
    let civil = jiff::civil::DateTime::new(
        number(0..4)?,
        small(4..6)?,
        small(6..8)?,
        small(8..10)?,
        small(10..12)?,
        second,
        nanosecond,
    )
    .ok()?;
    offset(dtm)?.to_timestamp(civil).ok()
}

/// Returns the offset from UTC the `DTM` `dtm` names, `None` when it names none.
#[must_use]
pub fn offset(dtm: &str) -> Option<Offset> {
    let (_, named) = dtm.split_at(dtm.find(['+', '-'])?);
    let (direction, zone) = named.split_at(1);
    if zone.len() != 4 || !zone.bytes().all(|byte| byte.is_ascii_digit()) {
        return None;
    }
    let hours = i32::from(zone.get(0..2)?.parse::<u8>().ok()?);
    let minutes = i32::from(zone.get(2..4)?.parse::<u8>().ok()?);
    if hours > 23 || minutes > 59 {
        return None;
    }
    let seconds = hours
        .checked_mul(3600)?
        .checked_add(minutes.checked_mul(60)?)?;
    let signed = if direction == "-" {
        seconds.checked_neg()?
    } else {
        seconds
    };
    Offset::from_seconds(signed).ok()
}

/// How far past its receipt a time may lie and still be one: a local time with no
/// offset reads up to fourteen hours ahead, and a clock runs off by a little.
const AHEAD: jiff::SignedDuration = jiff::SignedDuration::from_hours(24);

/// Returns when the event of a message received at `now` was, from its EVN-2.
///
/// It orders the messages of one sender, so a time with no offset, the sender's
/// local one, is read as if it were UTC. `None` for a time that says less than a
/// minute, which orders nothing within its hour, and for one more than a day
/// ahead of its receipt, which would hold back every message after it. No
/// specification governs the order of messages: our own design.
#[must_use]
pub fn event_at(dtm: &str, now: jiff::Timestamp) -> Option<jiff::Timestamp> {
    let at = if dtm.contains(['+', '-']) {
        sent_at(dtm)
    } else {
        sent_at(&format!("{dtm}+0000"))
    }?;
    (at.duration_since(now) <= AHEAD).then_some(at)
}

#[cfg(test)]
mod tests {
    use super::{event_at, sent_at};

    #[test]
    fn a_dtm_with_its_offset_names_an_instant() {
        let read = |dtm: &str| sent_at(dtm).map(|at| at.to_string());
        assert_eq!(
            read("20261218135802+0100").as_deref(),
            Some("2026-12-18T12:58:02Z")
        );
        assert_eq!(
            read("202612181358-0230").as_deref(),
            Some("2026-12-18T16:28:00Z")
        );
        assert_eq!(
            read("20261218135802.25+0000").as_deref(),
            Some("2026-12-18T13:58:02.25Z")
        );
    }

    #[test]
    fn a_dtm_without_an_offset_or_cut_to_the_hour_names_none() {
        for dtm in [
            "20261218135802",
            "2026121813+0100",
            "20261218+0100",
            "20261318135802+0100",
            "20261218135802+2400",
            "20261218135802.12345+0000",
            "202612181358.5+0000",
            "2026121813580x+0000",
            "20261218135802+01",
            "",
        ] {
            assert_eq!(sent_at(dtm), None, "{dtm} names no instant");
        }
    }

    #[test]
    fn an_event_is_ordered_by_its_time_and_not_by_one_that_says_nothing() {
        let now = "2026-12-24T12:00:00Z".parse().expect("an instant");
        let read = |dtm: &str| event_at(dtm, now).map(|at| at.to_string());
        assert_eq!(
            read("20261224110000+0100").as_deref(),
            Some("2026-12-24T10:00:00Z")
        );
        assert_eq!(
            read("202612241300").as_deref(),
            Some("2026-12-24T13:00:00Z"),
            "a local time orders one sender's messages"
        );
        for dtm in ["", "20261224", "2026122411", "20361224110000", "soon"] {
            assert_eq!(None, read(dtm), "{dtm:?} orders nothing");
        }
    }
}
