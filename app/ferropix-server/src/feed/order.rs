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

use crate::feed::ahead::{self, own_ahead};
use crate::feed::attempt::{Identity, Revising};
use crate::feed::untaken::Why;
use crate::feed::whose::periods::{Periods, start};
use crate::feed::write::{self, Carried, Locked};
use crate::store::StoreError;
use crate::store::identifier::{Ending, last_day};
use crate::store::record::{DomainId, RecordId};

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
    /// The period that waits beside the record, `None` when none does.
    ahead: Option<String>,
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
    /// Whether the last day held stands until the period it states begins (#1439), or the one it
    /// states that is over does ([`Standing::ended`]).
    waits: bool,
}

impl Filed {
    /// Reads the period held of `record`, `None` when no message stated one.
    async fn read(
        connection: &mut PgConnection,
        record: RecordId,
    ) -> Result<Option<Self>, StoreError> {
        let filed = sqlx::query_as(concat!(
            "SELECT coalesce(own_period, '') AS period, own_over_at IS NOT NULL AS ends,
                    coalesce(own_over_at <= now(), false) AS over,
                    (extract(epoch FROM own_stated_at) * 1000000)::bigint AS stated_at, ",
            own_ahead!("r"),
            " AS ahead
             FROM pix.source_record r
             WHERE r.id = $1 AND (own_period IS NOT NULL OR own_stated_at IS NOT NULL)",
        ))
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
    /// One that has still to begin leaves the last day held until then.
    fn order(&self, periods: &Periods, at: Option<Timestamp>) -> Order {
        let longest = periods.longest.as_ref();
        let stated = longest.map_or("", |one| one.period.as_str());
        let (held_from, from) = (start(&self.period), start(stated));
        let ends = stated.rsplit('/').next().unwrap_or_default();
        let next = self.ahead.as_deref().unwrap_or_default();
        let before = |first: &str| !ends.is_empty() && ends < first && !first.starts_with(ends);
        if before(held_from) || before(start(next)) {
            return Order {
                age: Age::Older,
                other: true,
                told: Some(Why::Before),
                ..Order::default()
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
        // A later first day, or one after the last day, says itself that the day is another one.
        let follows = (!held_from.is_empty() && from > held_from) || from > last;
        let replaced = !last.is_empty() && !ends.is_empty() && ends != last && !follows;
        let told = match age {
            Age::Older => (other && stated != next).then_some(Why::Older),
            _ if newer || !self.ends => None,
            _ if open => (!renewed).then_some(Why::Lifted),
            _ if replaced => last_day(last).map(Why::Replaced),
            _ => None,
        };
        // A period held that has not begun itself is corrected, unless the next one follows it.
        let begun = next != self.period || (!last.is_empty() && from > last);
        Order {
            age,
            other,
            lifts: self.over && told == Some(Why::Lifted),
            told,
            waits: (self.ends || periods.over.is_some()) && periods.later() && begun,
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
                        waits: periods.over.is_some() && periods.later(),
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

    /// Whether the end held of the identifier stands: the message states no period that counts,
    /// or one that begins after it.
    pub(super) fn stands(&self) -> bool {
        self.periods.is_none() || self.order.waits
    }

    /// Returns the period the message states that is over, when the other one it states has still
    /// to begin: what its Source says is over ends at once, whatever last day is held (#1439).
    pub(super) fn ended(&self) -> Option<&Ending> {
        let periods = self.periods.as_deref().filter(|_one| self.order.waits)?;
        periods.over.as_ref()
    }

    /// Whether the message states a period that counts and has still to begin.
    pub(super) fn later(&self) -> bool {
        self.periods.as_deref().is_some_and(Periods::later)
    }

    /// Whether the periods the message states come after what is held: it is not an older one. A
    /// period that ended before the next one begins is, whatever its time.
    pub(super) fn leads(&self) -> bool {
        self.order.told != Some(Why::Older)
    }

    /// Returns the first moment at which the period of `one` may be over when it is the one the
    /// message states of the identifier `own` it feeds.
    pub(super) fn doubt(&self, own: (DomainId, [u8; 32]), one: &Carried) -> Option<Timestamp> {
        let longest = self.periods.as_ref()?.longest.as_ref()?;
        let stated = one.validity.as_ref()?.period == longest.period;
        longest
            .doubt_from
            .filter(|_from| stated && own == (one.domain, one.hmac))
    }

    /// Puts the identifier back into those `identity` carries when the message states the period
    /// before the one held of it, as for a message that states none, or one that begins after it.
    pub(super) fn keep(&self, identity: &mut Identity) {
        if self.order.told == Some(Why::Before) || self.order.waits {
            Self::put(identity);
        }
    }

    /// Puts the identifier `identity` is fed under into those it carries, with no period.
    fn put(identity: &mut Identity) {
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
    /// with no period of this one: a period that counts is put into them, one that has still to
    /// begin leaves the identifier there, and one that is not known to be the later one does not
    /// count. Returns whether the end held stands.
    pub(super) fn renew(&mut self, identity: &mut Identity) -> bool {
        match self.order.age {
            Age::Later if self.later() => {
                Self::put(identity);
                return self.order.waits;
            }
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
    /// message of `revising`. One that waits for the last day held leaves it, and one that is
    /// stated beside a period that is over waits behind that one.
    pub(super) async fn file(
        &self,
        transaction: &mut PgConnection,
        record: RecordId,
        revising: &Revising<'_>,
    ) -> Result<(), StoreError> {
        let at = revising.stated.and_then(|stated| stated.at);
        match &self.periods {
            Some(_) if self.order.waits && self.ended().is_none() => {
                Ok(write::stated_own(transaction, record, at).await?)
            }
            Some(periods) => {
                let held = self.ended().or(periods.longest.as_ref());
                let ending = (held, at, self.order.lifts);
                // Boxed, so the other messages do not carry its size.
                Box::pin(write::end_own(transaction, record, ending)).await
            }
            None => Ok(()),
        }
    }

    /// Keeps the next periods of the identifier `record` is fed under, which waited beside the
    /// version before `version`, as far as the message says nothing else of them.
    pub(super) async fn stay(
        &self,
        transaction: &mut PgConnection,
        (record, version): (&Locked, i32),
    ) -> Result<(), StoreError> {
        // Without a period held none waits.
        if record.ending.is_none() {
            return Ok(());
        }
        let from = self.periods.as_deref().map(|periods| {
            let stated = periods.longest.as_ref().filter(|_one| periods.later());
            stated.map_or("", |one| start(&one.period))
        });
        ahead::stay(transaction, record.id, (record.head, version), from).await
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
