// SPDX-FileCopyrightText: Cadasto B.V.
// SPDX-License-Identifier: BUSL-1.1

//! A patient of whom no given name or no full birth date is known, under a number that was
//! removed once or that another patient had (#1417, #1433), behind `FERROPIX_E2E`. No
//! specification governs this: our own design. Every name, date and identifier is synthetic.
#![expect(
    clippy::disallowed_types,
    reason = "the test seam: the bodies and answers are JSON values"
)]

use ferropix_server::feed::unclear::Unclear;
use ferropix_server::feed::{FeedError, Feeder};
use ferropix_server::store::outbox::Wake;
use ferropix_testkit::containers::e2e_enabled;
use ihe_iti::pixm::server::feed::Feed;
use ihe_iti::server::format::Format;
use serde_json::json;

use super::BSN_SYSTEM;
use super::bsn;
use super::fed_message::{AHEAD, FACES, Face, ILSE, MIRA, Message, Sent};
use super::feed_sender::{feeding, rows, subscribe};
use super::feeds::{Fed, condition, context};
use super::told::warned;

/// A first day of the number, another one, and a period of it that is over.
const SINCE: (&str, &str) = ("2021-01-01", "");
const LATER: (&str, &str) = ("2022-01-01", "");
const OVER: (&str, &str) = ("2010-01-01", "2020-01-31");

/// Mira without a full birth date, and without a given name.
const LITTLE: [Message; 2] = [MIRA.born("1950"), MIRA.given("")];

/// The code of a message that waits for a data steward.
const KEPT: &str = "kept-for-data-steward";

/// A child born lately who has no name yet.
const CHILD: Message = MIRA.given("").born("2026-12-20");

/// Sends `message`, which is taken.
async fn applied(sent: &mut Sent, message: Message) {
    assert!(sent.send(message).await.is_some(), "{message:?}");
}

/// Every row the store holds of the records, their numbers and their periods.
async fn stored(sent: &Sent) -> String {
    rows_but(sent, "").await
}

/// As [`stored`], without whether a question stands on a record, which a message that waits alone
/// changes.
async fn held(sent: &Sent) -> String {
    rows_but(sent, "standing").await
}

/// Every row of the records, their numbers and their periods, without the column `column` of a
/// record.
async fn rows_but(sent: &Sent, column: &str) -> String {
    sqlx::query_scalar(
        "SELECT concat_ws(E'\\n',
             (SELECT jsonb_agg(to_jsonb(r) - $1::text ORDER BY r.id) FROM pix.source_record r),
             (SELECT jsonb_agg(to_jsonb(v) ORDER BY v.record_id, v.version)
              FROM pix.source_record_version v),
             (SELECT jsonb_agg(to_jsonb(c) ORDER BY c.id) FROM pix.carried_identifier c),
             (SELECT jsonb_agg(to_jsonb(p) ORDER BY p.carried_id) FROM pix.identifier_period p),
             (SELECT jsonb_agg(to_jsonb(a) ORDER BY a.id) FROM pix.identifier_ahead a),
             (SELECT jsonb_agg(to_jsonb(l) ORDER BY l.id) FROM pix.link l),
             (SELECT jsonb_agg(to_jsonb(c) ORDER BY c.id) FROM pix.candidate c),
             (SELECT jsonb_agg(to_jsonb(c) ORDER BY c.record_id)
              FROM pix.record_confidentiality c))",
    )
    .bind(column)
    .fetch_one(sent.store().pool())
    .await
    .expect("the store reads")
}

/// Sends `message`, which is taken as known with a warning at each of `fields`: nothing of it
/// is stored.
async fn known(sent: &mut Sent, message: Message, fields: &[&'static str]) {
    let before = stored(sent).await;
    sent.taken(message, fields).await;
    assert_eq!(before, stored(sent).await, "{message:?}");
}

#[tokio::test]
async fn a_patient_of_whom_little_is_known_gets_the_record_back_after_a_removal() {
    if !e2e_enabled() {
        return;
    }
    for face in FACES {
        for who in LITTLE {
            let mut sent = Sent::start(face).await;
            applied(&mut sent, who).await;
            sent.remove(who).await;
            applied(&mut sent, who).await;
            sent.has(who, 1).await;
            known(&mut sent, who, &[]).await;
            // Whoever differs in one thing is not taken for them.
            for other in [
                who.family("Verschuur"),
                who.born("1951"),
                who.sex("male"),
                MIRA,
            ] {
                sent.refused(other).await;
            }
        }
    }
}

/// Holds that after a removal each message that says more than what is held of `who` begins a
/// new record.
async fn says_more(who: Message) {
    for face in FACES {
        for more in [who.on(SINCE), who.national(1), who.died()] {
            let mut sent = Sent::start(face).await;
            applied(&mut sent, who).await;
            sent.remove(who).await;
            applied(&mut sent, more).await;
            sent.has(who, 2).await;
        }
    }
}

#[tokio::test]
async fn after_a_removal_a_message_without_a_full_birth_date_that_says_more_begins_a_new_record() {
    if e2e_enabled() {
        says_more(LITTLE[0]).await;
    }
}

#[tokio::test]
async fn after_a_removal_a_message_without_a_given_name_that_says_more_begins_a_new_record() {
    if e2e_enabled() {
        says_more(LITTLE[1]).await;
    }
}

#[tokio::test]
async fn with_the_first_day_sent_after_a_removal_a_patient_of_whom_little_is_known_is_corrected() {
    if !e2e_enabled() {
        return;
    }
    for face in FACES {
        for who in LITTLE {
            let mut sent = Sent::start(face).await;
            applied(&mut sent, who).await;
            sent.remove(who).await;
            applied(&mut sent, who.on(SINCE)).await;
            applied(&mut sent, who.family("Proefsma").on(SINCE)).await;
            sent.has(who.family("Proefsma"), 2).await;
        }
    }
}

#[tokio::test]
async fn a_message_that_says_little_stores_no_day_no_number_and_no_death() {
    if !e2e_enabled() {
        return;
    }
    for face in FACES {
        for who in LITTLE {
            let mut sent = Sent::start(face).await;
            applied(&mut sent, ILSE.on(OVER)).await;
            applied(&mut sent, who).await;
            sent.has(who, 2).await;
            known(&mut sent, who, &[]).await;
            known(&mut sent, who.national(1), &["number"]).await;
            let before = held(&sent).await;
            sent.refused_for(who.on(SINCE), KEPT).await;
            sent.refused_for(who.died(), KEPT).await;
            assert_eq!(before, held(&sent).await, "a data steward is asked");
            // The day was not stored, so it proves nothing for the next message.
            sent.refused(who.family("Proefsma").on(SINCE)).await;
        }
    }
}

#[tokio::test]
async fn a_message_that_says_little_leaves_the_first_day_and_the_death_held() {
    if !e2e_enabled() {
        return;
    }
    for face in FACES {
        for who in LITTLE {
            let mut sent = Sent::start(face).await;
            applied(&mut sent, ILSE.on(OVER)).await;
            applied(&mut sent, who.died().on(SINCE)).await;
            known(&mut sent, who.died(), &[]).await;
            known(&mut sent, who.died().on(LATER), &["number"]).await;
            known(&mut sent, who.lives(), &["death"]).await;
            // An ITI-104 request states the whole patient, and an ITI-8 message what it holds.
            let left_out: &[&str] = if face == Face::Fhir { &["death"] } else { &[] };
            known(&mut sent, who, left_out).await;
        }
    }
}

#[tokio::test]
async fn in_iti_8_a_father_without_a_birth_date_is_not_written_over_the_son() {
    if !e2e_enabled() {
        return;
    }
    let mut sent = Sent::start(Face::V2).await;
    applied(&mut sent, MIRA).await;
    sent.remove(MIRA).await;
    applied(&mut sent, MIRA).await;
    // The first day is new, so a data steward is asked whether the father has the number now.
    let before = held(&sent).await;
    sent.refused_for(MIRA.born("").on(SINCE), KEPT).await;
    assert_eq!(before, held(&sent).await, "nothing is written over the son");
    sent.refused(MIRA.born("1920-05-06").on(SINCE)).await;
    sent.has(MIRA, 1).await;
}

#[tokio::test]
async fn under_a_number_that_may_be_over_a_message_that_says_little_begins_a_new_record() {
    if !e2e_enabled() {
        return;
    }
    for face in FACES {
        for who in LITTLE {
            for days in [("", ""), SINCE] {
                let mut sent = Sent::start(face).await;
                applied(&mut sent, who.on(AHEAD)).await;
                sent.new_year().await;
                applied(&mut sent, who.on(days)).await;
                sent.has(who, 2).await;
            }
        }
    }
}

#[tokio::test]
async fn a_confidentiality_in_a_message_that_says_little_is_not_stored_and_told() {
    if !e2e_enabled() {
        return;
    }
    let who = LITTLE[0];
    let mut sent = Sent::start(Face::Fhir).await;
    applied(&mut sent, ILSE.on(OVER)).await;
    applied(&mut sent, who).await;
    let before = stored(&sent).await;
    let mut patient = who.patient();
    patient["meta"] = json!({"security": [{
        "system": "http://terminology.hl7.org/CodeSystem/v3-Confidentiality",
        "code": "R"
    }]});
    let body = serde_json::from_value(patient).expect("a patient");
    let answer = sent.pix().feed(BSN_SYSTEM, bsn(0).expose(), &body).await;
    assert!(answer.status.is_success(), "{}", answer.body);
    let places: Vec<String> = warned(&answer.json()["issue"])
        .into_iter()
        .map(|(place, _code)| place)
        .collect();
    assert_eq!(vec!["Patient.meta.security".to_owned()], places);
    assert_eq!(before, stored(&sent).await);
}

#[tokio::test]
async fn a_message_that_says_little_and_fits_a_former_holder_is_refused() {
    if !e2e_enabled() {
        return;
    }
    for face in FACES {
        // The twin who had the number has a name, or has none either.
        for twin in [CHILD.given("Mira"), CHILD] {
            let mut sent = Sent::start(face).await;
            applied(&mut sent, twin.on(OVER)).await;
            applied(&mut sent, CHILD).await;
            sent.has(CHILD, 2).await;
            sent.refused(CHILD.on(SINCE)).await;
            sent.refused(CHILD).await;
        }
        // A brother is not the sister who had it.
        let mut sent = Sent::start(face).await;
        applied(&mut sent, CHILD.on(OVER)).await;
        applied(&mut sent, CHILD.sex("male")).await;
        known(&mut sent, CHILD.sex("male"), &[]).await;
    }
}

#[tokio::test]
async fn a_nameless_child_is_not_given_the_record_of_a_twin_that_was_removed() {
    if !e2e_enabled() {
        return;
    }
    for face in FACES {
        let mut sent = Sent::start(face).await;
        applied(&mut sent, CHILD).await;
        sent.remove(CHILD).await;
        applied(&mut sent, CHILD).await;
        sent.has(CHILD, 2).await;
        sent.refused(CHILD.on(SINCE)).await;
        // With the first day in the first message after the removal the child can be named.
        let mut sent = Sent::start(face).await;
        applied(&mut sent, CHILD).await;
        sent.remove(CHILD).await;
        applied(&mut sent, CHILD.on(SINCE)).await;
        applied(&mut sent, CHILD.given("Nora").on(SINCE)).await;
        sent.has(CHILD.given("Nora"), 2).await;
    }
}

#[tokio::test]
async fn a_message_that_says_little_is_nobodys_while_a_question_waits() {
    if !e2e_enabled() {
        return;
    }
    for face in FACES {
        let mut sent = Sent::start(face).await;
        let since = (OVER.0, "");
        applied(&mut sent, CHILD.given("Mira").on(OVER)).await;
        // The last day is taken back by a message that does not say that it is the later one.
        applied(&mut sent, CHILD.given("Mira").on(since)).await;
        // The name was of her twin, so it is taken back as well.
        applied(&mut sent, CHILD.on(since)).await;
        // The number can be the next patient's, so a data steward is asked, as before.
        sent.refused(CHILD).await;
        sent.refused(CHILD.given("Nora")).await;
        sent.refused(CHILD).await;
    }
}

/// How many of the records held are of a dead patient, and of how many the sex is held.
async fn dead_and_sexed(sent: &Sent) -> (i64, i64) {
    sqlx::query_as(
        "SELECT count(*) FILTER (WHERE v.demographics -> 'deceasedBoolean' = 'true'),
                count(*) FILTER (WHERE v.demographics ? 'gender')
         FROM pix.source_record r
         JOIN pix.source_record_version v ON v.record_id = r.id AND v.version = r.head_version",
    )
    .fetch_one(sent.store().pool())
    .await
    .expect("the store reads")
}

#[tokio::test]
async fn after_a_removal_a_message_that_leaves_out_the_death_brings_nobody_back_alive() {
    if !e2e_enabled() {
        return;
    }
    for face in FACES {
        for who in LITTLE {
            let mut sent = Sent::start(face).await;
            applied(&mut sent, who.died()).await;
            sent.remove(who).await;
            applied(&mut sent, who).await;
            sent.has(who, 2).await;
            assert_eq!((1, 2), dead_and_sexed(&sent).await, "{face:?}: {who:?}");
        }
    }
}

#[tokio::test]
async fn in_iti_8_after_a_removal_a_message_that_leaves_out_the_sex_begins_a_new_record() {
    if !e2e_enabled() {
        return;
    }
    for who in LITTLE {
        let mut sent = Sent::start(Face::V2).await;
        applied(&mut sent, who).await;
        sent.remove(who).await;
        applied(&mut sent, who.sex("")).await;
        sent.has(who, 2).await;
        assert_eq!((0, 1), dead_and_sexed(&sent).await, "{who:?}");
    }
}

/// What became of a message.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Taken {
    /// A version was written.
    Written,
    /// It said nothing that is stored.
    Known,
    /// It waits for a data steward.
    Waits,
}

#[tokio::test]
async fn a_message_that_says_little_is_announced_to_no_subscriber() {
    if !e2e_enabled() {
        return;
    }
    for who in LITTLE {
        let sent = Sent::start(Face::Fhir).await;
        let store = feeding(sent.pix(), 3, &Wake::default());
        subscribe(&store, "Patient", "https://subscriber.example.org/pmir").await;
        let feeder = Fed::with(Feeder::new(store.clone(), &sent.pix().matching), &store);
        let feed = async |message: Message| {
            let body = message.patient().to_string();
            let query = condition(BSN_SYSTEM, bsn(0).expose());
            let Ok(Feed::Revise(revision)) =
                Feed::from_update(&query, Format::Json, body.as_bytes())
            else {
                panic!("an add or revise message: {body}");
            };
            match feeder.revise(&revision, &context()).await {
                Ok(applied) if applied.known.is_some() => Taken::Known,
                Ok(_) => Taken::Written,
                Err(FeedError::HolderUnclear(Unclear::Past)) => Taken::Waits,
                Err(error) => panic!("{error:?}: {body}"),
            }
        };
        assert_eq!(Taken::Written, feed(ILSE.on(OVER)).await);
        assert_eq!(Taken::Written, feed(who).await);
        let announced = rows(&store).await.len();
        assert_eq!(2, announced, "one message for each patient");
        for (message, taken) in [
            (who, Taken::Known),
            (who.national(1), Taken::Known),
            (who.on(SINCE), Taken::Waits),
            (who.died(), Taken::Waits),
        ] {
            assert_eq!(taken, feed(message).await, "{message:?}");
            assert_eq!(announced, rows(&store).await.len(), "{message:?}");
        }
    }
}
