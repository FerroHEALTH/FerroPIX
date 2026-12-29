// SPDX-FileCopyrightText: Cadasto B.V.
// SPDX-License-Identifier: BUSL-1.1

//! What a Source is told of a message that does not say whose of two patients the
//! identifier is, and what it sends instead (#1374). No specification governs this: our
//! own design.

/// Why it cannot be told whose record a message means.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Unclear {
    /// The patient who has the identifier has another given name and another birth year, and
    /// nothing says that it ended.
    Another,
    /// Two patients had the identifier, and the message fits neither.
    Whose,
    /// Another patient has the identifier, and the period stated has not begun.
    Early,
    /// A removal names an identifier two patients had.
    Removal,
    /// A merge names an identifier that may be over or had another holder, and the two
    /// patients differ.
    Merge,
}

impl Unclear {
    /// The answer in the words of FHIR R4.
    #[must_use]
    pub const fn in_fhir(self) -> &'static str {
        match self {
            Self::Another => {
                "nothing is stored: the patient who has this identifier has another given name and another birth year; check the identifier; if it passed on, send that patient first with the end of Patient.identifier.period; if one patient is to be corrected, send the name and the birth date in two requests"
            }
            Self::Whose => {
                "nothing is stored: two patients had this identifier, and the message does not say which it means; send Patient.identifier.period with it: one that includes today for the patient who has it now, the one sent before for a former patient"
            }
            Self::Early => {
                "nothing is stored: another patient has this identifier, and its period for this one has not begun; send that patient with the end of the period, and this one on the first day or later"
            }
            Self::Removal => {
                "nothing is removed: two patients had this identifier, and a removal does not say which it means; send the patient with the end of Patient.identifier.period instead"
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
                "nothing is stored: the patient who has this identifier has another given name and birth year; check it; if it passed on, send that patient first with the last day in CX-8; to correct one patient, send name and birth date in two messages"
            }
            Self::Whose | Self::Removal => {
                "nothing is stored: two patients had this identifier and the message does not say which it means; send it with a new MSH-10 and CX-7 and CX-8: days that include today for the patient who has it now, the days sent before for a former one"
            }
            Self::Early => {
                "nothing is stored: another patient has this identifier, and its first day for this one has not come; send that patient with the last day in CX-8, and this one on the first day or later with a new MSH-10"
            }
            Self::Merge => {
                "nothing is merged: one identifier may be over or had another patient, and the two differ in name, birth date or sex; send an A08 of the patient under the surviving one, then the A40 with a new MSH-10, or let a steward join them"
            }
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
            Unclear::Whose,
            Unclear::Early,
            Unclear::Removal,
            Unclear::Merge,
        ] {
            assert!(why.in_v2().chars().count() <= 250, "{why:?}");
        }
    }
}
