// SPDX-FileCopyrightText: Cadasto B.V.
// SPDX-License-Identifier: BUSL-1.1

//! What a Source is told of a message that does not say whose of two patients the
//! identifier is, and what it sends instead (#1374). No specification governs this: our
//! own design.

use ihe_iti::pixm::refusal::FeedRefusal;

use crate::matching::features::Another;

/// Why it cannot be told whose record a message means.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Unclear {
    /// The patient who has the identifier has another given name and another birth date, or had
    /// no name yet and has another sex, and nothing says that it ended.
    Another,
    /// The patient under a number a system gives itself differs in two of the given name, the
    /// birth date and the national number, and the message waits for a data steward (#1428).
    Person,
    /// The message says that the patient died, and the living one under a number a system gives
    /// itself differs in one of the three, so it waits for a data steward (#1448).
    Death,
    /// The message says that the patient lives whose death a steward's answer kept, and a national
    /// number has that death, so it waits for a data steward (#1495).
    Lives,
    /// The same under the number of an `authoritative` domain, where no message waits.
    DeathRefused,
    /// A data steward said that the person of the message is another patient than the one who
    /// has the number (#1428).
    Said,
    /// The last day of the number of an `authoritative` domain was taken back once it was over, and
    /// the message fits nobody, so it waits for a data steward (#1437).
    Lifted,
    /// A data steward said so under such a number, which can have passed on.
    SaidLifted,
    /// Another patient had the identifier, or it was removed once, and the message fits the
    /// patient who has it now but does not say that it is theirs, so it waits for a data steward
    /// (#1515).
    Past,
    /// Another patient had the identifier, or it was removed once, and the message fits nobody.
    Whose,
    /// A former patient states the identifier for now, and another patient has it.
    Returned,
    /// Another patient has the identifier, and the period stated has not begun.
    Early,
    /// The patient who has the identifier was sent with another start of it, and the two differ.
    Renewed,
    /// A removal names an identifier two patients had, or one a data steward is asked whose it is.
    Removal,
    /// A merge names an identifier that may be over or had another holder, and the two
    /// patients differ.
    Merge,
}

impl Unclear {
    /// Whether the message is kept for a data steward ([`crate::feed::waiting`]).
    #[must_use]
    pub const fn waits(self) -> bool {
        matches!(
            self,
            Self::Person | Self::Death | Self::Lives | Self::Lifted | Self::Past
        )
    }

    /// The code of it, as ITI-104 and HL7 v2 state it (#1453).
    #[must_use]
    pub const fn refusal(self) -> FeedRefusal {
        match self {
            Self::Another => FeedRefusal::AnotherPatient,
            Self::Person | Self::Death | Self::Lives | Self::Lifted | Self::Past => {
                FeedRefusal::KeptForDataSteward
            }
            Self::DeathRefused => FeedRefusal::DeathRefused,
            Self::Said | Self::SaidLifted => FeedRefusal::SaidAnotherPatient,
            Self::Whose => FeedRefusal::HolderUnclear,
            Self::Returned => FeedRefusal::Returned,
            Self::Early => FeedRefusal::NotBegun,
            Self::Renewed => FeedRefusal::OtherFirstDay,
            Self::Removal => FeedRefusal::RemovalUnclear,
            Self::Merge => FeedRefusal::MergeUnclear,
        }
    }

    /// The answer in the words of FHIR R4.
    #[must_use]
    pub const fn in_fhir(self) -> &'static str {
        match self {
            Self::Another => {
                "nothing is stored: a patient with another given name and another birth date or sex has this identifier; the same patient: send the new name with the birth date and the sex as they were first, then the rest in a second message; mistyped: send the right identifier; another patient, to whom it passed on: send the one who has it first, unchanged with the end of Patient.identifier.period, then this one; registered under the name of another person: ask a data steward"
            }
            Self::Person => {
                "not yet in the index, kept for a data steward: this identifier is of a patient who differs in two of given name, birth date and national number; do not send it again; another patient: send them under an identifier of their own; the same patient, and it cannot wait: send one change at a time, each in a message of its own"
            }
            Self::Death => {
                "not yet in the index, kept for a data steward: the message says that the patient died, and the living one who has this identifier has another given name, birth date or national number; do not send it again; another patient: send them under an identifier of their own; the same patient, and it cannot wait: send the correction first, then the death, each in a message of its own"
            }
            Self::Lives => {
                "not yet in the index, kept for a data steward: the message says that the patient lives, and a data steward kept the death that is stored for a national number; do not send it again; a change beside it that cannot wait: send it in a message that says nothing of the death"
            }
            Self::DeathRefused => {
                "nothing is stored: the message says that the patient died, and the living one who has this identifier has another given name, birth date or national number; the same patient: send the correction first, then the death in a second message; mistyped: send the right identifier; another patient, to whom it passed on: send the one who has it first, unchanged with the end of Patient.identifier.period, then this one"
            }
            Self::Said => {
                "nothing is stored: a data steward said that this is another patient than the one who has this identifier; send them under an identifier of their own; is it the same patient after all: ask the data steward"
            }
            Self::Lifted => {
                "not yet in the index, kept for a data steward: the last day of this identifier was taken back, so it can be the next patient's, and the patient who has it differs in name, birth date or sex; do not send it again; another patient: send the one who has it first, unchanged with the end of Patient.identifier.period, then this one; the same patient, and it cannot wait: send them unchanged first, with a Patient.identifier.period that includes today and states the first day, then the change with that same period"
            }
            Self::SaidLifted => {
                "nothing is stored: a data steward said that this is another patient than the one who has this identifier; the identifier passed on: send the one who has it first, unchanged with the end of Patient.identifier.period, then this one; mistyped: send the right identifier; is it the same patient after all: ask the data steward"
            }
            Self::Past => {
                "not yet in the index, kept for a data steward: this identifier was another patient's before or was removed once, and the message does not say whether it is about the patient who has it now; do not send it again unless the data steward asks for it: the steward says whether it is of that patient, of the next one or of neither"
            }
            Self::Whose => {
                "nothing is stored: this identifier was another patient's before or was removed once, and the message does not say whose it is; the patient it is stored for now: send them unchanged first, with a Patient.identifier.period that includes today and states the first day, then the change of that same person with that same period; a former patient: send the period that was sent before; the next patient: send the one it is stored for now first, unchanged with the end of the period, then this one"
            }
            Self::Returned => {
                "nothing is stored: this patient had the identifier before, and another patient has it now; if it is this patient's again, or was never the other one's, send the other patient first with the end of Patient.identifier.period, then this one"
            }
            Self::Early => {
                "nothing is stored: another patient has this identifier, and its period for this one has not begun; send that patient with the end of the period, and this one on the first day or later"
            }
            Self::Renewed => {
                "nothing is stored: the patient who has this identifier was sent with another first day of it, and differs in name, birth date or sex; the same patient: send them as they were with the new Patient.identifier.period first, then the change; another patient: send the one who has it first with the end of the period, then this one"
            }
            Self::Removal => {
                "nothing is removed: two patients had this identifier, or a message about it waits for a data steward, and a removal does not say whose it is; ask the data steward first when a message waits; or else send the patient with the end of Patient.identifier.period instead"
            }
            Self::Merge => {
                "nothing is merged: one identifier may be over or had another patient, and the two patients differ in name, birth date or sex; send the patient under the surviving identifier, then the merge again, or let a steward join them"
            }
        }
    }

    /// The answer in the words of HL7 v2, which has no removal.
    // NOTE: HL7 v2.5.1 §2.15.5.8: ERR-8, the text for the user, is at most 250 characters.
    #[must_use]
    pub const fn in_v2(self) -> &'static str {
        match self {
            Self::Another => {
                "nothing is stored: a patient with another given name and birth date or sex has this number; the same one: send only the name changed, then the rest; mistyped: the right one; passed on: first that patient with a last day in CX-8, then this; new MSH-10"
            }
            Self::Person => {
                "not yet in the index, kept for a data steward: this number is of a patient who differs in two of given name, birth date and national number; do not send it again; another patient: a number of their own; the same, and urgent: send one change at a time"
            }
            Self::Death => {
                "not yet in the index, kept for a data steward: a death, and the living patient with this number has another given name, birth date or national number; another patient: a number of their own; the same, and urgent: the correction first, then the death"
            }
            Self::Lives => {
                "not yet in the index, kept for a data steward: the message says that the patient lives, and the death stored for a national number was kept by a steward; do not send it again; another change, and urgent: a message that says nothing of the death"
            }
            Self::DeathRefused => {
                "nothing is stored: a death, and the living patient with this number has another name, birth date or national number; the same: the correction, then the death; mistyped: the right one; passed on: first that patient with a last day in CX-8; new MSH-10"
            }
            Self::Said => {
                "nothing is stored: a data steward said that this is another patient than the one who has this number; send them under a number of their own; the same patient after all: ask the data steward; new MSH-10"
            }
            Self::Lifted => {
                "not yet in the index, kept for a data steward: the last day of this number was taken back, and its patient differs; another patient: first that one with a last day in CX-8, then this; the same, and urgent: them unchanged with CX-7, then this with it"
            }
            Self::SaidLifted => {
                "nothing is stored: a data steward said that this is another patient than the one who has this number; passed on: first that patient with a last day in CX-8, then this; mistyped: the right one; the same after all: ask the data steward; new MSH-10"
            }
            Self::Past => {
                "not yet in the index, kept for a data steward: this number was another patient's before or was removed once, and the message does not say whose it is; do not send it again unless the data steward asks for it"
            }
            Self::Whose | Self::Removal => {
                "nothing is stored: whose number is this? the stored patient: send them unchanged with the first day in CX-7, then their change with it; a former one: the days sent before; the next: first the stored one with a last day in CX-8, then this; new MSH-10"
            }
            Self::Returned => {
                "nothing is stored: this patient had the identifier before and another one has it now; if it is this patient's again, or was never the other one's, send the other first with the last day in CX-8, then this one with a new MSH-10"
            }
            Self::Early => {
                "nothing is stored: another patient has this identifier, and its first day for this one has not come; send that patient with the last day in CX-8, and this one on the first day or later with a new MSH-10"
            }
            Self::Renewed => {
                "nothing is stored: the one who has this identifier was sent with another first day and differs in name, birth date or sex; same patient: send the new days first, then the change; another: send the first one with the last day in CX-8, then this one"
            }
            Self::Merge => {
                "nothing is merged: one identifier may be over or had another patient, and the two differ in name, birth date or sex; send an A08 of the patient under the surviving one, then the A40 with a new MSH-10, or let a steward join them"
            }
        }
    }
}

/// What the questions on whose a locked record is say ([`crate::feed::waiting`]).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(super) struct Question {
    /// Whether a message waits for a steward, or one said that its person is another patient.
    stands: bool,
    /// Whether the answer to one keeps a death ([`crate::feed::waiting::death`]).
    keeps: bool,
    /// Whether the patient it holds died ([`crate::feed::still_dead`]).
    dead: bool,
}

impl Question {
    /// Reads the two columns of the record.
    pub(super) const fn of(stands: bool, keeps: bool) -> Self {
        Self {
            stands,
            keeps,
            dead: false,
        }
    }

    /// Returns it with whether the patient held died.
    pub(super) const fn on_dead(self, dead: bool) -> Self {
        Self { dead, ..self }
    }

    /// Whether the patient held died.
    pub(super) const fn dead(self) -> bool {
        self.dead
    }

    /// Whether one stands.
    pub(super) const fn stands(self) -> bool {
        self.stands
    }

    /// Whether an answer keeps a death on the record.
    pub(super) const fn keeps(self) -> bool {
        self.keeps
    }
}

/// Whether a locked record is known to be of the patient a message is about.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Holder {
    /// It is, or it is a master identity of another manager.
    Settled,
    /// Its head is still to be asked ([`Another`]).
    Asked,
    /// Its head is still to be asked, and the number is one a system gives itself.
    Local,
}

impl Holder {
    /// Returns why a message that is of `another` patient is refused, `None` when it is taken.
    ///
    /// A system registers an adult under its own number before it knows who it is, so there a
    /// name for one without a name is taken when the birth date was an estimate.
    pub(super) fn refuses(self, another: Another) -> Option<Unclear> {
        match self {
            Self::Settled => None,
            Self::Asked => (another != Another::No).then_some(Unclear::Another),
            Self::Local => (another > Another::Estimated).then_some(Unclear::Person),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::Unclear;

    #[test]
    fn an_answer_in_hl7_v2_fits_its_field() {
        for why in [
            Unclear::Another,
            Unclear::Person,
            Unclear::Death,
            Unclear::Lives,
            Unclear::DeathRefused,
            Unclear::Said,
            Unclear::Lifted,
            Unclear::SaidLifted,
            Unclear::Past,
            Unclear::Whose,
            Unclear::Returned,
            Unclear::Early,
            Unclear::Renewed,
            Unclear::Removal,
            Unclear::Merge,
        ] {
            assert!(why.in_v2().chars().count() <= 250, "{why:?}");
        }
    }

    #[test]
    fn nobody_is_told_to_remove_a_patient_and_send_them_again() {
        let texts = [
            Unclear::Another,
            Unclear::Person,
            Unclear::Death,
            Unclear::DeathRefused,
            Unclear::Lifted,
            Unclear::SaidLifted,
        ]
        .map(|why| [why.in_fhir(), why.in_v2()]);
        for text in texts.into_iter().flatten() {
            assert!(!text.contains("remove"), "{text}");
            assert!(text.contains("the same"), "the same patient too: {text}");
        }
    }
}
