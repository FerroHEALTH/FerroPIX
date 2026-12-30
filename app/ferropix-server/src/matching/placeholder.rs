// SPDX-FileCopyrightText: Cadasto B.V.
// SPDX-License-Identifier: BUSL-1.1

//! The given names a patient has for want of one, such as "Baby girl", and what a message
//! changes beside them.
//!
//! No specification governs the rule: our own design.

use fhir_types::r4::human_name::HumanName;

use crate::matching::features::{self, Born, Changed, FeaturesError};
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

/// Returns `changed`, what `fed` changes of the patient `held`, with a name that either has
/// for want of one read as no given name.
///
/// To get a name of one's own is no change of it, and makes no other patient. To have none any
/// more is no proof of the same patient. Where both have one of their own, those are compared.
///
/// # Errors
/// Returns [`FeaturesError`] when `held` states more than features hold.
pub fn apart(changed: Changed, held: &Subject, fed: &Subject) -> Result<Changed, FeaturesError> {
    if held.placeholders.is_empty() && fed.placeholders.is_empty() {
        return Ok(changed);
    }
    let (was, is) = (Given::of(held), Given::of(fed));
    Ok(match (was.named, is.named) {
        (false, true) if was.wanting => Changed {
            given: false,
            another: false,
            ..changed
        },
        (true, false) if is.wanting => {
            let other = features::born_apart(held, fed);
            Changed {
                given: true,
                born: match changed.born {
                    Born::Kept if other => Born::Changed,
                    born => born,
                },
                another: other,
            }
        }
        (true, true) => features::changed(&features::encode(&was.own)?, &is.own, held.birth_month)?,
        _ => changed,
    })
}
