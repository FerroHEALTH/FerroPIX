// SPDX-FileCopyrightText: Cadasto B.V.
// SPDX-License-Identifier: BUSL-1.1

//! A steward's display choices, kept in this browser.
//!
//! The console holds no store of its own, so the choices live in one
//! cookie that Laravel encrypts and signs on the `web` routes. They outlive
//! a sign-out, as a browser's settings do, and hold nothing about a patient
//! or a token. The theme stays with `@ferrohealth/ui`'s `ThemeProvider`,
//! which keeps it in the browser's local storage so the root view draws the
//! first paint in it, and the language stays in the session. No
//! specification governs this: our own design.

use laravel::cookie::Cookie;
use laravel::prelude::*;
use serde::{Deserialize, Serialize};

/// The cookie the choices live in.
pub const COOKIE: &str = "ferropix_preferences";

/// How dense lists are drawn.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, Enum)]
#[serde(rename_all = "lowercase")]
pub enum Density {
    /// Room around each row.
    #[default]
    Comfortable,
    /// More rows on a screen.
    Compact,
}

/// How a date is written.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, Enum)]
#[serde(rename_all = "lowercase")]
pub enum DateFormat {
    /// The month as a word, `18 Dec 2026`.
    #[default]
    Medium,
    /// ISO 8601, `2026-12-18`.
    Iso,
    /// Digits in the language's order, `18-12-2026`.
    Short,
}

/// The seconds a revealed identifier stays shown; the server caps a reveal
/// at 30.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(try_from = "u8", into = "u8")]
pub enum RevealSeconds {
    /// Ten seconds.
    Ten,
    /// Fifteen seconds.
    #[default]
    Fifteen,
    /// Thirty seconds.
    Thirty,
}

impl TryFrom<u8> for RevealSeconds {
    type Error = NotARevealTime;

    fn try_from(seconds: u8) -> Result<Self, Self::Error> {
        match seconds {
            10 => Ok(Self::Ten),
            15 => Ok(Self::Fifteen),
            30 => Ok(Self::Thirty),
            _ => Err(NotARevealTime),
        }
    }
}

impl From<RevealSeconds> for u8 {
    fn from(seconds: RevealSeconds) -> Self {
        match seconds {
            RevealSeconds::Ten => 10,
            RevealSeconds::Fifteen => 15,
            RevealSeconds::Thirty => 30,
        }
    }
}

/// A reveal time the console does not offer.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
#[error("a reveal is shown for 10, 15 or 30 seconds")]
pub struct NotARevealTime;

/// An IANA time zone name the bundled time zone database holds, such as
/// `Europe/Amsterdam`; the browser writes dates in it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Newtype)]
#[serde(try_from = "String", into = "String")]
pub struct TimeZoneName(String);

impl TryFrom<String> for TimeZoneName {
    type Error = UnknownTimeZone;

    fn try_from(name: String) -> Result<Self, Self::Error> {
        match jiff::tz::db().get(&name) {
            Ok(_) => Ok(Self(name)),
            Err(_) => Err(UnknownTimeZone),
        }
    }
}

impl From<TimeZoneName> for String {
    fn from(name: TimeZoneName) -> Self {
        name.0
    }
}

/// A time zone name the IANA time zone database does not hold.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
#[error("not a time zone of the IANA time zone database")]
pub struct UnknownTimeZone;

/// A steward's choices, each with its default.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default, deny_unknown_fields)]
pub struct Preferences {
    /// How dense lists are drawn.
    pub density: Density,
    /// How dates are written.
    pub date_format: DateFormat,
    /// The time zone dates are shown in, else the browser's.
    pub time_zone: Option<TimeZoneName>,
    /// Whether a single key, `?` or `G` then a letter, acts as a shortcut.
    pub single_key_shortcuts: bool,
    /// The seconds a revealed identifier stays shown.
    pub reveal_seconds: RevealSeconds,
}

impl Default for Preferences {
    fn default() -> Self {
        Self {
            density: Density::Comfortable,
            date_format: DateFormat::Medium,
            time_zone: None,
            single_key_shortcuts: true,
            reveal_seconds: RevealSeconds::Fifteen,
        }
    }
}

impl Preferences {
    /// The choices `request` carries, or the defaults.
    #[must_use]
    pub fn of(request: &Request) -> Self {
        // NOTE: an unreadable cookie keeps no choice: the browser may hold one this
        // build cannot read, or one that was altered, and the defaults are the answer.
        request
            .cookie(COOKIE)
            .and_then(|value| serde_json::from_str(&value).ok())
            .unwrap_or_default()
    }

    /// The cookie that keeps these choices, for 400 days.
    ///
    /// # Errors
    /// Fails when the choices do not encode, which a plain record of enums
    /// and strings never does.
    pub fn cookie(&self) -> Result<Cookie, serde_json::Error> {
        Ok(Cookie::new(COOKIE, serde_json::to_string(self)?).forever())
    }
}

#[cfg(test)]
mod tests {
    use super::{DateFormat, Density, Preferences, RevealSeconds, TimeZoneName};

    #[test]
    fn the_choices_read_back_as_they_were_written() {
        let chosen = Preferences {
            density: Density::Compact,
            date_format: DateFormat::Iso,
            time_zone: Some(
                TimeZoneName::try_from(String::from("Europe/Amsterdam")).expect("a zone"),
            ),
            single_key_shortcuts: false,
            reveal_seconds: RevealSeconds::Thirty,
        };
        let written = serde_json::to_string(&chosen).expect("encodes");
        assert!(written.contains(r#""revealSeconds":30"#), "{written}");
        assert_eq!(
            chosen,
            serde_json::from_str::<Preferences>(&written).expect("decodes"),
            "a cookie reads back as the choices it kept"
        );
    }

    #[test]
    fn an_unknown_field_zone_or_reveal_time_is_refused() {
        for cookie in [
            r#"{"colour":"red"}"#,
            r#"{"timeZone":"Mars/Olympus"}"#,
            r#"{"revealSeconds":60}"#,
        ] {
            assert!(
                serde_json::from_str::<Preferences>(cookie).is_err(),
                "{cookie} is no choice the console offers"
            );
        }
    }
}
