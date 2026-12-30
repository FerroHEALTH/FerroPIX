// SPDX-FileCopyrightText: Cadasto B.V.
// SPDX-License-Identifier: BUSL-1.1

//! Which of two messages has the last word on the period of the identifier a record is fed
//! under (#1415).
//!
//! An old message that states the first day alone would take away the last day a later one
//! stated, and the next patient is then written over this one. So the period of an ITI-8
//! message stands against one with an older EVN-2. An ITI-104 request says no time: FHIR R4
//! §3.1.0.4 has the server ignore a `meta.lastUpdated` that is sent. No specification says
//! which period stands: our own design.
// NOTE: HL7 v2.5.1 §3.4.1.2: EVN-2 is by default "the system date/time when the transaction
// was entered". EVN-6 (§3.4.1.6) is when the event occurred and MSH-7 (§2.15.9.7) when the
// message was created, so neither orders what was entered.

use jiff::Timestamp;
use sqlx::PgConnection;

use crate::feed::untaken::Why;
use crate::feed::whose::{Periods, start};
use crate::store::StoreError;
use crate::store::record::RecordId;

/// The period held of the identifier a record is fed under.
#[derive(sqlx::FromRow)]
pub(super) struct Filed {
    /// Its start and its end.
    period: String,
    /// Whether it ends.
    ends: bool,
    /// When the message was that stated it, in microseconds, `None` when it is not known.
    stated_at: Option<i64>,
}

/// How the periods a message states stand to the one held.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(super) struct Order {
    /// Whether the message is older than the one that stated the period held.
    pub older: bool,
    /// Whether it is newer.
    pub newer: bool,
    /// What its Source is told of its period.
    pub told: Option<Why>,
}

impl Filed {
    /// Reads the period held of `record`, `None` when none is.
    pub(super) async fn read(
        connection: &mut PgConnection,
        record: RecordId,
    ) -> Result<Option<Self>, StoreError> {
        let filed = sqlx::query_as(
            "SELECT own_period AS period, own_over_at IS NOT NULL AS ends,
                    (extract(epoch FROM own_stated_at) * 1000000)::bigint AS stated_at
             FROM pix.source_record WHERE id = $1 AND own_period IS NOT NULL",
        )
        .bind(record.uuid())
        .fetch_optional(connection)
        .await?;
        Ok(filed)
    }

    /// Returns how `periods` of a message of the time `at` stand to it.
    ///
    /// Of two messages of one time, or of an unknown one, the one that arrived last counts. Its
    /// Source is told when it takes a last day away and names no other first day.
    pub(super) fn order(&self, periods: &Periods, at: Option<Timestamp>) -> Order {
        let compared = at
            .zip(self.stated_at)
            .map(|(at, held)| at.as_microsecond().cmp(&held));
        let (older, newer) = (
            compared.is_some_and(std::cmp::Ordering::is_lt),
            compared.is_some_and(std::cmp::Ordering::is_gt),
        );
        let longest = periods.longest.as_ref();
        let stated = longest.map_or("", |one| one.period.as_str());
        let (held_from, from) = (start(&self.period), start(stated));
        let open = longest.is_none_or(|one| one.over_from.is_none());
        let renewed = !held_from.is_empty() && !from.is_empty() && held_from != from;
        let told = if older {
            (stated != self.period).then_some(Why::Older)
        } else {
            (self.ends && open && !newer && !renewed).then_some(Why::Lifted)
        };
        Order { older, newer, told }
    }
}
