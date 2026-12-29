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

/// A PID field and the part it states.
type Stating = (usize, Part);

/// The two pairs of fields that say one thing together, each the one that gives the
/// detail and the one that only says that there is one: the death and the multiple
/// birth.
const PAIRS: [(Stating, Stating); 2] = [
    ((29, Part::DeathTime), (30, Part::Death)),
    ((25, Part::BirthOrder), (24, Part::MultipleBirth)),
];

/// Whether the field at `position` of `pid` holds a value.
fn valued(pid: &parse::Segment, position: usize) -> bool {
    pid.field(position).is_some_and(parse::Field::is_valued)
}

/// Whether the field at `position` of `pid` holds the null value `""` and no other.
fn deleted(pid: &parse::Segment, position: usize) -> bool {
    pid.field(position)
        .is_some_and(|field| !field.is_valued() && field.written().contains("\"\""))
}

/// Whether PID-25 of `pid` is the order 1 of a patient of no multiple birth, which says
/// nothing beside it: a single child is the first.
fn first_of_one(pid: &parse::Segment, patient: &Patient) -> bool {
    let single = matches!(&patient.multiple_birth,
        Some(PatientMultipleBirth::Boolean(flag)) if flag.value == Some(false));
    single && pid.text(25).and_then(|order| order.trim().parse().ok()) == Some(1_u8)
}

/// Returns each field of `pid` whose value is not read, in order.
///
/// `patient`, which `pid` mapped to, has nothing of it ([`Part::read_in`]): a code the
/// terminology server does not translate, or an order that is no number from one.
/// The second field of a pair is not read beside a first one that is, so nothing is
/// said of it then. Nor is an order of 1 lost beside a birth that was no multiple one.
#[must_use]
pub fn unread(pid: &parse::Segment, patient: &Patient) -> Vec<usize> {
    let lost = |(field, part): Stating| valued(pid, field) && !part.read_in(patient);
    let mut unread: Vec<usize> = PARTS
        .into_iter()
        .filter(|field| lost(*field))
        .map(|(field, _)| field)
        .collect();
    for (detail, flag) in PAIRS {
        if detail.1.read_in(patient) || (detail.0 == 25 && first_of_one(pid, patient)) {
            continue;
        }
        unread.extend(
            [detail, flag]
                .into_iter()
                .filter(|field| lost(*field))
                .map(|(field, _)| field),
        );
    }
    unread.sort_unstable();
    unread
}

/// Returns what `pid` states of the patient it mapped to, `patient`, in an
/// event at `at`.
///
/// A field states its part when it holds a value or the null value `""`, and an
/// empty one leaves it unchanged (HL7 v2.4 §2.7). A field whose value is [`unread`]
/// states nothing, so what stood before it stays; a sex and a multiple birth that are
/// not read are named as such ([`crate::matching::unread`]), since the matching has to
/// know. An order that is not read also states that the one before it no longer holds:
/// it may be what the Source corrects, and a second twin kept under the order of the
/// first would join the first. Two pairs of fields say one
/// thing together, the death (PID-29, PID-30) and the multiple birth (PID-25,
/// PID-24): the first gives its detail and so states the second, and a second
/// that says no states that there is no detail. Each field of a pair is judged by
/// itself, so a `""` deletes its own part whatever the other holds. No specification
/// governs the pairs: our own design, after the `segment-pid-to-patient` map, which
/// reads the second of each only without the first. PID-12, a part of the address that
/// HL7 v2.3 withdrew, goes with PID-11.
#[must_use]
pub fn stated(pid: &parse::Segment, patient: &Patient, at: Option<jiff::Timestamp>) -> Stated {
    let read = |(field, part): Stating| valued(pid, field) && part.read_in(patient);
    let mut parts: Parts = PARTS
        .into_iter()
        .filter(|(field, part)| deleted(pid, *field) || read((*field, *part)))
        .map(|(_, part)| part)
        .collect();
    let none = |flag: &fhir_types::r4::primitives::Boolean| flag.value == Some(false);
    let alive = matches!(&patient.deceased, Some(PatientDeceased::Boolean(flag)) if none(flag));
    let single =
        matches!(&patient.multiple_birth, Some(PatientMultipleBirth::Boolean(flag)) if none(flag));
    let in_doubt = |(field, part): Stating| {
        matches!(part, Part::BirthOrder) && valued(pid, field) && !part.read_in(patient)
    };
    for ((detail, flag), denied) in PAIRS.into_iter().zip([alive, single]) {
        if deleted(pid, detail.0) || read(detail) || denied || in_doubt(detail) {
            parts.insert(detail.1);
        }
        if deleted(pid, flag.0) || read(detail) || read(flag) {
            parts.insert(flag.1);
        }
    }
    let [(time, _), (order, flag)] = PAIRS;
    let gender = (8, Part::Gender);
    if valued(pid, gender.0) && !read(gender) {
        parts.insert(Part::UnreadGender);
    }
    if [order, flag].iter().any(|(field, _)| valued(pid, *field)) && !read(order) && !read(flag) {
        parts.insert(Part::UnreadBirth);
    }
    Stated {
        parts,
        at,
        late: false,
        names: counted(pid, 5, &[9], patient.name.len()),
        home_numbers: counted(pid, 13, &[14, 40], patient.telecom.len()),
        dead: read(time),
        multiple: read(order),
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
    use fhir_types::r4::patient::{Patient, PatientDeceased, PatientMultipleBirth};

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
        assert_eq!(Vec::<Part>::new(), parts(&[(6, "Proefsma")], &nobody));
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

    /// Every part of the death and of the multiple birth, and the sex.
    const CODED: [Part; 7] = [
        Part::Gender,
        Part::DeathTime,
        Part::Death,
        Part::BirthOrder,
        Part::MultipleBirth,
        Part::UnreadBirth,
        Part::UnreadGender,
    ];

    /// Holds that `fields`, which mapped to `patient`, state of `CODED` the parts
    /// `said` and leave the fields `told` unread.
    fn holds(fields: &[(usize, &str)], patient: &Patient, said: &[Part], told: &[usize]) {
        let pid = pid(fields);
        assert_eq!(told, unread(&pid, patient), "{fields:?}");
        let parts = stated(&pid, patient, None).parts;
        let stated: Vec<Part> = CODED.into_iter().filter(|part| parts.has(*part)).collect();
        assert_eq!(said, stated, "{fields:?}");
    }

    /// A patient of whom `several` says whether they are one of a multiple birth.
    fn born(several: bool) -> Patient {
        Patient {
            multiple_birth: Some(PatientMultipleBirth::Boolean(several.into())),
            ..Patient::default()
        }
    }

    #[test]
    fn a_value_that_is_not_read_states_nothing_and_is_named() {
        let nobody = Patient::default();
        let birth = &[Part::UnreadBirth];
        let order = &[Part::BirthOrder, Part::UnreadBirth];
        holds(&[(8, "V")], &nobody, &[Part::UnreadGender], &[8]);
        holds(&[(30, "J")], &nobody, &[], &[30]);
        holds(&[(24, "J")], &nobody, birth, &[24]);
        holds(&[(25, "first")], &nobody, order, &[25]);
        holds(&[(25, "first"), (24, "J")], &nobody, order, &[24, 25]);
        holds(&[], &nobody, &[], &[]);
    }

    // NOTE: HL7 v2.4 §2.7: "If the null value is sent, the old value should be changed to null",
    // whatever the field beside it holds.
    #[test]
    fn a_null_value_deletes_its_own_part_beside_a_value_that_is_not_read() {
        let nobody = Patient::default();
        let null = "\"\"";
        holds(&[(29, null), (30, "J")], &nobody, &[Part::DeathTime], &[30]);
        holds(
            &[(25, null), (24, "J")],
            &nobody,
            &[Part::BirthOrder, Part::UnreadBirth],
            &[24],
        );
        holds(
            &[(25, "first"), (24, null)],
            &nobody,
            &[Part::BirthOrder, Part::MultipleBirth, Part::UnreadBirth],
            &[25],
        );
        holds(&[(8, null)], &nobody, &[Part::Gender], &[]);
        holds(&[(30, null)], &nobody, &[Part::Death], &[]);
    }

    #[test]
    fn a_multiple_birth_is_read_beside_an_order_that_is_not() {
        let fields = [(25, "A"), (24, "Y")];
        let both = [Part::BirthOrder, Part::MultipleBirth];
        holds(&fields, &born(true), &both, &[25]);
        holds(&[(25, "-"), (24, "N")], &born(false), &both, &[25]);
        holds(&[(25, "1"), (24, "N")], &born(false), &both, &[]);
        let second = Patient {
            multiple_birth: Some(PatientMultipleBirth::Integer(2.into())),
            ..Patient::default()
        };
        holds(&[(25, "2"), (24, "Y")], &second, &both, &[]);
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
