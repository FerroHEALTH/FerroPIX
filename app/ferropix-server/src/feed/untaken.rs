// SPDX-FileCopyrightText: Cadasto B.V.
// SPDX-License-Identifier: BUSL-1.1

//! The identifiers of an applied message that do not find its patient, which
//! each face tells its Source (`docs/architecture.md` §4.3).
//!
//! PIXm 3.1.0 §2:3.104.4, PMIR 1.6.0 §2:3.93.4 and ITI TF-2 §3.8.4 have no rule
//! for an identifier the Manager does not keep: telling the Source is our own
//! design. An identifier is named by its place in the message, never its value.

use fhir_types::r4::patient::Patient;
use jiff::civil::Date;
use jiff::tz::Offset;

use crate::config::section::domain::DomainKind;
use crate::feed::gained::Declined;
use crate::feed::{Action, Applied};
use crate::store::identifier::{Rule, Zone, early, retired};
use crate::store::record::{Domain, Domains, in_use};
use crate::store::seal::Sealer;

/// An identifier as its message lists it. `Debug` shows neither its value nor its
/// system, which a sender may have put a number in.
pub struct Listed<'a> {
    /// The system of its domain, `None` when it names none.
    pub system: Option<&'a str>,
    /// Its value.
    pub value: Option<&'a str>,
    /// Whether its Source says it is no longer valid.
    pub over: bool,
    /// Whether its Source says it is not valid yet.
    pub early: bool,
}

impl std::fmt::Debug for Listed<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Listed")
            .field("over", &self.over)
            .field("early", &self.early)
            .finish_non_exhaustive()
    }
}

/// The identifiers a message fed on their own. `Debug` shows no value.
pub struct Fed<'a> {
    /// The system of their domain.
    pub system: &'a str,
    /// The one of an add or revise, both of a merge.
    pub values: &'a [&'a str],
}

impl std::fmt::Debug for Fed<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Fed")
            .field("system", &self.system)
            .finish_non_exhaustive()
    }
}

/// Why an identifier does not find the patient.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Why {
    /// It has no system or no value.
    Unnamed,
    /// Its system names no domain in use.
    UnknownDomain,
    /// It is of the domain fed and not the one fed.
    NotFed,
    /// Its Source says it is no longer valid.
    Over,
    /// It is the one the message feeds, and its Source says it is no longer valid.
    Ended,
    /// It is the one the message feeds, and a later message stated another period of it.
    Older,
    /// It is the one the message feeds, and its period ended before the first day held of it.
    Before,
    /// It is the one the message feeds, a period of it is held of which the time is not known,
    /// and a later message did not repeat the one stated here.
    Unordered,
    /// It is the one the message feeds, which took its last day away and is not known to be the
    /// later one.
    Lifted,
    /// It is the one the message feeds, which stated another last day than this one, which was
    /// held, and is not known to be the later one.
    Replaced(Date),
    /// It is the one the message feeds, which states another period of it than the one held and is
    /// taken as known ([`crate::feed::known`]).
    KnownDays,
    /// The message is taken as known, and it is not held as the message states it.
    Known,
    /// It is the one the message feeds, another patient had it before, and the message
    /// began a new patient.
    PassedOn,
    /// Its Source says it is not valid yet, and a merge gives none that is not.
    Early,
    /// The surviving patient of a merge did not take it.
    Declined,
    /// A merge gave it to the patient, and the message leaves it out.
    Dropped,
}

/// An identifier that does not find the patient.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Untaken {
    /// Its place in the list of the message, from `0`, `None` for those the
    /// message does not list, which one entry stands for.
    pub place: Option<usize>,
    /// Why.
    pub why: Why,
}

/// Returns the identifiers of `patient` as its message, which did `applied`, lists
/// them.
pub fn listed<'a>(patient: &'a Patient, applied: &Applied) -> impl Iterator<Item = Listed<'a>> {
    let now = jiff::Timestamp::now();
    patient.identifier.iter().map(move |identifier| {
        let system = identifier.system.as_ref().and_then(|s| s.value.as_deref());
        let zone = zone(applied, system, None);
        Listed {
            system,
            value: identifier.value.as_ref().and_then(|v| v.value.as_deref()),
            over: retired(identifier, now, zone.as_ref()),
            early: early(identifier, now, zone.as_ref()),
        }
    })
}

/// Returns the zone the dates of an identifier of `system` were read in, `sent` being
/// the offset the message names.
#[must_use]
pub fn zone(applied: &Applied, system: Option<&str>, sent: Option<Offset>) -> Option<Zone> {
    let domains = applied.domains.as_ref()?;
    in_use(&domains.list, system?)?.zone(sent)
}

/// Returns those of `listed`, the identifiers of a message that fed `fed` and
/// did `applied`, that do not find the patient, and then one entry for those a
/// merge named or gave that the message does not list.
pub fn untaken<'a>(
    applied: &Applied,
    keys: &Sealer,
    fed: &Fed<'_>,
    listed: impl Iterator<Item = Listed<'a>>,
) -> Vec<Untaken> {
    let Some(domains) = &applied.domains else {
        return Vec::new();
    };
    let merge = applied.action == Action::ResolveDuplicate;
    let refused = if applied.known.is_some() {
        Why::Known
    } else {
        Why::Declined
    };
    let mut unlisted = applied.declined.clone();
    let mut untaken = Vec::new();
    let (mut own, mut valid) = (None, false);
    for (place, identifier) in listed.enumerate() {
        if identifier.is_fed_by(fed) {
            own = own.or(Some(place));
            valid |= !identifier.over;
        }
        let declined = !applied.declined.is_empty()
            && key(domains, keys, &identifier).is_some_and(|key| {
                unlisted.retain(|other| *other != key);
                applied.declined.contains(&key)
            });
        let declined = declined.then_some(refused);
        if let Some(why) = judged(domains, &identifier, fed, merge, declined) {
            untaken.push(Untaken {
                place: Some(place),
                why,
            });
        }
    }
    if valid {
        // A renewed identifier is listed with the period it had too.
        untaken.retain(|untaken| untaken.why != Why::Ended);
    }
    if matches!(
        applied.period,
        Some(Why::Older | Why::Before | Why::Unordered | Why::KnownDays)
    ) {
        untaken.retain(|untaken| untaken.why != Why::Ended);
    }
    if let Some(why) = applied.period {
        untaken.push(Untaken { place: own, why });
    }
    if applied.passed_on {
        untaken.push(Untaken {
            place: own,
            why: Why::PassedOn,
        });
    }
    if !unlisted.is_empty() {
        untaken.push(Untaken {
            place: None,
            why: if merge { Why::Declined } else { Why::Dropped },
        });
    }
    untaken
}

impl Listed<'_> {
    /// Whether it is one the message `fed`.
    fn is_fed_by(&self, fed: &Fed<'_>) -> bool {
        self.system == Some(fed.system)
            && self
                .value
                .is_some_and(|value| fed.values.iter().any(|own| same(fed.system, own, value)))
    }
}

/// Returns why `identifier` does not find the patient, `None` when it does or
/// when it can once the Source of its `local` domain feeds it and the two records
/// are linked.
fn judged(
    domains: &Domains,
    identifier: &Listed<'_>,
    fed: &Fed<'_>,
    merge: bool,
    declined: Option<Why>,
) -> Option<Why> {
    let (Some(system), Some(_)) = (identifier.system, identifier.value) else {
        return Some(Why::Unnamed);
    };
    let Some(domain) = in_use(&domains.list, system) else {
        return Some(Why::UnknownDomain);
    };
    let found = domain.kind == DomainKind::Authoritative;
    if system == fed.system {
        if identifier.is_fed_by(fed) {
            return (found && identifier.over).then_some(Why::Ended);
        }
        if merge || !found {
            return Some(Why::NotFed);
        }
    }
    if found && identifier.over {
        return Some(Why::Over);
    }
    if merge && found && identifier.early {
        return Some(Why::Early);
    }
    declined
}

/// Whether `one` and `other` are the same value of the domain `system`.
fn same(system: &str, one: &str, other: &str) -> bool {
    let normalised = |value| Rule::of(system).normalise(value).ok();
    one == other
        || normalised(one)
            .zip(normalised(other))
            .is_some_and(|(one, other)| one.expose() == other.expose())
}

/// The domain and the HMAC of `identifier`, `None` when no domain in use holds
/// it.
fn key(domains: &Domains, keys: &Sealer, identifier: &Listed<'_>) -> Option<Declined> {
    let domain: &Domain = in_use(&domains.list, identifier.system?)?;
    // NOTE: no specification governs this: our own design; a value the rule refuses was refused
    // with its message, so one that does not read here was declined by nobody.
    let value = Rule::of(&domain.system).normalise(identifier.value?).ok()?;
    Some((domain.id, keys.hmac(domain.id.uuid(), &value)))
}
