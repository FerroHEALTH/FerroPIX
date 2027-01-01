// SPDX-FileCopyrightText: Cadasto B.V.
// SPDX-License-Identifier: BUSL-1.1

//! The last day of a number, and a message with the first day alone that is older or newer
//! than the one that stated it, behind `FERROPIX_E2E` (#1415, #1438). ITI-8 orders the messages by
//! EVN-2, and ITI-104 has no time of a message. No specification governs this: our own design.
//! Every name, date and identifier is synthetic.
#![expect(
    clippy::disallowed_types,
    reason = "the test seam: the bodies and answers are JSON values"
)]

use std::sync::atomic::{AtomicU32, Ordering};

use ferropix_server::hl7v2::cursor::Cursors;
use ferropix_testkit::containers::e2e_enabled;
use serde_json::{Value, json};

use super::hl7v2::left_out::told;
use super::hl7v2::{V2, bsn_cx, code};
use super::new_year::{Clock, asked, at, searched};
use super::one_number::{FIRST, SECOND, message, patient, removed, sent, taken};
use super::own_number::ended;
use super::pixm::{Harness, synthetic_seeds};
use super::told::warned;

/// The first day alone.
const OPEN: &str = "2010-01-01/";
/// The first and the last day, which is over.
const OVER: &str = "2010-01-01/2020-01-31";
/// The first day and a last day that is not over.
const LATER: &str = "2010-01-01/2999-12-31";

/// How many messages were sent, which gives each a control id of its own.
static SENT: AtomicU32 = AtomicU32::new(1);

/// `period` as FHIR states it, `null` for none.
fn stated(period: &str) -> Value {
    let (start, end) = period.split_once('/').unwrap_or_default();
    match (start, end) {
        ("", "") => Value::Null,
        (_, "") => json!({"start": start}),
        ("", _) => json!({"end": end}),
        _ => json!({"start": start, "end": end}),
    }
}

/// The period held of the record each patient has under the number, the one who has it first.
pub(super) async fn held(harness: &Harness) -> Vec<Option<String>> {
    sqlx::query_scalar("SELECT own_period FROM pix.source_record ORDER BY former, id")
        .fetch_all(harness.store.pool())
        .await
        .expect("the records")
}

/// Sends the first patient over ITI-8 with an EVN-2 of `recorded` on one day, for `period`, and
/// returns how many warnings the answer has. The number is listed once for each period between
/// two `+`.
pub(super) async fn event(v2: &V2, recorded: &str, period: &str) -> usize {
    event_of(v2, FIRST, recorded, period).await
}

/// Sends the patient `who`, a given name and a birth date, as [`event`] does.
pub(super) async fn event_of(v2: &V2, who: (&str, &str), recorded: &str, period: &str) -> usize {
    told(&answer_of(v2, who, recorded, period).await).len()
}

/// The answer to the message [`event_of`] sends, which is accepted.
pub(super) async fn answer_of(v2: &V2, who: (&str, &str), recorded: &str, period: &str) -> String {
    let digits = period.replace('-', "");
    let listed = digits.split('+').map(|period| {
        let (first, last) = period.split_once('/').unwrap_or_default();
        let number = format!("{}^^^{first}^{last}", bsn_cx(0));
        number.trim_end_matches('^').to_owned()
    });
    let number = listed.collect::<Vec<_>>().join("~");
    let recorded = if recorded.is_empty() {
        String::new()
    } else {
        format!("20261001{recorded}")
    };
    let control = format!("N-{}", SENT.fetch_add(1, Ordering::Relaxed));
    let text = message(("A08", &control, &recorded), &number, who, "");
    let answer = v2.send(&text).await;
    assert_eq!("AA", code(&answer), "{answer}");
    answer
}

/// How many of the numbers the records carry now have an end.
async fn ends(harness: &Harness) -> i64 {
    sqlx::query_scalar(
        "SELECT count(*) FROM pix.identifier_period p
         JOIN pix.source_record r ON r.id = p.record_id AND r.head_version = p.version
         WHERE p.over_at IS NOT NULL",
    )
    .fetch_one(harness.store.pool())
    .await
    .expect("a count")
}

/// Sends the first patient over ITI-104 for `period`, and returns how many warnings the answer
/// has.
pub(super) async fn put(harness: &Harness, period: &str) -> usize {
    let answer = sent(harness, 0, &patient(FIRST, 0, &stated(period))).await;
    assert!(answer.status.is_success(), "{}", answer.body);
    warned(&answer.json()["issue"]).len()
}

/// A server with both faces.
pub(super) async fn started() -> V2 {
    Box::pin(V2::start(Cursors::default())).await
}

#[tokio::test]
async fn in_iti_8_an_older_message_leaves_the_last_day_and_its_sender_is_told() {
    if !e2e_enabled() {
        return;
    }
    for (last, older) in [(OVER, OPEN), (LATER, OPEN), (LATER, OVER), (OPEN, LATER)] {
        let v2 = started().await;
        event(&v2, "100000", OPEN).await;
        event(&v2, "120000", last).await;
        assert_eq!(1, event(&v2, "110000", older).await, "{older} after {last}");
        assert_eq!(vec![Some(last.to_owned())], held(&v2.pix).await, "{older}");
    }
}

#[tokio::test]
async fn in_iti_8_the_next_patient_is_not_written_over_one_whose_first_message_came_again() {
    if !e2e_enabled() {
        return;
    }
    let v2 = started().await;
    event(&v2, "100000", OPEN).await;
    event(&v2, "120000", OVER).await;
    event(&v2, "100000", OPEN).await;
    taken(&v2.pix, 0, &patient(SECOND, 0, &Value::Null)).await;
    assert_eq!(vec![None, Some(OVER.to_owned())], held(&v2.pix).await);
}

#[tokio::test]
async fn in_iti_8_a_newer_message_with_the_first_day_alone_lifts_the_last_day() {
    if !e2e_enabled() {
        return;
    }
    for last in [OVER, LATER] {
        let v2 = started().await;
        event(&v2, "100000", last).await;
        assert_eq!(0, event(&v2, "120000", OPEN).await, "{last}");
        assert_eq!(vec![Some(OPEN.to_owned())], held(&v2.pix).await, "{last}");
    }
}

#[tokio::test]
async fn in_iti_8_a_message_is_older_or_newer_than_the_one_that_stated_the_last_day() {
    if !e2e_enabled() {
        return;
    }
    let v2 = started().await;
    event(&v2, "100000", LATER).await;
    // The newest message states no period, and says nothing of the last day.
    assert_eq!(0, event(&v2, "140000", "/").await);
    assert_eq!(vec![Some(LATER.to_owned())], held(&v2.pix).await);
    assert_eq!(0, event(&v2, "120000", OPEN).await);
    assert_eq!(vec![Some(OPEN.to_owned())], held(&v2.pix).await);
    assert_eq!(
        0,
        ends(&v2.pix).await,
        "the number the record carries has no end either"
    );
    // The message it lifted comes again.
    assert_eq!(1, event(&v2, "100000", LATER).await);
    assert_eq!(vec![Some(OPEN.to_owned())], held(&v2.pix).await);
}

#[tokio::test]
async fn in_iti_8_a_last_day_after_a_newer_message_without_days_is_held() {
    if !e2e_enabled() {
        return;
    }
    // Nothing is held of the number, or a period of the same moment.
    for before in ["", OPEN] {
        let v2 = started().await;
        if !before.is_empty() {
            event(&v2, "120000", before).await;
        }
        assert_eq!(0, event(&v2, "140000", "/").await, "{before}");
        assert_eq!(0, event(&v2, "120000", LATER).await, "{before}");
        assert_eq!(vec![Some(LATER.to_owned())], held(&v2.pix).await);
        assert_eq!(1, ends(&v2.pix).await, "the number the record carries ends");
        // An older one that comes after it changes nothing.
        assert_eq!(1, event(&v2, "110000", OPEN).await, "{before}");
        assert_eq!(vec![Some(LATER.to_owned())], held(&v2.pix).await);
    }
}

#[tokio::test]
async fn in_iti_8_the_next_patient_is_not_written_over_one_whose_last_day_came_late() {
    if !e2e_enabled() {
        return;
    }
    let v2 = started().await;
    event(&v2, "140000", "/").await;
    // The source is told that the day is over.
    assert_eq!(1, event(&v2, "120000", OVER).await);
    taken(&v2.pix, 0, &patient(SECOND, 0, &Value::Null)).await;
    assert_eq!(vec![None, Some(OVER.to_owned())], held(&v2.pix).await);
}

#[tokio::test]
async fn in_iti_8_the_next_patient_of_one_birth_date_is_another_one_after_a_late_last_day() {
    if !e2e_enabled() {
        return;
    }
    let v2 = started().await;
    event(&v2, "140000", "/").await;
    event(&v2, "120000", OVER).await;
    let twin = patient(("Nora", FIRST.1), 0, &Value::Null);
    taken(&v2.pix, 0, &twin).await;
    assert_eq!(vec![None, Some(OVER.to_owned())], held(&v2.pix).await);
}

#[tokio::test]
async fn in_iti_8_a_late_last_day_beside_a_period_of_no_known_time_is_told() {
    if !e2e_enabled() {
        return;
    }
    for (before, late) in [(OPEN, LATER), (LATER, OPEN), (OPEN, OVER), (OVER, OPEN)] {
        let v2 = started().await;
        // ITI-104 says no time.
        put(&v2.pix, before).await;
        event(&v2, "140000", "/").await;
        let ended = ends(&v2.pix).await;
        assert_eq!(1, event(&v2, "120000", late).await, "{late} after {before}");
        assert_eq!(vec![Some(before.to_owned())], held(&v2.pix).await, "{late}");
        assert_eq!(ended, ends(&v2.pix).await, "{late} after {before}");
        // Sent again as the newest it counts.
        event(&v2, "150000", late).await;
        assert_eq!(vec![Some(late.to_owned())], held(&v2.pix).await, "{before}");
    }
}

#[tokio::test]
async fn in_iti_8_a_last_day_older_than_a_number_listed_without_one_is_told() {
    if !e2e_enabled() {
        return;
    }
    let v2 = started().await;
    // The number is the patient's without an end, and was so in a period of before.
    event(&v2, "140000", &format!("{OVER}+/")).await;
    assert_eq!(vec![None], held(&v2.pix).await);
    assert_eq!(1, event(&v2, "120000", LATER).await);
    assert_eq!(vec![None], held(&v2.pix).await);
}

#[tokio::test]
async fn the_first_day_alone_of_no_known_time_lifts_the_last_day_and_the_sender_is_told() {
    if !e2e_enabled() {
        return;
    }
    // Over ITI-104, over ITI-8 without EVN-2 or in the same second, and over one after the other.
    for order in ["fhir", "none", "same", "fhir first", "iti-8 first"] {
        let v2 = started().await;
        let lifted = match order {
            "fhir" => {
                put(&v2.pix, LATER).await;
                put(&v2.pix, OPEN).await
            }
            "none" => {
                event(&v2, "100000", LATER).await;
                event(&v2, "", OPEN).await
            }
            "same" => {
                event(&v2, "100000", LATER).await;
                event(&v2, "100000", OPEN).await
            }
            "fhir first" => {
                put(&v2.pix, LATER).await;
                event(&v2, "100000", OPEN).await
            }
            _ => {
                event(&v2, "100000", LATER).await;
                put(&v2.pix, OPEN).await
            }
        };
        assert_eq!(1, lifted, "{order}");
        assert_eq!(vec![Some(OPEN.to_owned())], held(&v2.pix).await, "{order}");
        // Sent again it lifts nothing.
        assert_eq!(0, put(&v2.pix, OPEN).await, "{order}");
    }
}

#[tokio::test]
async fn the_upgrade_marks_a_number_that_was_removed_and_sent_again() {
    if !e2e_enabled() {
        return;
    }
    let harness = Harness::start(synthetic_seeds()).await;
    let first = |index| patient(FIRST, index, &ended());
    taken(&harness, 0, &first(0)).await;
    assert!(removed(&harness).await.status.is_success());
    taken(&harness, 0, &first(0)).await;
    taken(&harness, 1, &patient(SECOND, 1, &Value::Null)).await;
    let marks = "SELECT reissued FROM pix.source_record ORDER BY created_at, id";
    let read = async || -> Vec<Option<bool>> {
        sqlx::query_scalar(marks)
            .fetch_all(harness.store.pool())
            .await
            .expect("the marks")
    };
    let pool = harness.store.pool();
    // As v0.0.77 left it.
    sqlx::query("UPDATE pix.source_record SET reissued = NULL")
        .execute(pool)
        .await
        .expect("the store of before");
    sqlx::raw_sql(include_str!(
        "../../../migrations/0114_order_of_periods.sql"
    ))
    .execute(pool)
    .await
    .expect("the migration, a second time");
    assert_eq!(vec![Some(false), None], read().await);
    let served: String = sqlx::query_scalar(
        "SELECT tgenabled::text FROM pg_catalog.pg_trigger WHERE tgname = 'source_record_served'",
    )
    .fetch_one(pool)
    .await
    .expect("the trigger");
    assert_eq!("O", served, "a change of a record serves its person again");
}

/// Whether ITI-83 and ITI-78 find the first patient by the number, and how many numbers the
/// record carries.
pub(super) async fn finds(harness: &Harness) -> (bool, usize, i64) {
    let carried = sqlx::query_scalar(
        "SELECT count(*) FROM pix.carried_identifier c
         JOIN pix.source_record r ON r.id = c.record_id AND r.head_version = c.version",
    )
    .fetch_one(harness.store.pool())
    .await
    .expect("a count");
    let answer = asked(harness, 0).await;
    let found = searched(harness, 0).await.len();
    (answer.status.is_success(), found, carried)
}

/// The first day of a period that has begun, and one of a period that has not.
const BEGUN: &str = "2021-01-01/";
pub(super) const AHEAD: &str = "3000-01-01/";

#[tokio::test]
async fn in_iti_8_the_period_before_the_one_held_leaves_it_after_the_new_year() {
    if !e2e_enabled() {
        return;
    }
    for before in ["/2020-12-31", "2020-01-01/2020-12-31"] {
        let v2 = started().await;
        event(&v2, "080000", before).await;
        event(&v2, "100000", BEGUN).await;
        assert_eq!(1, event(&v2, "120000", before).await, "{before} is told");
        assert_eq!(vec![Some(BEGUN.to_owned())], held(&v2.pix).await);
        assert_eq!((true, 1, 1), finds(&v2.pix).await, "{before}");
    }
}

#[tokio::test]
async fn in_iti_8_the_period_before_the_one_held_leaves_it_before_the_new_year() {
    if !e2e_enabled() {
        return;
    }
    for before in ["/2999-12-31", "2020-01-01/2999-12-31"] {
        let v2 = started().await;
        event(&v2, "080000", before).await;
        event(&v2, "100000", AHEAD).await;
        assert_eq!(1, event(&v2, "120000", before).await, "{before} is told");
        Clock::of(&v2.pix).to(at("3000-01-02T08:00:00Z")).await;
        assert_eq!(vec![Some(AHEAD.to_owned())], held(&v2.pix).await);
        assert_eq!((true, 1, 1), finds(&v2.pix).await, "{before}");
    }
}

#[tokio::test]
async fn in_iti_104_the_period_before_the_one_held_leaves_it() {
    if !e2e_enabled() {
        return;
    }
    let v2 = started().await;
    put(&v2.pix, BEGUN).await;
    assert_eq!(1, put(&v2.pix, "2020-01-01/2020-12-31").await, "it is told");
    assert_eq!(vec![Some(BEGUN.to_owned())], held(&v2.pix).await);
    assert_eq!((true, 1, 1), finds(&v2.pix).await);
}

#[tokio::test]
async fn in_iti_8_a_number_with_a_wrong_first_day_ends_once_the_right_one_is_sent() {
    if !e2e_enabled() {
        return;
    }
    let v2 = started().await;
    event(&v2, "100000", BEGUN).await;
    assert_eq!(0, event(&v2, "120000", OPEN).await);
    assert_eq!(1, event(&v2, "130000", OVER).await, "the number is over");
    assert_eq!(vec![Some(OVER.to_owned())], held(&v2.pix).await);
    assert_eq!((false, 0, 0), finds(&v2.pix).await);
}

#[tokio::test]
async fn in_iti_8_an_old_message_with_the_former_name_after_the_last_day_begins_no_patient() {
    if !e2e_enabled() {
        return;
    }
    let v2 = started().await;
    let former = ("Mirjam", FIRST.1);
    event_of(&v2, former, "100000", OPEN).await;
    event(&v2, "120000", LATER).await;
    Clock::of(&v2.pix).to(at("3000-01-02T08:00:00Z")).await;
    event_of(&v2, former, "100000", OPEN).await;
    assert_eq!(vec![Some(LATER.to_owned())], held(&v2.pix).await);
    let given: String = sqlx::query_scalar(
        "SELECT v.demographics #>> '{name,0,given,0}'
         FROM pix.source_record r
         JOIN pix.source_record_version v ON v.record_id = r.id AND v.version = r.head_version",
    )
    .fetch_one(v2.pix.store.pool())
    .await
    .expect("one record");
    assert_eq!(FIRST.0, given, "the new name stands");
    // The next patient, by another first day, still has a record of their own.
    event_of(&v2, SECOND, "130000", "2020-02-01/").await;
    assert_eq!(2, held(&v2.pix).await.len(), "a second patient");
}
