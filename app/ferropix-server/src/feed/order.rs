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

use crate::feed::attempt::{Identity, Revising};
use crate::feed::untaken::Why;
use crate::feed::whose::{Periods, start};
use crate::feed::write::{self, Carried};
use crate::store::StoreError;
use crate::store::record::RecordId;

/// The period held of the identifier a record is fed under.
#[derive(sqlx::FromRow)]
struct Filed {
    /// Its start and its end.
    period: String,
    /// Whether it ends.
    ends: bool,
    /// When the message was that stated it, in microseconds, `None` when it is not known.
    stated_at: Option<i64>,
}

/// How the periods a message states stand to the one held.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
struct Order {
    /// Whether the message is older than the one that stated the period held.
    older: bool,
    /// Whether it is newer.
    newer: bool,
    /// What its Source is told of its period.
    told: Option<Why>,
}

impl Filed {
    /// Reads the period held of `record`, `None` when none is.
    async fn read(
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
    /// Source is told when it takes a last day away and does not say that the number begins anew.
    fn order(&self, periods: &Periods, at: Option<Timestamp>) -> Order {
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
        let last = self.period.rsplit('/').next().unwrap_or_default();
        let open = longest.is_none_or(|one| one.over_from.is_none());
        // Another first day, or one after the last day: the number begins anew.
        let anew = !held_from.is_empty() && held_from != from;
        let renewed = !from.is_empty() && (anew || (!last.is_empty() && from > last));
        let told = if older {
            (stated != self.period).then_some(Why::Older)
        } else {
            (self.ends && open && !newer && !renewed).then_some(Why::Lifted)
        };
        Order { older, newer, told }
    }
}

/// What a message states of the identifier a record is fed under, against what is held of it.
pub(super) struct Standing {
    /// Its periods, `None` when it states none and when it is older than the period held.
    pub periods: Option<Box<Periods>>,
    /// Whether it states none.
    unstated: bool,
    /// How they stand to the one held.
    order: Order,
    /// The identifier as the message lists it, for a message that is newer. Boxed, so the other
    /// messages do not carry its size.
    listed: Option<Box<Carried>>,
}

impl Standing {
    /// Reads how the `periods` of the message of `revising` stand to the one held of the record
    /// `locked`, which is fed under `identity`, `None` for one of which none is held.
    ///
    /// A message that states none says nothing of the period sent before, which stands.
    pub(super) async fn read(
        transaction: &mut PgConnection,
        (locked, periods): (Option<RecordId>, Option<Box<Periods>>),
        (revising, identity): (&Revising<'_>, &Identity),
    ) -> Result<Self, StoreError> {
        let at = revising.stated.and_then(|stated| stated.at);
        let order = match (locked, periods.as_deref()) {
            (Some(record), Some(periods)) => {
                // Boxed, so the other messages do not carry its size.
                let filed = Box::pin(Filed::read(transaction, record)).await?;
                filed.map_or_else(Order::default, |filed| filed.order(periods, at))
            }
            _ => Order::default(),
        };
        Ok(Self {
            unstated: periods.is_none(),
            periods: periods.filter(|_periods| !order.older),
            order,
            listed: order
                .newer
                .then(|| identity.carried.iter().find(|one| is_own(identity, one)))
                .flatten()
                .cloned()
                .map(Box::new),
        })
    }

    /// Whether the message has the last word on the period, when a later one stated the
    /// identifiers `since` or not.
    const fn counts(&self, since: bool) -> bool {
        !since || self.order.newer
    }

    /// Puts the identifier as the message lists it into those `identity` carries, which a later
    /// message stated `since`, with no period of it.
    pub(super) fn renew(&self, since: bool, identity: &mut Identity) {
        if since && self.order.newer {
            let mut carried = std::mem::take(&mut identity.carried);
            carried.retain(|one| !is_own(identity, one));
            carried.extend(self.listed.as_deref().cloned());
            identity.carried = carried;
        }
    }

    /// Writes the period that lasts longest as the one held of `record`, stated by the
    /// message of `revising`.
    pub(super) async fn file(
        &self,
        transaction: &mut PgConnection,
        (record, revising): (RecordId, &Revising<'_>),
        since: bool,
    ) -> Result<(), StoreError> {
        let at = revising.stated.and_then(|stated| stated.at);
        match &self.periods {
            Some(periods) if self.counts(since) => {
                let ending = (periods.longest.as_ref(), at);
                // Boxed, so the other messages do not carry its size.
                Box::pin(write::end_own(transaction, record, ending)).await
            }
            _ => Ok(()),
        }
    }

    /// Returns what the Source is told of the period, `over` when the one sent before is over.
    pub(super) fn told(&self, since: bool, over: bool) -> Option<Why> {
        self.order
            .told
            .filter(|why| *why == Why::Older || !since)
            .or((over && self.unstated && !since).then_some(Why::Ended))
    }
}

/// Whether `one` is the identifier `identity` is fed under.
fn is_own(identity: &Identity, one: &Carried) -> bool {
    one.domain == identity.domain.id && one.hmac == identity.own
}
