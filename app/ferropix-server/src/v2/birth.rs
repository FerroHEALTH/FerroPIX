// SPDX-FileCopyrightText: Cadasto B.V.
// SPDX-License-Identifier: BUSL-1.1

//! The multiple birth a PID states in PID-24 beside a PID-25 that is no order, and a
//! birth or a sex it states that is not read.

use ferrobridge_hl7v2::map::terminology::Terminology;
use ferrobridge_hl7v2::parse::{self, Parsed};
use fhir_types::codec::{Json as _, Object, Path, Value};
use fhir_types::r4::patient::Patient;

use crate::feed::change::Part;
use crate::feed::coded::is_gender;
use crate::matching::unread;
use crate::v2::pid::{PidError, mapped};

/// Whether PID-25 of the PID at `index` is empty, or is an order `patient`, which the
/// PID mapped to, holds as one ([`Part::read_in`]).
pub(super) fn ordered(parsed: &Parsed, index: usize, patient: &Object) -> bool {
    let pid = parsed.message().segments().get(index);
    let sent = pid.and_then(|pid| pid.field(25));
    !sent.is_some_and(parse::Field::is_valued)
        || Patient::from_json(patient, &mut Path::root("Patient"))
            .is_ok_and(|read| Part::BirthOrder.read_in(&read))
}

/// Whether `patient` holds the order 1, which some Sources send for every child, also one
/// of whom PID-24 says that there was no multiple birth (#1370).
pub(super) fn is_first(patient: &Object) -> bool {
    matches!(patient.get("multipleBirthInteger"), Some(Value::Number(order)) if order.as_i64() == Some(1))
}

/// Puts in `patient`, which the PID at `index` mapped to, that a sex (PID-8) or a
/// multiple birth (PID-24, PID-25) was stated and is not read ([`unread`]).
pub(super) fn keep_unread(parsed: &Parsed, index: usize, patient: &mut Object) {
    let pid = parsed.message().segments().get(index);
    let valued = |field| {
        pid.and_then(|pid| pid.field(field))
            .is_some_and(parse::Field::is_valued)
    };
    let gender = patient.get("gender").and_then(Value::as_str);
    if valued(8) && !gender.is_some_and(is_gender) {
        patient.remove("gender");
        patient.insert(String::from("_gender"), unread::element());
    }
    let read = ["multipleBirthInteger", "multipleBirthBoolean"]
        .into_iter()
        .any(|member| patient.get(member).is_some());
    if (valued(24) || valued(25)) && !read {
        patient.insert(String::from("_multipleBirthBoolean"), unread::element());
    }
}

/// Returns the `multipleBirthBoolean` that PID-24 of the PID at `index` alone maps to,
/// `None` when it is empty or its code is not translated.
///
/// The map reads PID-24 only without a PID-25. Beside one that is no order PID-24 still
/// says whether there was a multiple birth, which keeps two children apart, and its no
/// beside an order of 1 says that the 1 names no twin ([`is_first`]): our own design.
pub(super) async fn several(
    parsed: &Parsed,
    index: usize,
    terminology: &Terminology,
) -> Result<Option<Value>, PidError> {
    let pid = parsed.message().segments().get(index);
    let fields = pid.map_or(0, |pid| pid.fields().len());
    if !pid
        .and_then(|pid| pid.field(24))
        .is_some_and(parse::Field::is_valued)
    {
        return Ok(None);
    }
    let at = parsed.location(index);
    let others: Vec<_> = (1..=fields)
        .filter(|field| *field != 24)
        .map(|field| at.clone().with_field(field))
        .collect();
    let alone = parsed.clone().without(&others);
    let mapped = mapped(&alone, index, terminology).await?;
    let built = mapped.resource().map(|built| &built.resource);
    Ok(built.and_then(|patient| patient.get("multipleBirthBoolean").cloned()))
}
