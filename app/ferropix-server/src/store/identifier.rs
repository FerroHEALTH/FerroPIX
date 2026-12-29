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

use fhir_types::r4::identifier::Identifier;
use fhir_types::r4::period::Period;
use fhir_types::r4::primitives::DateTime;
use jiff::civil::Date;
use jiff::tz::TimeZone;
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

/// Returns whether its Source says `identifier` is no longer valid at `now`:
/// its `use` is `old`, or its `period` ended.
#[must_use]
pub fn retired(identifier: &Identifier, now: Timestamp) -> bool {
    // NOTE: FHIR R4 identifier-use, `old`: "The identifier id no longer considered valid".
    let old = identifier
        .r#use
        .as_ref()
        .is_some_and(|code| code.value.as_deref() == Some("old"));
    let end = identifier
        .period
        .as_ref()
        .and_then(|period| period.end.as_ref())
        .and_then(|end| end.value.as_deref());
    old || end.is_some_and(|end| ended(end, now))
}

/// Returns whether a period whose end is the FHIR `dateTime` `end` is over
/// at `now`.
#[must_use]
pub fn ended(end: &str, now: Timestamp) -> bool {
    over_from(end).is_some_and(|over| over <= now)
}

/// Returns the first moment at which a period whose end is the FHIR `dateTime`
/// `end` is over, `None` for an end that is no date.
///
/// The end is inclusive to the precision it states (FHIR R4
/// `Period.end`), and a date is read in UTC, since it states no zone. A day
/// its month does not have is read as the month.
fn over_from(end: &str) -> Option<Timestamp> {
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
        midnight(first_day(end.get(..length)?)?.checked_add(step).ok()?)
    })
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

/// Returns the moment `day` begins in UTC.
fn midnight(day: Date) -> Option<Timestamp> {
    TimeZone::UTC.to_timestamp(day.at(0, 0, 0, 0)).ok()
}

/// How long before UTC a day begins where it begins first.
///
/// A start that states no zone may be meant there, and a number given out in the
/// first hours of its first day is not to be lost.
const FIRST_ZONE: SignedDuration = SignedDuration::from_hours(14);

/// Returns whether its Source says `identifier` is not valid yet at `now`: its
/// `period` [`begins_later`].
#[must_use]
pub fn early(identifier: &Identifier, now: Timestamp) -> bool {
    identifier
        .period
        .as_ref()
        .and_then(|period| period.start.as_ref())
        .and_then(|start| start.value.as_deref())
        .is_some_and(|start| begins_later(start, now))
}

/// Returns whether a period whose start is the FHIR `dateTime` `start` has begun
/// nowhere on earth at `now`.
#[must_use]
pub fn begins_later(start: &str, now: Timestamp) -> bool {
    let begins = start
        .parse::<Timestamp>()
        .ok()
        .or_else(|| midnight(first_day(start)?));
    let begun = now.checked_add(FIRST_ZONE).unwrap_or(now);
    begins.is_some_and(|begins| begins > begun)
}

/// The period a Source states an identifier is valid for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Validity {
    /// Its start and its end as they were stated, with a slash between them.
    pub period: String,
    /// The first moment at which it is over, `None` when it states no end.
    pub over_from: Option<Timestamp>,
}

impl Validity {
    /// Returns the validity `identifier` states, `None` when it states no start
    /// and no end.
    #[must_use]
    pub fn of(identifier: &Identifier) -> Option<Self> {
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
            over_from: over_from(&end),
        })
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

    use super::{Refused, Rule, Validity, early, period, retired};

    const BSN: &str = "http://fhir.nl/fhir/NamingSystem/bsn";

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
        assert!(retired(&used("old"), now));
        assert!(!retired(&used("official"), now));
        assert!(!retired(&Identifier::default(), now));
    }

    #[test]
    fn a_number_that_begins_nowhere_yet_is_early() {
        let now = at("2026-12-24T12:00:00Z");
        let beginning = |start: &str| Identifier {
            period: Some(Period {
                start: Some(start.to_owned().into()),
                ..Period::default()
            }),
            ..Identifier::default()
        };
        for later in ["2027", "2027-01", "2026-12-26", "2026-12-25T02:00:01Z"] {
            assert!(early(&beginning(later), now), "{later} has not begun");
        }
        for begun in ["2026", "2026-12-24", "2026-12-25", "2026-12-24T12:00:05Z"] {
            assert!(
                !early(&beginning(begun), now),
                "{begun} has begun somewhere"
            );
        }
        assert!(!early(&Identifier::default(), now));
    }

    #[test]
    fn a_validity_keeps_the_period_as_it_was_stated() {
        let stated = ending("2026-12-31");
        let validity = Validity::of(&stated).unwrap();
        assert_eq!(Some(at("2027-01-01T00:00:00Z")), validity.over_from);
        assert_eq!(stated.period, Some(period(&validity.period)));
        assert_eq!(None, Validity::of(&Identifier::default()));
        for (end, over) in [
            ("2026", Some("2027-01-01T00:00:00Z")),
            ("2026-02-31", Some("2026-03-01T00:00:00Z")),
            ("9999-12-31", None),
            ("later", None),
        ] {
            let validity = Validity::of(&ending(end)).unwrap();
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
            assert!(retired(&ending(over), now), "{over} is over");
        }
        for open in [
            "2026",
            "2026-12",
            "2026-12-24",
            "2027-01-01",
            "2026-12-24T12:00:01Z",
        ] {
            assert!(!retired(&ending(open), now), "{open} is not over");
        }
    }
}
