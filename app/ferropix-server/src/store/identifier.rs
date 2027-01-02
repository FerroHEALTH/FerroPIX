// SPDX-FileCopyrightText: Cadasto B.V.
// SPDX-License-Identifier: BUSL-1.1

//! An identifier value in the form its domain's rule gives it, before it is
//! sealed or found by its HMAC.
//!
//! The deterministic match links on "the same normalised value in the same
//! authoritative domain" (`docs/architecture.md` §5.1), so two feeds that
//! write one BSN with and without its separators must seal and find one
//! value. A BSN drops spaces, dots and dashes and takes back a leading zero
//! dropped from its nine digits; every other domain's value is trimmed of
//! surrounding whitespace and keeps its case, since FHIR R4 compares an
//! `Identifier.value` as written. No rule judges a number: it is the
//! Source's statement, and any value that is not empty is taken. No
//! specification governs the rules: our own design.

use std::sync::LazyLock;

use fhir_types::r4::identifier::Identifier;
use fhir_types::r4::period::Period;
use fhir_types::r4::primitives::DateTime;
use jiff::civil::Date;
use jiff::tz::{self, Offset, TimeZone, TimeZoneDatabase};
use jiff::{SignedDuration, Timestamp, ToSpan as _};
use nl_generic_functions::identification::is_bsn_system;

use crate::store::seal::IdentifierValue;

/// The rule a domain's identifier values follow.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Rule {
    /// The BSN: no separators, and nine digits when it was eight.
    Bsn,
    /// Any other domain: the value trimmed, its case kept.
    Trimmed,
}

impl Rule {
    /// Returns the rule of the domain `system` names.
    #[must_use]
    pub fn of(system: &str) -> Self {
        if is_bsn_system(system) {
            Self::Bsn
        } else {
            Self::Trimmed
        }
    }

    /// Returns `raw` in this rule's form.
    ///
    /// # Errors
    /// Returns [`Refused`] for an empty value.
    pub fn normalise(self, raw: &str) -> Result<IdentifierValue, Refused> {
        match self {
            Self::Trimmed => IdentifierValue::new(raw.trim()),
            Self::Bsn => IdentifierValue::new(bsn(raw)),
        }
        .ok_or(Refused::Empty)
    }
}

/// Returns the BSN `raw` as every Source's writing of it reads: without spaces,
/// dots and dashes, and with the leading zero an eight-digit number lost.
fn bsn(raw: &str) -> String {
    let kept: String = raw
        .chars()
        .filter(|c| !(c.is_whitespace() || *c == '.' || *c == '-'))
        .collect();
    if kept.len() == 8 && kept.chars().all(|c| c.is_ascii_digit()) {
        format!("0{kept}")
    } else {
        kept
    }
}

/// Why a value is no identifier of its domain.
///
/// No variant carries the value.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
#[non_exhaustive]
pub enum Refused {
    /// The value is empty once trimmed.
    #[error("the identifier value is empty")]
    Empty,
}

/// Where a date a Source states of a number is a day.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Zone {
    /// In the time zone somebody named for the domain of the number.
    Named(TimeZone),
    /// At the offset from UTC its message was sent at. The clocks may change between the
    /// message and the day, so midnight may be an hour off there.
    Sent(Offset),
}

/// Returns whether its Source says `identifier` is no longer valid at `now`:
/// its `use` is `old`, or its `period`, whose dates are days in `zone`, ended.
#[must_use]
pub fn retired(identifier: &Identifier, now: Timestamp, zone: Option<&Zone>) -> bool {
    let end = identifier
        .period
        .as_ref()
        .and_then(|period| period.end.as_ref())
        .and_then(|end| end.value.as_deref());
    old(identifier) || end.is_some_and(|end| ended(end, now, zone))
}

/// Returns whether the `use` of `identifier` is `old`.
#[must_use]
pub fn old(identifier: &Identifier) -> bool {
    // NOTE: FHIR R4 identifier-use, `old`: "The identifier id no longer considered valid".
    let code = identifier.r#use.as_ref();
    code.and_then(|code| code.value.as_deref()) == Some("old")
}

/// Returns whether a period whose end is the FHIR `dateTime` `end` is over
/// at `now`.
#[must_use]
pub fn ended(end: &str, now: Timestamp, zone: Option<&Zone>) -> bool {
    over_from(end, zone, LATEST).is_some_and(|over| over <= now)
}

/// Returns the time zone the IANA name `name` stands for, such as `Europe/Amsterdam`,
/// `None` for a text that is none.
///
/// The names are those of the database this binary holds, so a server reads one name
/// alike wherever it runs, and a name is spelled as it is there.
#[must_use]
pub fn time_zone(name: &str) -> Option<TimeZone> {
    static ZONES: LazyLock<TimeZoneDatabase> = LazyLock::new(TimeZoneDatabase::bundled);
    let zone = ZONES.get(name).ok()?;
    (zone.iana_name() == Some(name)).then_some(zone)
}

/// How a first or a last day is read where it is not known when it begins or ends.
#[derive(Debug, Clone, Copy)]
struct Doubt {
    /// The offset from UTC of the place that decides when no zone is known.
    anywhere: Offset,
    /// What a change of the clocks may move midnight by, when only the offset of a
    /// message is known.
    clocks: SignedDuration,
}

/// A day begins no earlier than where it begins first on earth.
const EARLIEST: Doubt = Doubt {
    anywhere: tz::offset(14),
    clocks: SignedDuration::from_hours(-1),
};

/// A day ends no later than where it ends last on earth.
const LATEST: Doubt = Doubt {
    anywhere: tz::offset(-12),
    clocks: SignedDuration::from_hours(1),
};

/// Returns the first moment at which a period whose end is the FHIR `dateTime`
/// `end` is over, `None` for an end that is no date.
///
/// The end is inclusive to the precision it states (FHIR R4 `Period.end`). A date
/// is a day in `zone`. At the offset of a message, and without a zone, it is over when
/// that day has ended wherever it may be read, at [`LATEST`]: until then nobody can say
/// that it is, so the number goes on finding its holder. It may be over from [`EARLIEST`]
/// on. No specification governs this: our own design. A day its month does not have is
/// read as the month.
fn over_from(end: &str, zone: Option<&Zone>, doubt: Doubt) -> Option<Timestamp> {
    if let Ok(instant) = end.parse::<Timestamp>() {
        return instant.checked_add(SignedDuration::from_micros(1)).ok();
    }
    [end.len(), 7, 4].into_iter().find_map(|length| {
        let step = match length {
            4 => 1.year(),
            7 => 1.month(),
            10 => 1.day(),
            _ => return None,
        };
        let after = first_day(end.get(..length)?)?.checked_add(step).ok()?;
        midnight(after, zone, doubt)
    })
}

/// Returns the last day the stored end `end` names, `None` for one that is no date.
pub(crate) fn last_day(end: &str) -> Option<Date> {
    let day = |length: usize| first_day(end.get(..length)?);
    day(10)
        .or_else(|| day(7).map(Date::last_of_month))
        .or_else(|| day(4).map(Date::last_of_year))
}

/// Returns the first day of the FHIR `date` `date`, of a year, a month or a day.
fn first_day(date: &str) -> Option<Date> {
    let rest = match date.len() {
        4 => "-01-01",
        7 => "-01",
        10 => "",
        _ => return None,
    };
    format!("{date}{rest}").parse().ok()
}

/// Returns the first moment of `day` in `zone`, as far off as `doubt` reaches when that
/// is no [`Zone::Named`].
fn midnight(day: Date, zone: Option<&Zone>, doubt: Doubt) -> Option<Timestamp> {
    let first = |zone: TimeZone| Some(day.to_zoned_datetime(zone).ok()?.timestamp());
    match zone {
        None => first(TimeZone::fixed(doubt.anywhere)),
        Some(Zone::Named(named)) => first(named.clone()),
        Some(Zone::Sent(offset)) => first(TimeZone::fixed(*offset))?
            .checked_add(doubt.clocks)
            .ok(),
    }
}

/// Returns whether its Source says `identifier` is not valid yet at `now`: its
/// `period` [`begins_later`].
#[must_use]
pub fn early(identifier: &Identifier, now: Timestamp, zone: Option<&Zone>) -> bool {
    identifier
        .period
        .as_ref()
        .and_then(|period| period.start.as_ref())
        .and_then(|start| start.value.as_deref())
        .is_some_and(|start| begins_later(start, now, zone))
}

/// Returns whether a period whose start is the FHIR `dateTime` `start` has not
/// begun at `now`.
#[must_use]
pub fn begins_later(start: &str, now: Timestamp, zone: Option<&Zone>) -> bool {
    begins_from(start, zone).is_some_and(|begins| begins > now)
}

/// Returns the first moment of a period whose start is the FHIR `dateTime`
/// `start`, `None` for a start that is no date.
///
/// A date is a day in `zone`. At the offset of a message it begins as soon as that day
/// begins there in summer or in winter time, and without a zone as soon as it begins
/// anywhere: from then on it may be that the number is valid.
fn begins_from(start: &str, zone: Option<&Zone>) -> Option<Timestamp> {
    start
        .parse()
        .ok()
        .or_else(|| midnight(first_day(start)?, zone, EARLIEST))
}

/// The period a Source states an identifier is valid for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Validity {
    /// Its start and its end as they were stated, with a slash between them.
    pub period: String,
    /// Its first moment, `None` when it states no start.
    pub begins_from: Option<Timestamp>,
    /// The first moment at which it may be over, `None` when it states no end and when it
    /// is not known.
    pub doubt_from: Option<Timestamp>,
    /// The first moment at which it is over, `None` when it states no end.
    pub over_from: Option<Timestamp>,
}

impl Validity {
    /// Returns the validity `identifier` states, `None` when it states no start
    /// and no end. Its dates are days in `zone`.
    #[must_use]
    pub fn of(identifier: &Identifier, zone: Option<&Zone>) -> Option<Self> {
        let period = identifier.period.as_ref()?;
        let stated = |value: Option<&'_ DateTime>| {
            value
                .and_then(|value| value.value.clone())
                .filter(|text| !text.contains('/'))
                .unwrap_or_default()
        };
        let (start, end) = (stated(period.start.as_ref()), stated(period.end.as_ref()));
        (!start.is_empty() || !end.is_empty()).then(|| Self {
            period: format!("{start}/{end}"),
            begins_from: begins_from(&start, zone),
            doubt_from: over_from(&end, zone, EARLIEST),
            over_from: over_from(&end, zone, LATEST),
        })
    }
}

/// The end a Source states of the identifier a record is fed under.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Ending {
    /// Its start and its end as they were stated, with a slash between them.
    pub period: String,
    /// The first moment at which it may be valid, `None` when it states no start.
    pub begins_from: Option<Timestamp>,
    /// The first moment at which it may be over.
    pub doubt_from: Option<Timestamp>,
    /// The first moment at which it is over.
    pub over_from: Option<Timestamp>,
}

impl Ending {
    /// Returns what `identifier` states at `now`, its dates days in `zone`, `None` when
    /// it states no period and is not `old`.
    #[must_use]
    pub fn of(identifier: &Identifier, now: Timestamp, zone: Option<&Zone>) -> Option<Self> {
        let old = old(identifier);
        let Some(validity) = Validity::of(identifier, zone) else {
            return old.then(|| Self {
                period: String::from("/"),
                begins_from: None,
                doubt_from: Some(now),
                over_from: Some(now),
            });
        };
        let earlier = |moment: Option<Timestamp>| match moment {
            Some(moment) if !old => Some(moment),
            Some(moment) => Some(moment.min(now)),
            None => old.then_some(now),
        };
        Some(Self {
            doubt_from: earlier(validity.doubt_from),
            over_from: earlier(validity.over_from),
            begins_from: validity.begins_from,
            period: validity.period,
        })
    }

    /// Whether the identifier may be over at `now`.
    #[must_use]
    pub fn may_be_over(&self, now: Timestamp) -> bool {
        self.doubt_from.is_some_and(|from| from <= now)
    }
}

/// Returns the FHIR `Period` of the stored `period` of a [`Validity`].
#[must_use]
pub fn period(period: &str) -> Period {
    let (start, end) = period.split_once('/').unwrap_or_default();
    let stated = |text: &str| (!text.is_empty()).then(|| text.into());
    Period {
        start: stated(start),
        end: stated(end),
        ..Period::default()
    }
}

#[cfg(test)]
mod tests {
    use ferropix_testkit::synthetic::bsn;
    use fhir_types::r4::identifier::Identifier;
    use fhir_types::r4::period::Period;
    use jiff::tz::{self, TimeZone};

    use super::{Refused, Rule, Validity, Zone, early, period, retired, time_zone};

    const BSN: &str = "http://fhir.nl/fhir/NamingSystem/bsn";

    /// The zone of the cases that are about no zone.
    const UTC: Option<&Zone> = Some(&UTC_ZONE);
    static UTC_ZONE: Zone = Zone::Named(TimeZone::UTC);

    #[test]
    fn a_bsn_with_separators_reads_as_its_nine_digits() {
        let digits = bsn(0).unwrap().digits();
        let part = |from: usize, to: usize| -> String {
            digits.chars().skip(from).take(to - from).collect()
        };
        let spaced = format!("{} {}.{}", part(0, 3), part(3, 6), part(6, 9));
        let value = Rule::of(BSN).normalise(&spaced).unwrap();
        assert_eq!(digits, value.expose());
    }

    #[test]
    fn a_number_is_taken_as_its_source_states_it() {
        let digits = bsn(0).unwrap().digits();
        let last = digits.chars().last().unwrap().to_digit(10).unwrap();
        let head: String = digits.chars().take(8).collect();
        let mistyped = format!("{head}{}", (last + 1) % 10);
        for (raw, taken) in [
            (mistyped.as_str(), mistyped.as_str()),
            ("12345", "12345"),
            ("99999000x", "99999000x"),
            ("AB-1234567", "AB1234567"),
        ] {
            assert_eq!(taken, Rule::Bsn.normalise(raw).unwrap().expose());
        }
        assert_eq!(
            Err(Refused::Empty),
            Rule::of(BSN).normalise(" . ").map(|_| ())
        );
    }

    #[test]
    fn an_eight_digit_bsn_takes_back_its_leading_zero() {
        for raw in ["11222333", "11 222.333"] {
            assert_eq!("011222333", Rule::Bsn.normalise(raw).unwrap().expose());
        }
        assert_eq!(
            "1122233x",
            Rule::Bsn.normalise("1122233x").unwrap().expose()
        );
    }

    #[test]
    fn any_other_domain_trims_and_keeps_the_case() {
        let value = Rule::of("urn:oid:2.999.1.1")
            .normalise("  H-100001x ")
            .unwrap();
        assert_eq!("H-100001x", value.expose());
        assert_eq!(
            Err(Refused::Empty),
            Rule::Trimmed.normalise("   ").map(|_| ())
        );
    }

    fn at(instant: &str) -> jiff::Timestamp {
        instant.parse().expect("an instant")
    }

    fn ending(end: &str) -> Identifier {
        Identifier {
            period: Some(Period {
                end: Some(end.to_owned().into()),
                ..Period::default()
            }),
            ..Identifier::default()
        }
    }

    #[test]
    fn an_old_identifier_is_retired_and_another_use_is_not() {
        let now = at("2026-12-24T12:00:00Z");
        let used = |code: &str| Identifier {
            r#use: Some(code.to_owned().into()),
            ..Identifier::default()
        };
        assert!(retired(&used("old"), now, UTC));
        assert!(!retired(&used("official"), now, UTC));
        assert!(!retired(&Identifier::default(), now, UTC));
    }

    fn beginning(start: &str) -> Identifier {
        Identifier {
            period: Some(Period {
                start: Some(start.to_owned().into()),
                ..Period::default()
            }),
            ..Identifier::default()
        }
    }

    #[test]
    fn a_number_is_early_until_the_first_moment_of_its_start() {
        let now = at("2026-12-24T12:00:00Z");
        for later in ["2027", "2027-01", "2026-12-25", "2026-12-24T12:00:01Z"] {
            assert!(early(&beginning(later), now, UTC), "{later} has not begun");
        }
        for begun in ["2026", "2026-12", "2026-12-24", "2026-12-24T12:00:00Z"] {
            assert!(!early(&beginning(begun), now, UTC), "{begun} has begun");
        }
        assert!(!early(&Identifier::default(), now, UTC));
    }

    #[test]
    fn a_date_is_a_day_at_the_offset_of_its_message_with_an_hour_for_the_clocks() {
        let summer = Zone::Sent(tz::offset(2));
        let summer = Some(&summer);
        let last = ending("2026-12-31");
        assert!(!retired(&last, at("2026-12-31T22:59:59Z"), summer));
        assert!(retired(&last, at("2026-12-31T23:00:00Z"), summer));
        let first = beginning("2027-01-01");
        assert!(early(&first, at("2026-12-31T20:59:59Z"), summer));
        assert!(!early(&first, at("2026-12-31T21:00:00Z"), summer));
    }

    #[test]
    fn without_a_zone_a_number_is_valid_as_long_as_its_day_may_last_anywhere() {
        let last = ending("2026-12-31");
        assert!(!retired(&last, at("2027-01-01T11:59:59Z"), None));
        assert!(retired(&last, at("2027-01-01T12:00:00Z"), None));
        let first = beginning("2027-01-01");
        assert!(early(&first, at("2026-12-31T09:59:59Z"), None));
        assert!(!early(&first, at("2026-12-31T10:00:00Z"), None));
    }

    #[test]
    fn in_a_named_zone_two_numbers_change_at_one_moment_in_summer_and_in_winter() {
        let amsterdam = time_zone("Europe/Amsterdam")
            .map(Zone::Named)
            .expect("a zone");
        let sao_paulo = time_zone("America/Sao_Paulo")
            .map(Zone::Named)
            .expect("a zone");
        for (zone, last, first, change) in [
            (
                &amsterdam,
                "2026-12-31",
                "2027-01-01",
                "2026-12-31T23:00:00Z",
            ),
            (
                &amsterdam,
                "2026-06-30",
                "2026-07-01",
                "2026-06-30T22:00:00Z",
            ),
            // The clocks change on 25 October 2026, and in Brazil went from 00:00 to 01:00.
            (
                &amsterdam,
                "2026-10-24",
                "2026-10-25",
                "2026-10-24T22:00:00Z",
            ),
            (
                &amsterdam,
                "2026-10-25",
                "2026-10-26",
                "2026-10-25T23:00:00Z",
            ),
            (
                &sao_paulo,
                "2018-11-03",
                "2018-11-04",
                "2018-11-04T03:00:00Z",
            ),
        ] {
            let change = at(change);
            let before = change
                .checked_sub(jiff::SignedDuration::from_secs(1))
                .expect("an instant");
            let (last, first) = (ending(last), beginning(first));
            assert!(!retired(&last, before, Some(zone)) && early(&first, before, Some(zone)));
            assert!(retired(&last, change, Some(zone)) && !early(&first, change, Some(zone)));
        }
    }

    #[test]
    fn a_time_zone_is_named_as_the_iana_database_spells_it() {
        for name in ["Europe/Amsterdam", "America/Sao_Paulo", "UTC"] {
            assert_eq!(Some(name), time_zone(name).expect("a zone").iana_name());
        }
        for none in [
            "",
            "europe/amsterdam",
            "Amsterdam",
            "+01:00",
            "CET-1CEST",
            "Etc/Unknown",
        ] {
            assert_eq!(None, time_zone(none), "{none}");
        }
    }

    #[test]
    fn a_validity_keeps_the_period_as_it_was_stated() {
        let stated = ending("2026-12-31");
        let validity = Validity::of(&stated, UTC).unwrap();
        assert_eq!(Some(at("2027-01-01T00:00:00Z")), validity.over_from);
        assert_eq!(stated.period, Some(period(&validity.period)));
        assert_eq!(None, Validity::of(&Identifier::default(), UTC));
        for (end, over) in [
            ("2026", Some("2027-01-01T00:00:00Z")),
            ("2026-02-31", Some("2026-03-01T00:00:00Z")),
            ("9999-12-31", None),
            ("later", None),
        ] {
            let validity = Validity::of(&ending(end), UTC).unwrap();
            assert_eq!(over.map(at), validity.over_from, "{end}");
        }
    }

    #[test]
    fn a_period_ends_after_the_last_moment_its_end_states() {
        let now = at("2026-12-24T12:00:00Z");
        for over in [
            "2025",
            "2026-11",
            "2026-12-23",
            "2026-12-24T11:59:59Z",
            "2026-12-24T12:30:00+01:00",
        ] {
            assert!(retired(&ending(over), now, UTC), "{over} is over");
        }
        for open in [
            "2026",
            "2026-12",
            "2026-12-24",
            "2027-01-01",
            "2026-12-24T12:00:01Z",
        ] {
            assert!(!retired(&ending(open), now, UTC), "{open} is not over");
        }
    }
}
