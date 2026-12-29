// SPDX-FileCopyrightText: Cadasto B.V.
// SPDX-License-Identifier: BUSL-1.1

//! Which parts of a patient a PID states, for an ITI-8 message, which changes
//! what it states and leaves the rest ([`crate::feed::change`]).

use ferrobridge_hl7v2::parse;
use fhir_types::r4::patient::{Patient, PatientDeceased, PatientMultipleBirth};

use crate::feed::change::{Part, Parts, Stated};

/// The part each PID field states on its own.
const PARTS: [(usize, Part); 18] = [
    (3, Part::Identifiers),
    (5, Part::Names),
    (6, Part::MothersMaidenName),
    (7, Part::BirthDate),
    (8, Part::Gender),
    (9, Part::Aliases),
    (11, Part::Addresses),
    (13, Part::HomeNumbers),
    (14, Part::OtherNumbers),
    (15, Part::Language),
    (16, Part::MaritalStatus),
    (17, Part::Religion),
    (23, Part::BirthPlace),
    (26, Part::Citizenship),
    (28, Part::Nationality),
    (35, Part::Animal),
    (39, Part::Citizenship),
    (40, Part::OtherNumbers),
];

/// The two pairs of fields that say one thing together, each the one that gives the
/// detail and the one that only says that there is one: the death and the multiple
/// birth.
const PAIRS: [(usize, usize); 2] = [(29, 30), (25, 24)];

/// Returns the field of each of `PAIRS` that holds a value `patient`, which `pid`
/// mapped to, has nothing of: a code the terminology server does not translate, or
/// an order that is no number.
#[must_use]
pub fn unread(pid: &parse::Segment, patient: &Patient) -> Vec<usize> {
    let read = [patient.deceased.is_some(), patient.multiple_birth.is_some()];
    PAIRS
        .into_iter()
        .zip(read)
        .filter(|(_, read)| !read)
        .filter_map(|((detail, flag), _)| {
            [detail, flag]
                .into_iter()
                .find(|field| pid.field(*field).is_some_and(parse::Field::is_valued))
        })
        .collect()
}

/// Returns what `pid` states of the patient it mapped to, `patient`, in an
/// event at `at`.
///
/// A field states its part when it holds a value or the null value `""`, and an
/// empty one leaves it unchanged (HL7 v2.4 §2.7). Two pairs of fields say one
/// thing together, the death (PID-29, PID-30) and the multiple birth (PID-25,
/// PID-24): the first gives its detail and so states the second, and a second
/// that says no states that there is no detail. No specification governs the
/// pairs: our own design, after the `segment-pid-to-patient` map, which reads
/// the second of each only without the first. A pair whose value is [`unread`] states
/// nothing, so what stood before it stays. PID-12, a part of the address that
/// HL7 v2.3 withdrew, goes with PID-11.
#[must_use]
pub fn stated(pid: &parse::Segment, patient: &Patient, at: Option<jiff::Timestamp>) -> Stated {
    let valued = |field: usize| pid.field(field).is_some_and(parse::Field::is_valued);
    let states = |field: usize| {
        pid.field(field)
            .is_some_and(|read| read.is_valued() || read.written().contains("\"\""))
    };
    let mut parts: Parts = PARTS
        .into_iter()
        .filter(|(field, _)| states(*field))
        .map(|(_, part)| part)
        .collect();
    let none = |flag: &fhir_types::r4::primitives::Boolean| flag.value == Some(false);
    let alive = matches!(&patient.deceased, Some(PatientDeceased::Boolean(flag)) if none(flag));
    let single =
        matches!(&patient.multiple_birth, Some(PatientMultipleBirth::Boolean(flag)) if none(flag));
    let unread = unread(pid, patient);
    let said = [
        ((Part::DeathTime, Part::Death), alive),
        ((Part::BirthOrder, Part::MultipleBirth), single),
    ];
    for ((detail, flag), ((detailed, flagged), denied)) in PAIRS.into_iter().zip(said) {
        if unread.contains(&detail) || unread.contains(&flag) {
            continue;
        }
        if states(detail) || denied {
            parts.insert(detailed);
        }
        if valued(detail) || states(flag) {
            parts.insert(flagged);
        }
    }
    Stated {
        parts,
        at,
        late: false,
        names: counted(pid, 5, &[9], patient.name.len()),
        home_numbers: counted(pid, 13, &[14, 40], patient.telecom.len()),
        dead: valued(29),
        multiple: valued(25),
    }
}

/// Returns how many of the `mapped` items came from the field `first`, whose
/// repetitions the maps place before those of `rest`; `None` when a repetition
/// was not mapped, so the items do not tell.
fn counted(pid: &parse::Segment, first: usize, rest: &[usize], mapped: usize) -> Option<u8> {
    let valued = |field: usize| {
        pid.field(field).map_or(0, |read| {
            read.repetitions()
                .iter()
                .filter(|repetition| repetition.is_valued())
                .count()
        })
    };
    let own = valued(first);
    let others: usize = rest.iter().copied().map(valued).sum();
    if own.saturating_add(others) == mapped {
        u8::try_from(own).ok()
    } else {
        None
    }
}

#[cfg(test)]
mod tests {
    use ferrobridge_hl7v2::decode::Charset;
    use ferrobridge_hl7v2::parse::Segment;
    use ferrobridge_hl7v2::parse::lex::lex;
    use fhir_types::r4::contact_point::ContactPoint;
    use fhir_types::r4::patient::{Patient, PatientDeceased};

    use super::{stated, unread};
    use crate::feed::change::Part;

    /// The PID whose fields after PID-6 are `fields`, each at its position.
    fn pid(fields: &[(usize, &str)]) -> Segment {
        let mut pid = vec![""; 40];
        for (position, text) in fields {
            pid[position - 1] = *text;
        }
        let text = format!(
            "MSH|^~\\&|ADT|EAST|PIX|NORTH|20261025100000||ADT^A08^ADT_A01|M-1|P|2.5\rPID|{}\r",
            pid.join("|")
        );
        let lexed = lex(&text, Charset::Ascii).expect("the message lexes");
        lexed.message.segments().get(1).expect("a PID").clone()
    }

    /// The parts `fields` state of `patient`, of the death's and the lists'.
    fn parts(fields: &[(usize, &str)], patient: &Patient) -> Vec<Part> {
        let stated = stated(&pid(fields), patient, None);
        [
            Part::BirthDate,
            Part::DeathTime,
            Part::Death,
            Part::HomeNumbers,
            Part::OtherNumbers,
        ]
        .into_iter()
        .filter(|part| stated.parts.has(*part))
        .collect()
    }

    #[test]
    fn a_value_and_the_null_value_state_a_part_and_an_empty_field_does_not() {
        let nobody = Patient::default();
        assert_eq!(vec![Part::BirthDate], parts(&[(7, "19610412")], &nobody));
        assert_eq!(vec![Part::BirthDate], parts(&[(7, "\"\"")], &nobody));
        assert_eq!(Vec::<Part>::new(), parts(&[(8, "F")], &nobody));
        assert_eq!(Vec::<Part>::new(), parts(&[(13, "^~^")], &nobody));
    }

    #[test]
    fn the_time_of_a_death_states_it_and_its_denial_states_no_time() {
        let deceased = |deceased| Patient {
            deceased: Some(deceased),
            ..Patient::default()
        };
        let both = vec![Part::DeathTime, Part::Death];
        let died = deceased(PatientDeceased::DateTime("2026-12-20".into()));
        assert_eq!(both, parts(&[(29, "20261220")], &died));
        let denied = deceased(PatientDeceased::Boolean(false.into()));
        assert_eq!(both, parts(&[(30, "N")], &denied));
        let confirmed = deceased(PatientDeceased::Boolean(true.into()));
        assert_eq!(vec![Part::Death], parts(&[(30, "Y")], &confirmed));
        let nobody = Patient::default();
        assert_eq!(vec![Part::DeathTime], parts(&[(29, "\"\"")], &nobody));
    }

    #[test]
    fn a_death_or_a_birth_order_that_is_not_read_states_nothing_and_is_named() {
        let nobody = Patient::default();
        for (fields, field) in [
            (vec![(30, "J")], 30),
            (vec![(29, "\"\""), (30, "J")], 30),
            (vec![(24, "J")], 24),
            (vec![(25, "first"), (24, "Y")], 25),
        ] {
            assert_eq!(vec![field], unread(&pid(&fields), &nobody), "{fields:?}");
            let parts = stated(&pid(&fields), &nobody, None).parts;
            for part in [
                Part::DeathTime,
                Part::Death,
                Part::BirthOrder,
                Part::MultipleBirth,
            ] {
                assert!(!parts.has(part), "{part:?} of {fields:?}");
            }
        }
        for fields in [vec![], vec![(30, "\"\"")], vec![(8, "F")]] {
            assert!(unread(&pid(&fields), &nobody).is_empty(), "{fields:?}");
        }
    }

    #[test]
    fn a_list_tells_its_fields_apart_only_when_each_repetition_was_mapped() {
        let numbers = |count: usize| Patient {
            telecom: vec![ContactPoint::default(); count],
            ..Patient::default()
        };
        let fields = [(13, "+31600000001~+31600000002"), (14, "+31600000003")];
        let split = stated(&pid(&fields), &numbers(3), None);
        assert_eq!(Some(2), split.home_numbers);
        let lost = stated(&pid(&fields), &numbers(2), None);
        assert_eq!(None, lost.home_numbers);
        assert_eq!(
            vec![Part::HomeNumbers, Part::OtherNumbers],
            parts(&fields, &numbers(3))
        );
    }
}
