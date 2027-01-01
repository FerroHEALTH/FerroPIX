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

use std::cmp::Ordering;

use jiff::Timestamp;
use sqlx::PgConnection;

use crate::feed::attempt::{Identity, Revising};
use crate::feed::untaken::Why;
use crate::feed::whose::periods::{Periods, start};
use crate::feed::write::{self, Carried};
use crate::store::StoreError;
use crate::store::record::RecordId;

/// The period held of the identifier a record is fed under.
#[derive(sqlx::FromRow)]
struct Filed {
    /// Its start and its end, empty when the message stated that it has none.
    period: String,
    /// Whether it ends.
    ends: bool,
    /// Whether it is over.
    over: bool,
    /// When the message was that stated it, in microseconds, `None` when it is not known.
    stated_at: Option<i64>,
}

/// When a message with a period is, against the one that stated the period held.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
enum Age {
    /// Before it.
    Older,
    /// One of the two has no time, so the one that arrived last counts.
    #[default]
    Unknown,
    /// Not before it. A message with a time is of this age when no period is held as well.
    Later,
}

/// How the periods a message states stand to the one held.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
struct Order {
    /// When the message is.
    age: Age,
    /// Whether it states another period than the one held.
    other: bool,
    /// What its Source is told of its period when it counts, or is older.
    told: Option<Why>,
    /// Whether it takes back a last day that was over and does not say that it is the later one.
    lifts: bool,
}

impl Filed {
    /// Reads the period held of `record`, `None` when no message stated one.
    async fn read(
        connection: &mut PgConnection,
        record: RecordId,
    ) -> Result<Option<Self>, StoreError> {
        let filed = sqlx::query_as(
            "SELECT coalesce(own_period, '') AS period, own_over_at IS NOT NULL AS ends,
                    coalesce(own_over_at <= now(), false) AS over,
                    (extract(epoch FROM own_stated_at) * 1000000)::bigint AS stated_at
             FROM pix.source_record WHERE id = $1 AND (own_period IS NOT NULL OR own_stated_at IS NOT NULL)",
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
    /// A period that ends before the first day held is the one before it, whatever its time.
    fn order(&self, periods: &Periods, at: Option<Timestamp>) -> Order {
        let longest = periods.longest.as_ref();
        let stated = longest.map_or("", |one| one.period.as_str());
        let (held_from, from) = (start(&self.period), start(stated));
        let ends = stated.rsplit('/').next().unwrap_or_default();
        if !ends.is_empty() && ends < held_from && !held_from.starts_with(ends) {
            return Order {
                age: Age::Older,
                other: true,
                told: Some(Why::Before),
                lifts: false,
            };
        }
        let compared = at
            .zip(self.stated_at)
            .map(|(at, held)| at.as_microsecond().cmp(&held));
        let age = match compared {
            None => Age::Unknown,
            Some(Ordering::Less) => Age::Older,
            Some(_) => Age::Later,
        };
        let newer = compared.is_some_and(Ordering::is_gt);
        let last = self.period.rsplit('/').next().unwrap_or_default();
        let open = longest.is_none_or(|one| one.over_from.is_none());
        // Another first day, or one after the last day: the number begins anew.
        let anew = !held_from.is_empty() && held_from != from;
        let renewed = !from.is_empty() && (anew || (!last.is_empty() && from > last));
        let other = stated != self.period;
        let told = if age == Age::Older {
            other.then_some(Why::Older)
        } else {
            (self.ends && open && !newer && !renewed).then_some(Why::Lifted)
        };
        Order {
            age,
            other,
            lifts: self.over && told == Some(Why::Lifted),
            told,
        }
    }
}

/// What a message states of the identifier a record is fed under, against what is held of it.
pub(super) struct Standing {
    /// Its periods, `None` when it states none and when they do not count.
    pub periods: Option<Box<Periods>>,
    /// Whether it states none.
    unstated: bool,
    /// How they stand to the one held.
    order: Order,
    /// The identifier as the message lists it, for one that is not older. Boxed, so the other
    /// messages do not carry its size.
    listed: Option<Box<Carried>>,
}

impl Standing {
    /// Reads how the `periods` of the message of `revising` stand to the one held of the record
    /// `locked`, which is fed under `identity`.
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
                // With no period held there is none the message can be older than.
                filed.map_or_else(
                    || Order {
                        age: at.map_or(Age::Unknown, |_at| Age::Later),
                        ..Order::default()
                    },
                    |filed| filed.order(periods, at),
                )
            }
            _ => Order::default(),
        };
        Ok(Self {
            unstated: periods.is_none(),
            periods: periods.filter(|_periods| order.age != Age::Older),
            order,
            listed: (order.age == Age::Later)
                .then(|| identity.carried.iter().find(|one| is_own(identity, one)))
                .flatten()
                .cloned()
                .map(Box::new),
        })
    }

    /// Puts the identifier back into those `identity` carries when the message states the period
    /// before the one held of it, as for a message that states none.
    pub(super) fn keep(&self, identity: &mut Identity) {
        if self.order.told != Some(Why::Before) {
            return;
        }
        let own = Carried {
            domain: identity.domain.id,
            kind: identity.domain.kind,
            sensitive: identity.domain.sensitive,
            value: identity.value.clone(),
            hmac: identity.own,
            given: None,
            validity: None,
        };
        list(identity, Some(own));
    }

    /// Holds the periods against the identifiers `identity` carries, which a later message stated
    /// with no period of this one: a period that counts is put into them, and one that is not
    /// known to be the later one does not count. Returns whether it was one that does not.
    pub(super) fn renew(&mut self, identity: &mut Identity) -> bool {
        match self.order.age {
            Age::Later => {
                list(identity, self.listed.as_deref().cloned());
            }
            Age::Unknown if self.periods.take().is_some() => {
                self.order.told = self.order.other.then_some(Why::Unordered);
                return true;
            }
            Age::Unknown | Age::Older => {}
        }
        false
    }

    /// Writes the period that lasts longest as the one held of `record`, stated by the
    /// message of `revising`.
    pub(super) async fn file(
        &self,
        transaction: &mut PgConnection,
        record: RecordId,
        revising: &Revising<'_>,
    ) -> Result<(), StoreError> {
        let at = revising.stated.and_then(|stated| stated.at);
        match &self.periods {
            Some(periods) => {
                let ending = (periods.longest.as_ref(), at, self.order.lifts);
                // Boxed, so the other messages do not carry its size.
                Box::pin(write::end_own(transaction, record, ending)).await
            }
            None => Ok(()),
        }
    }

    /// Returns what the Source is told of the period, `over` when the one sent before is over.
    pub(super) fn told(&self, since: bool, over: bool) -> Option<Why> {
        self.order
            .told
            .or((over && self.unstated && !since).then_some(Why::Ended))
    }
}

/// Puts `own` in the place of the identifier `identity` is fed under among those it carries.
fn list(identity: &mut Identity, own: Option<Carried>) {
    let mut carried = std::mem::take(&mut identity.carried);
    carried.retain(|one| !is_own(identity, one));
    carried.extend(own);
    identity.carried = carried;
}

/// Whether `one` is the identifier `identity` is fed under.
fn is_own(identity: &Identity, one: &Carried) -> bool {
    one.domain == identity.domain.id && one.hmac == identity.own
}
