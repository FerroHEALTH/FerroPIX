// SPDX-FileCopyrightText: Cadasto B.V.
// SPDX-License-Identifier: BUSL-1.1

//! A message that says what changed of a patient, where an ITI-104 revision
//! says all of it.
//!
//! HL7 v2.4 §2.7: "If no value is sent, (i.e., it is omitted) the old value
//! should remain unchanged. If the null value is sent, the old value should be
//! changed to null." So a version made from such a message is the version
//! before it of the same record, with the parts the message states taken from
//! the message ([`complete`]). A list a field holds is one part, replaced as a
//! whole.
//!
//! The parts follow the order of the events and not of the arrivals: a message
//! older than another one of the record gives only the parts no newer one stated
//! ([`Stated::take`]). A version therefore keeps which parts its message stated,
//! and when the event was. A version without that ([`Stated`] absent) states the
//! whole record, as an ITI-104 revision does, and what arrives after it is newer.
//! One a merge or its undo wrote of the surviving record states no part.
//! No specification governs the order or how it is kept: our own design.

use fhir_types::r4::extension::Extension;
use fhir_types::r4::patient::{Patient, PatientDeceased, PatientMultipleBirth};
use fhir_types::r4::primitives::Code;

use crate::matching::unread;

/// One part of a patient that a message states or leaves out.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Part {
    /// The identifiers.
    Identifiers,
    /// The names.
    Names,
    /// The other names a second field lists.
    Aliases,
    /// The birth date.
    BirthDate,
    /// The administrative gender.
    Gender,
    /// The addresses.
    Addresses,
    /// The contact points of the home.
    HomeNumbers,
    /// Every other contact point.
    OtherNumbers,
    /// The language.
    Language,
    /// The marital status.
    MaritalStatus,
    /// Whether the patient is one of a multiple birth.
    MultipleBirth,
    /// The order in the multiple birth.
    BirthOrder,
    /// The time of the death.
    DeathTime,
    /// Whether the patient died.
    Death,
    /// The mother's maiden name.
    MothersMaidenName,
    /// The religion.
    Religion,
    /// The birth place.
    BirthPlace,
    /// The citizenships.
    Citizenship,
    /// The nationality.
    Nationality,
    /// The species and the breed of an animal.
    Animal,
    /// A multiple birth or an order in one that is not read
    /// ([`crate::matching::unread`]).
    UnreadBirth,
    /// An administrative gender that is not read.
    UnreadGender,
}

impl Part {
    /// Every part.
    const ALL: [Self; 22] = [
        Self::Identifiers,
        Self::Names,
        Self::Aliases,
        Self::BirthDate,
        Self::Gender,
        Self::Addresses,
        Self::HomeNumbers,
        Self::OtherNumbers,
        Self::Language,
        Self::MaritalStatus,
        Self::MultipleBirth,
        Self::BirthOrder,
        Self::DeathTime,
        Self::Death,
        Self::MothersMaidenName,
        Self::Religion,
        Self::BirthPlace,
        Self::Citizenship,
        Self::Nationality,
        Self::Animal,
        Self::UnreadBirth,
        Self::UnreadGender,
    ];

    /// The part a value that is not read would state, for a part that stands for
    /// such a value.
    const fn unread(self) -> Option<Self> {
        match self {
            Self::UnreadBirth => Some(Self::MultipleBirth),
            Self::UnreadGender => Some(Self::Gender),
            _ => None,
        }
    }

    /// The bit that stands for the part in what a version keeps, never given
    /// to another part.
    const fn bit(self) -> u32 {
        match self {
            Self::Identifiers => 1 << 0,
            Self::Names => 1 << 1,
            Self::Aliases => 1 << 2,
            Self::BirthDate => 1 << 3,
            Self::Gender => 1 << 4,
            Self::Addresses => 1 << 5,
            Self::HomeNumbers => 1 << 6,
            Self::OtherNumbers => 1 << 7,
            Self::Language => 1 << 8,
            Self::MaritalStatus => 1 << 9,
            Self::MultipleBirth => 1 << 10,
            Self::BirthOrder => 1 << 11,
            Self::DeathTime => 1 << 12,
            Self::Death => 1 << 13,
            Self::MothersMaidenName => 1 << 14,
            Self::Religion => 1 << 15,
            Self::BirthPlace => 1 << 16,
            Self::Citizenship => 1 << 17,
            Self::Nationality => 1 << 18,
            Self::Animal => 1 << 19,
            Self::UnreadBirth => 1 << 20,
            Self::UnreadGender => 1 << 21,
        }
    }

    /// The FHIR R4 patient extension that holds the part, for a part that is
    /// one.
    const fn extension(self) -> Option<&'static str> {
        match self {
            Self::MothersMaidenName => {
                Some("http://hl7.org/fhir/StructureDefinition/patient-mothersMaidenName")
            }
            Self::Religion => Some("http://hl7.org/fhir/StructureDefinition/patient-religion"),
            Self::BirthPlace => Some("http://hl7.org/fhir/StructureDefinition/patient-birthPlace"),
            Self::Citizenship => {
                Some("http://hl7.org/fhir/StructureDefinition/patient-citizenship")
            }
            Self::Nationality => {
                Some("http://hl7.org/fhir/StructureDefinition/patient-nationality")
            }
            Self::Animal => Some("http://hl7.org/fhir/StructureDefinition/patient-animal"),
            _ => None,
        }
    }
}

/// A set of parts.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Parts(u32);

impl Parts {
    /// Adds `part`.
    pub fn insert(&mut self, part: Part) {
        self.0 |= part.bit();
    }

    /// Returns the set without `part`.
    #[must_use]
    pub const fn without(self, part: Part) -> Self {
        Self(self.0 & !part.bit())
    }

    /// Whether `part` is in the set.
    #[must_use]
    pub const fn has(self, part: Part) -> bool {
        self.0 & part.bit() != 0
    }
}

impl FromIterator<Part> for Parts {
    fn from_iter<I: IntoIterator<Item = Part>>(parts: I) -> Self {
        let mut set = Self::default();
        for part in parts {
            set.insert(part);
        }
        set
    }
}

/// What a version took from its message, and when the event was.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Stated {
    /// The parts the version took from its message.
    pub parts: Parts,
    /// When the event was. A message that does not say it follows the newest
    /// one before it.
    pub at: Option<jiff::Timestamp>,
    /// Whether a newer message of the record was applied before this one.
    pub late: bool,
    /// How many of the version's names are [`Part::Names`], the first ones;
    /// `None` when it is not known.
    pub names: Option<u8>,
    /// How many of its contact points are [`Part::HomeNumbers`], the first
    /// ones; `None` when it is not known.
    pub home_numbers: Option<u8>,
    /// Whether the death is stated beside its time, so it stands when the time
    /// is deleted.
    pub dead: bool,
    /// Whether the multiple birth is stated beside the order in it.
    pub multiple: bool,
}

/// The layout [`Stated::pack`] writes.
const LAYOUT: u8 = 1;

/// The bit of [`Stated::late`] beside the parts.
const LATE: u32 = 1 << 31;

/// The bit of [`Stated::dead`] beside the parts.
const DEAD: u32 = 1 << 30;

/// The bit of [`Stated::multiple`] beside the parts.
const MULTIPLE: u32 = 1 << 29;

/// The bits that are no part.
const MARKS: u32 = LATE | DEAD | MULTIPLE;

/// The count that stands for one not known.
const UNKNOWN: u8 = u8::MAX;

impl Stated {
    /// Packs what a version keeps: the layout, the parts with the three marks,
    /// the two counts, and the time in microseconds when there is one.
    #[must_use]
    pub fn pack(&self) -> Vec<u8> {
        let mark = |set: bool, bit: u32| if set { bit } else { 0 };
        let bits = self.parts.0
            | mark(self.late, LATE)
            | mark(self.dead, DEAD)
            | mark(self.multiple, MULTIPLE);
        let mut packed = Vec::with_capacity(15);
        packed.push(LAYOUT);
        packed.extend(bits.to_be_bytes());
        packed.push(self.names.unwrap_or(UNKNOWN));
        packed.push(self.home_numbers.unwrap_or(UNKNOWN));
        if let Some(at) = self.at {
            packed.extend(at.as_microsecond().to_be_bytes());
        }
        packed
    }

    /// Reads what [`Stated::pack`] wrote, `None` for anything else.
    #[must_use]
    pub fn unpack(packed: &[u8]) -> Option<Self> {
        let [LAYOUT, b0, b1, b2, b3, names, home_numbers, at @ ..] = packed else {
            return None;
        };
        let bits = u32::from_be_bytes([*b0, *b1, *b2, *b3]);
        let at = if at.is_empty() {
            None
        } else {
            let micros = i64::from_be_bytes(at.try_into().ok()?);
            Some(jiff::Timestamp::from_microsecond(micros).ok()?)
        };
        let count = |count: u8| (count != UNKNOWN).then_some(count);
        Some(Self {
            parts: Parts(bits & !MARKS),
            at,
            late: bits & LATE != 0,
            names: count(*names),
            home_numbers: count(*home_numbers),
            dead: bits & DEAD != 0,
            multiple: bits & MULTIPLE != 0,
        })
    }

    /// Whether the versions before `head` have to be read to tell what this
    /// message still gives: it is older than `head`, or `head` came late itself
    /// and does not hold the newest time.
    #[must_use]
    pub fn needs_history(&self, head: &Self) -> bool {
        head.late || self.at.zip(head.at).is_some_and(|(at, newest)| at < newest)
    }

    /// Whether this message leaves nothing to `before`: it states every part that one states and
    /// is no older.
    #[must_use]
    pub fn replaces(&self, before: &Self) -> bool {
        let every = before.parts.0 & !self.parts.0 == 0;
        every
            && before
                .at
                .is_none_or(|then| self.at.is_some_and(|now| then <= now))
    }

    /// Returns what this message still gives a record after `applied`, the
    /// messages applied since the last version that states the whole record.
    ///
    /// Of each part the newest statement counts, and of two at one time the one
    /// that arrived last. A newer value that was not read counts beside an older one
    /// that is ([`complete`]).
    #[must_use]
    pub fn take(mut self, applied: &[Self]) -> Self {
        let newest = applied.iter().filter_map(|stated| stated.at).max();
        let Some(at) = self.at else {
            self.at = newest;
            return self;
        };
        self.late = newest.is_some_and(|newest| at < newest);
        let newer = |part: Part| {
            applied
                .iter()
                .any(|stated| stated.parts.has(part) && stated.at.is_some_and(|t| at < t))
        };
        let own = self.parts;
        self.parts = Part::ALL
            .into_iter()
            .filter(|part| match part.unread() {
                Some(read) => !newer(read) && (own.has(*part) || (own.has(read) && newer(*part))),
                None => own.has(*part) && !newer(*part),
            })
            .collect();
        self
    }
}

/// The version a message makes of the one before it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Completed {
    /// Its patient, without an identifier, on the heap: the feed holds it across
    /// its statements, and its transaction would carry the size of one inline.
    pub patient: Box<Patient>,
    /// What it keeps of the message.
    pub stated: Stated,
    /// Whether the patient is the one of the version before it.
    pub unchanged: bool,
}

/// Returns the version that follows `head`, with the parts of `stated` taken
/// from `message`.
///
/// `before` is what `head` keeps of its own message, `None` when it states the
/// whole record. The identifiers are the caller's: they are no part of a stored
/// `Patient`.
///
/// A value that is not read leaves what is known. Where that is no gender, or not
/// that the patient is one of a multiple birth, the version says that there was one
/// ([`unread`]): a single birth stated before it may be what it corrects. An order that
/// is not read corrects the one before it, so that one goes, and the patient is one of
/// several.
#[must_use]
pub fn complete(
    head: Patient,
    before: Option<&Stated>,
    message: &Patient,
    mut stated: Stated,
) -> Completed {
    let taken = stated.parts;
    let mut next = head;
    let mut changed = false;
    if taken.has(Part::BirthDate) {
        changed |= set(&mut next.birth_date, &message.birth_date);
    }
    if taken.has(Part::Gender) {
        changed |= set(&mut next.gender, &message.gender);
    }
    let known = |code: &Code| code.value.as_deref().is_some_and(|code| code != "unknown");
    if taken.has(Part::UnreadGender) && !next.gender.as_ref().is_some_and(known) {
        changed |= set(&mut next.gender, &Some(unread::sex()));
    }
    if taken.has(Part::Addresses) {
        changed |= set(&mut next.address, &message.address);
    }
    if taken.has(Part::Language) {
        changed |= set(&mut next.communication, &message.communication);
    }
    if taken.has(Part::MaritalStatus) {
        changed |= set(&mut next.marital_status, &message.marital_status);
    }
    let names = joined(
        (&mut next.name, before.and_then(|before| before.names)),
        (&message.name, stated.names),
        [taken.has(Part::Names), taken.has(Part::Aliases)],
    );
    changed |= names.0;
    stated.names = names.1;
    let numbers = joined(
        (
            &mut next.telecom,
            before.and_then(|before| before.home_numbers),
        ),
        (&message.telecom, stated.home_numbers),
        [taken.has(Part::HomeNumbers), taken.has(Part::OtherNumbers)],
    );
    changed |= numbers.0;
    stated.home_numbers = numbers.1;
    for url in Part::ALL
        .into_iter()
        .filter(|part| taken.has(*part))
        .filter_map(Part::extension)
    {
        changed |= extended(&mut next.extension, &message.extension, url);
    }
    let death = detailed(
        died(
            next.deceased.as_ref(),
            before.is_some_and(|before| before.dead),
        ),
        died(message.deceased.as_ref(), stated.dead),
        [taken.has(Part::DeathTime), taken.has(Part::Death)],
    );
    stated.dead = death.1.as_ref().is_some_and(is_true);
    let deceased = death
        .0
        .map(PatientDeceased::DateTime)
        .or(death.1.map(PatientDeceased::Boolean));
    changed |= next.deceased != deceased;
    next.deceased = deceased;
    let ordered = |birth: &Option<PatientMultipleBirth>| {
        matches!(birth, Some(PatientMultipleBirth::Integer(order))
            if order.value.is_some_and(|order| order > 0))
    };
    let was_ordered = ordered(&next.multiple_birth);
    let birth = detailed(
        born(
            next.multiple_birth.as_ref(),
            before.is_some_and(|before| before.multiple),
        ),
        born(message.multiple_birth.as_ref(), stated.multiple),
        [taken.has(Part::BirthOrder), taken.has(Part::MultipleBirth)],
    );
    stated.multiple = birth.1.as_ref().is_some_and(is_true);
    let mut multiple = birth
        .0
        .map(PatientMultipleBirth::Integer)
        .or(birth.1.map(PatientMultipleBirth::Boolean));
    let one_of_several = ordered(&multiple)
        || matches!(&multiple, Some(PatientMultipleBirth::Boolean(flag)) if is_true(flag));
    if taken.has(Part::UnreadBirth) && !one_of_several {
        multiple = Some(if was_ordered && !taken.has(Part::MultipleBirth) {
            PatientMultipleBirth::Boolean(true.into())
        } else {
            unread::birth()
        });
    }
    changed |= next.multiple_birth != multiple;
    next.multiple_birth = multiple;
    Completed {
        patient: Box::new(next),
        stated,
        unchanged: !changed,
    }
}

/// Makes `held` the value `given`, and returns whether it was another.
fn set<T: Clone + PartialEq>(held: &mut T, given: &T) -> bool {
    let other = held != given;
    if other {
        held.clone_from(given);
    }
    other
}

/// Gives `held`, whose first items are one part and the others a second, each
/// part `taken` names from `given`, and returns whether it was another list and
/// how many items the first part then has.
///
/// Where a list does not tell its parts apart, it is replaced as a whole.
fn joined<T: Clone + PartialEq>(
    (held, held_first): (&mut Vec<T>, Option<u8>),
    (given, given_first): (&[T], Option<u8>),
    taken: [bool; 2],
) -> (bool, Option<u8>) {
    fn split<T>(items: &[T], first: Option<u8>) -> Option<(&[T], &[T])> {
        items.split_at_checked(usize::from(first?))
    }
    let parts = split(held, held_first).zip(split(given, given_first));
    let (first, rest, count) = match (taken, parts) {
        ([false, false], _) => return (false, held_first),
        ([true, false], Some(((_, rest), (first, _)))) => (first, rest, given_first),
        ([false, true], Some(((first, _), (_, rest)))) => (first, rest, held_first),
        _ => (given, &[][..], given_first),
    };
    // Compared before it is copied: most messages state the list they stated before.
    if held.iter().eq(first.iter().chain(rest)) {
        return (false, count);
    }
    *held = [first, rest].concat();
    (true, count)
}

/// Replaces in `held` the extensions `url` by those of `given`, and returns
/// whether they were others.
fn extended(held: &mut Vec<Extension>, given: &[Extension], url: &str) -> bool {
    let named = |extension: &&Extension| extension.url == url;
    if held.iter().filter(named).eq(given.iter().filter(named)) {
        return false;
    }
    held.retain(|extension| extension.url != url);
    held.extend(given.iter().filter(named).cloned());
    true
}

/// A FHIR `boolean` element.
type Flag = fhir_types::r4::primitives::Boolean;

/// Whether `flag` is `true`.
fn is_true(flag: &Flag) -> bool {
    flag.value == Some(true)
}

/// The time of a death and whether it is stated beside it.
fn died(
    deceased: Option<&PatientDeceased>,
    beside: bool,
) -> (Option<fhir_types::r4::primitives::DateTime>, Option<Flag>) {
    match deceased {
        Some(PatientDeceased::DateTime(time)) => (Some(time.clone()), beside.then(|| true.into())),
        Some(PatientDeceased::Boolean(flag)) => (None, Some(flag.clone())),
        None => (None, None),
    }
}

/// The order in a multiple birth and whether the birth is stated beside it.
fn born(
    birth: Option<&PatientMultipleBirth>,
    beside: bool,
) -> (Option<fhir_types::r4::primitives::Integer>, Option<Flag>) {
    match birth {
        Some(PatientMultipleBirth::Integer(order)) => {
            (Some(order.clone()), beside.then(|| true.into()))
        }
        Some(PatientMultipleBirth::Boolean(flag)) => (None, Some(flag.clone())),
        None => (None, None),
    }
}

/// Takes from `given` the detail and the flag `taken` names, in that order, and
/// the other from `held`.
fn detailed<T>(
    held: (Option<T>, Option<Flag>),
    given: (Option<T>, Option<Flag>),
    taken: [bool; 2],
) -> (Option<T>, Option<Flag>) {
    let [detail, flag] = taken;
    (
        if detail { given.0 } else { held.0 },
        if flag { given.1 } else { held.1 },
    )
}

#[cfg(test)]
mod tests {
    use fhir_types::r4::human_name::HumanName;
    use fhir_types::r4::patient::{Patient, PatientDeceased, PatientMultipleBirth};
    use fhir_types::r4::primitives::Integer;

    use super::{Part, Parts, Stated, complete};
    use crate::matching::unread;

    /// The instant `minute` minutes past an hour.
    fn at(minute: i64) -> jiff::Timestamp {
        jiff::Timestamp::from_second(1_766_600_000 + minute * 60).expect("an instant")
    }

    /// What a message states of `parts`, at `minute` when it says so.
    fn stated(parts: &[Part], minute: Option<i64>) -> Stated {
        Stated {
            parts: parts.iter().copied().collect(),
            at: minute.map(at),
            late: false,
            names: Some(0),
            home_numbers: Some(0),
            dead: false,
            multiple: false,
        }
    }

    /// A patient who died at `time`.
    fn died_at(time: &str) -> Patient {
        Patient {
            deceased: Some(PatientDeceased::DateTime(time.into())),
            ..Patient::default()
        }
    }

    /// A patient of whom `flag` says whether they died.
    fn dead(flag: bool) -> Patient {
        Patient {
            deceased: Some(PatientDeceased::Boolean(flag.into())),
            ..Patient::default()
        }
    }

    /// Patients of one name for each of `families`.
    fn named(families: &[&str]) -> Patient {
        Patient {
            name: families
                .iter()
                .map(|family| HumanName {
                    family: Some((*family).into()),
                    ..HumanName::default()
                })
                .collect(),
            ..Patient::default()
        }
    }

    /// The family names of `patient`.
    fn families(patient: &Patient) -> Vec<&str> {
        patient
            .name
            .iter()
            .filter_map(|name| name.family.as_ref()?.value.as_deref())
            .collect()
    }

    #[test]
    fn what_a_version_keeps_reads_back_and_takes_fifteen_bytes() {
        for held in [
            stated(&[Part::Identifiers, Part::Animal], Some(3)),
            Stated {
                late: true,
                names: None,
                home_numbers: Some(4),
                dead: true,
                multiple: true,
                ..stated(&Part::ALL, None)
            },
        ] {
            let packed = held.pack();
            assert!(packed.len() <= 15, "{} bytes", packed.len());
            assert_eq!(Some(held), Stated::unpack(&packed));
        }
        assert_eq!(None, Stated::unpack(&[]));
        assert_eq!(None, Stated::unpack(&[2, 0, 0, 0, 0, 0, 0]));
        assert_eq!(None, Stated::unpack(&[1, 0, 0, 0, 0, 0, 0, 9]));
    }

    #[test]
    fn a_part_left_out_stays_and_one_deleted_goes() {
        let head = Patient {
            birth_date: Some("1961-04-12".into()),
            gender: Some("female".into()),
            ..died_at("2026-12-20T04:10:00Z")
        };
        let said = stated(&[Part::Identifiers, Part::Names], None);
        let next = complete(head.clone(), None, &Patient::default(), said);
        assert_eq!(head, *next.patient, "nothing is said of them");
        assert!(next.unchanged);
        let said = stated(&[Part::BirthDate, Part::Gender], None);
        let next = complete(head.clone(), None, &Patient::default(), said);
        assert!(!next.unchanged);
        assert_eq!((None, None), (next.patient.birth_date, next.patient.gender));
        assert_eq!(head.deceased, next.patient.deceased);
    }

    #[test]
    fn a_death_said_to_be_none_ends_the_time_and_one_repeated_keeps_it() {
        let both = [Part::DeathTime, Part::Death];
        let head = died_at("2026-12-20T04:10:00Z");
        let ended = complete(head.clone(), None, &dead(false), stated(&both, None));
        assert_eq!(dead(false).deceased, ended.patient.deceased);
        let kept = complete(
            head.clone(),
            None,
            &dead(true),
            stated(&[Part::Death], None),
        );
        assert_eq!(
            head.deceased, kept.patient.deceased,
            "the time still stands"
        );
        assert!(kept.stated.dead);
        let deleted = stated(&[Part::DeathTime], None);
        let still = complete(
            *kept.patient,
            Some(&kept.stated),
            &Patient::default(),
            deleted,
        );
        assert_eq!(
            dead(true).deceased,
            still.patient.deceased,
            "only the time is gone"
        );
        let none = complete(head, None, &Patient::default(), deleted);
        assert_eq!(
            None, none.patient.deceased,
            "the time was all that was said"
        );
    }

    /// A patient of whom `flag` says whether they are one of a multiple birth.
    fn born(flag: bool) -> Patient {
        Patient {
            multiple_birth: Some(PatientMultipleBirth::Boolean(flag.into())),
            gender: Some("female".into()),
            ..Patient::default()
        }
    }

    /// The parts a message gives whose birth and sex are not read.
    const LOST: [Part; 2] = [Part::UnreadBirth, Part::UnreadGender];

    #[test]
    fn a_value_that_is_not_read_is_kept_as_one_where_nothing_better_is_known() {
        let nobody = Patient::default();
        let next = complete(nobody.clone(), None, &nobody, stated(&LOST, None));
        assert!(unread::birth_in(&next.patient) && unread::sex_in(&next.patient));
        let again = complete(*next.patient, None, &nobody, stated(&LOST, None));
        assert!(again.unchanged, "it was said before");
        let silent = complete(*again.patient, None, &nobody, stated(&[Part::Names], None));
        assert!(unread::birth_in(&silent.patient) && unread::sex_in(&silent.patient));
        let read = stated(&[Part::MultipleBirth, Part::Gender], None);
        let corrected = complete(*silent.patient, None, &born(false), read);
        assert_eq!(born(false), *corrected.patient);
        let deleted = complete(*next_of(&nobody), None, &nobody, read);
        assert_eq!(nobody, *deleted.patient);
    }

    /// The version that follows `head` with a birth and a sex that are not read.
    fn next_of(head: &Patient) -> Box<Patient> {
        complete(head.clone(), None, &Patient::default(), stated(&LOST, None)).patient
    }

    #[test]
    fn a_value_that_is_not_read_keeps_what_is_known_and_no_single_birth() {
        assert_eq!(born(true), *next_of(&born(true)));
        let single = next_of(&born(false));
        assert!(unread::birth_in(&single), "it may correct the single birth");
        assert_eq!(born(false).gender, single.gender);
        let second = Patient {
            multiple_birth: Some(PatientMultipleBirth::Integer(2.into())),
            ..born(true)
        };
        assert_eq!(second, *next_of(&second), "PID-24 alone says nothing of it");
        let order = stated(&[Part::BirthOrder, Part::UnreadBirth], None);
        let corrected = complete(second, None, &Patient::default(), order).patient;
        assert_eq!(born(true).multiple_birth, corrected.multiple_birth);
    }

    #[test]
    fn an_order_without_a_value_does_not_say_that_the_patient_is_one_of_several() {
        let unknown = Patient {
            multiple_birth: Some(PatientMultipleBirth::Integer(Integer::default())),
            ..Patient::default()
        };
        assert!(unread::birth_in(&next_of(&unknown)));
    }

    #[test]
    fn a_value_that_is_not_read_counts_in_the_order_of_the_events() {
        let read = [Part::MultipleBirth, Part::Gender];
        let has = |stated: Stated| Part::ALL.map(|part| stated.parts.has(part));
        let both = [read[0], read[1], LOST[0], LOST[1]];
        let lost = stated(&LOST, Some(10));
        let older = stated(&read, Some(5));
        assert_eq!(
            has(stated(&both, Some(5))),
            has(older.take(&[lost])),
            "an older value beside a newer one that was not read"
        );
        let late = stated(&LOST, Some(5)).take(&[stated(&read, Some(10))]);
        assert_eq!(Parts::default(), late.parts, "a newer value was read");
        let after = stated(&read, Some(12)).take(&[lost]);
        assert_eq!(has(stated(&read, None)), has(after), "it corrects it");
    }

    #[test]
    fn a_list_of_two_parts_changes_in_the_part_that_is_stated() {
        let head = named(&["Kroonenberg", "Meisje"]);
        let before = Stated {
            names: Some(1),
            ..stated(&[Part::Names, Part::Aliases], None)
        };
        let message = named(&["Verhoeven"]);
        let said = Stated {
            names: Some(1),
            ..stated(&[Part::Names], None)
        };
        let next = complete(head.clone(), Some(&before), &message, said);
        assert_eq!(vec!["Verhoeven", "Meisje"], families(&next.patient));
        assert_eq!(Some(1), next.stated.names);
        let alias = stated(&[Part::Aliases], None);
        let next = complete(*next.patient, Some(&next.stated), &named(&["Ander"]), alias);
        assert_eq!(vec!["Verhoeven", "Ander"], families(&next.patient));
        assert_eq!(Some(1), next.stated.names);
        let whole = complete(head, None, &message, said);
        assert_eq!(
            vec!["Verhoeven"],
            families(&whole.patient),
            "a list that does not tell its parts apart is replaced"
        );
    }

    #[test]
    fn an_older_message_gives_only_what_no_newer_one_stated() {
        let newer = stated(&[Part::Names, Part::BirthDate], Some(10));
        let older = stated(&[Part::Names, Part::DeathTime, Part::Death], Some(5));
        assert!(older.needs_history(&newer) && !newer.needs_history(&older));
        let taken = older.take(&[newer]);
        assert_eq!(
            [Part::DeathTime, Part::Death]
                .into_iter()
                .collect::<Parts>(),
            taken.parts
        );
        assert!(taken.late);
        let between = stated(&[Part::Names, Part::Death], Some(7));
        assert!(between.needs_history(&taken), "the head came late");
        assert_eq!(
            [Part::Death].into_iter().collect::<Parts>(),
            between.take(&[newer, taken]).parts,
            "newer than the late one and older than the other"
        );
    }

    #[test]
    fn a_message_without_a_time_or_of_the_same_time_follows_the_newest() {
        let newest = stated(&[Part::Names], Some(10));
        let untimed = stated(&[Part::Names], None).take(&[newest]);
        assert_eq!((Some(at(10)), false), (untimed.at, untimed.late));
        assert!(untimed.parts.has(Part::Names));
        let same = stated(&[Part::Names], Some(10)).take(&[newest]);
        assert!(same.parts.has(Part::Names) && !same.late);
    }
}
