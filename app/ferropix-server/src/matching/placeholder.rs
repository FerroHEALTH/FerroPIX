// SPDX-FileCopyrightText: Cadasto B.V.
// SPDX-License-Identifier: BUSL-1.1

//! The given names a patient has for want of one, such as "Baby girl", and what a message
//! changes beside them.
//!
//! No specification governs the rule: our own design.

use fhir_types::r4::human_name::HumanName;

use crate::matching::features::{self, Another, Born, Changed, FeaturesError};
use crate::matching::subject::Subject;

/// Whether `name` is one its bearer has for want of a name of their own: `temp` is given at
/// birth or in an emergency, and `anonymous` hides who it is.
// NOTE: FHIR R4 NameUse (https://hl7.org/fhir/R4/valueset-name-use.html); the HL7 v2-to-FHIR
// guide maps TEMP and NAV of table 0200 to the first and MSK to the second.
pub(super) fn is_one(name: &HumanName) -> bool {
    let named = name.r#use.as_ref().and_then(|code| code.value.as_deref());
    matches!(named, Some("temp" | "anonymous"))
}

/// The given names of a subject, by whether they are its own.
struct Given {
    /// The subject with its own given names alone.
    own: Subject,
    /// Whether it has one of its own.
    named: bool,
    /// Whether it has one for want of it.
    wanting: bool,
}

impl Given {
    /// Reads those of `subject`.
    fn of(subject: &Subject) -> Self {
        let mut own = subject.clone();
        let mut wanting = false;
        for place in &subject.placeholders {
            if let Some(name) = own.names.get_mut(*place) {
                wanting |= !name.given.is_empty();
                name.given.clear();
            }
        }
        Self {
            named: own.names.iter().any(|name| !name.given.is_empty()),
            own,
            wanting,
        }
    }
}

/// Whether `fed`, who has a name of their own, is another patient than `held`, who has none, by
/// what their features say (`another`): two born at nearly the same time (`Birth::near`) can be
/// one, and two who state different sexes never are, since twins are born on one day. Of two
/// adults, a date of the first that can be an estimate (`Birth::estimated`) is told apart.
fn other(held: &Subject, fed: &Subject, another: bool) -> Another {
    let near = held.birth.zip(fed.birth);
    let sexes = held.gender.as_ref().zip(fed.gender.as_ref());
    let near = near.is_some_and(|(was, is)| was.near(is));
    if sexes.is_some_and(|(was, is)| was != is) {
        return Another::Unnamed;
    }
    if !another || near {
        return Another::No;
    }
    let now = jiff::Timestamp::now();
    let dates = held.birth.zip(fed.birth);
    let estimated =
        dates.is_some_and(|(was, is)| was.estimated() && was.adult_at(now) && is.adult_at(now));
    if estimated {
        Another::Estimated
    } else {
        Another::Unnamed
    }
}

/// Returns `changed`, what `fed` changes of the patient `held`, with a name that either has
/// for want of one read as no given name.
///
/// Whoever gets a name of their own may be the patient held (`other`), and it is told as a
/// change of the name. To have none any more is no proof of the same patient. Where neither
/// has one, another birth date is told. Where both have one of their own, those are compared.
///
/// # Errors
/// Returns [`FeaturesError`] when `held` states more than features hold.
pub fn apart(changed: Changed, held: &Subject, fed: &Subject) -> Result<Changed, FeaturesError> {
    if held.placeholders.is_empty() && fed.placeholders.is_empty() {
        return Ok(changed);
    }
    let (was, is) = (Given::of(held), Given::of(fed));
    let apart = features::born_apart(held, fed);
    let born = match changed.born {
        Born::Kept if apart => Born::Changed,
        born => born,
    };
    Ok(match (was.named, is.named) {
        (false, true) if was.wanting => Changed {
            given: true,
            another: other(held, fed, changed.another != Another::No),
            born,
            differs: apart,
        },
        (true, false) if is.wanting => Changed {
            given: true,
            born,
            another: if apart { Another::Yes } else { Another::No },
            differs: apart,
        },
        // One stand-in is given to many, so another date is told; it can be an estimate put right.
        (false, false) if was.wanting && is.wanting => Changed {
            born,
            differs: apart,
            ..changed
        },
        (true, true) => features::changed(&features::encode(&was.own)?, &is.own, held.birth_month)?,
        _ => changed,
    })
}
