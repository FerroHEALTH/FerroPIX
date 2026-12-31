// SPDX-FileCopyrightText: Cadasto B.V.
// SPDX-License-Identifier: BUSL-1.1

//! ERR-5, the code ITI-104 gives the same refusal, beside the text of ERR-8 (#1453).

use ferrobridge_hl7v2::ack::Error;
use ferrobridge_hl7v2::parse::{Field, Repetition, Segment};
use ihe_iti::pixm::refusal::FeedRefusal;

/// The coding system of ERR-5, for the codes of [`ihe_iti::pixm::refusal::FEED_REFUSAL`].
const SYSTEM: &str = "99PIX";

/// Writes `error` as an `ERR` with the code of `refusal` as its ERR-5, empty for none.
// NOTE: HL7 v2.5.1 §2.15.5.5: ERR-5 is a code of the application, of user-defined table 0533;
// table 0396 names a local coding system `99zzz`. The codes are our own design.
pub(super) fn segment(error: &Error, refusal: Option<FeedRefusal>) -> Segment {
    let plain = Segment::from(error);
    let Some(refusal) = refusal else {
        return plain;
    };
    let code = Field::from(Repetition::from_iter([refusal.code(), "", SYSTEM]));
    let mut fields = plain.fields().to_vec();
    if let Some(field) = fields.get_mut(4) {
        *field = code;
    }
    Segment::new(plain.id(), fields)
}
