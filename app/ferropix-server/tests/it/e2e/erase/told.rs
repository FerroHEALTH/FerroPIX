// SPDX-FileCopyrightText: Cadasto B.V.
// SPDX-License-Identifier: BUSL-1.1

//! Who is told of an erasure (#1352, GDPR Art. 19), and what no longer goes out or
//! stays asked for.

use ferropix_server::feed::announce::{Change, announce};
use ferropix_server::feed::erase::EraseError;
use ferropix_server::store::Store;
use ferropix_server::store::outbox::{self, Channel, Message, Wake};
use ferropix_server::store::record::PersonId;
use ferropix_testkit::containers::e2e_enabled;
use http::Method;
use secrecy::SecretString;
use uuid::Uuid;

use super::{HOSPITAL, LABORATORY, asked, both, count, erased, feed, holding, person_of};
use crate::e2e::bsn;
use crate::e2e::feed_sender::{feeding, subscribe};
use crate::e2e::feeds::condition;
use crate::e2e::pixm::{Harness, synthetic_seeds};

/// Where the subscriber of a case takes its messages.
const SUBSCRIBER: &str = "https://subscriber.example.org/pmir";

/// Queues the update of the hospital's patient, as a change of theirs does.
pub(super) async fn updated(harness: &Harness, store: &Store) {
    let person = person_of(harness, HOSPITAL).await;
    let person = PersonId::from_uuid(Uuid::parse_str(&person).expect("a UUID"));
    let mut connection = store.pool().acquire().await.expect("a connection");
    announce(&mut connection, store, &[Change::Updated(person)])
        .await
        .expect("a message waits");
}

/// The payloads of the messages that wait, opened, those of a subscription that is off
/// among them.
async fn waits(store: &Store) -> Vec<String> {
    let rows: Vec<(Uuid, Vec<u8>)> = sqlx::query_as(
        "SELECT id, payload_sealed FROM pix.outbox
         WHERE delivered_at IS NULL AND abandoned_at IS NULL ORDER BY id",
    )
    .fetch_all(store.pool())
    .await
    .expect("the outbox reads");
    rows.into_iter()
        .map(|(id, sealed)| {
            let payload = store.sealer().open(id, &sealed).expect("it opens");
            payload.expose().to_owned()
        })
        .collect()
}

#[tokio::test]
async fn a_waiting_message_is_withdrawn_and_the_person_who_stays_is_told_of_again() {
    if !e2e_enabled() {
        return;
    }
    let harness = Harness::start(synthetic_seeds()).await;
    both(&harness).await;
    let store = feeding(&harness, 3, &Wake::default());
    subscribe(&store, "Patient", SUBSCRIBER).await;
    updated(&harness, &store).await;
    let asked = asked(&store, HOSPITAL).await;
    let done = erased(&store, &asked).await.expect("erased");
    assert_eq!(1, done.messages);
    let waiting = waits(&store).await;
    assert_eq!(1, waiting.len(), "the person as they are now");
    let payload = &waiting[0];
    assert!(payload.contains(LABORATORY.1) && !payload.contains(HOSPITAL.1));
    assert!(!payload.contains(HOSPITAL.2));
}

/// Holds that a subscriber whose subscription has the status `status` is told that the
/// person is deleted, when the Source removed the record before it is erased.
async fn assert_deletion_is_told(status: &str) {
    let harness = Harness::start(synthetic_seeds()).await;
    feed(&harness, HOSPITAL, Some(81), None).await;
    let person = person_of(&harness, HOSPITAL).await;
    let store = feeding(&harness, 3, &Wake::default());
    subscribe(&store, "Patient", SUBSCRIBER).await;
    updated(&harness, &store).await;
    sqlx::query("UPDATE pix.subscription SET status = $1")
        .bind(status)
        .execute(store.pool())
        .await
        .expect("the subscription is changed");
    let removal = format!("/fhir/Patient?{}", condition(HOSPITAL.0, HOSPITAL.1));
    let removed = harness
        .send(Method::DELETE, &removal, Some(&harness.source()), &[], None)
        .await;
    assert!(removed.status.is_success(), "{}", removed.body);
    let asked = asked(&store, HOSPITAL).await;
    let done = erased(&store, &asked).await.expect("erased");
    assert_eq!((1, 1), (done.persons, done.messages));
    let waiting = waits(&store).await;
    assert_eq!(1, waiting.len(), "{status}: the deletion");
    let payload = &waiting[0];
    assert!(payload.contains("DELETE") && payload.contains(&person));
    assert!(
        payload.contains(HOSPITAL.1),
        "a consumer finds it by number"
    );
    assert!(!payload.contains(HOSPITAL.2) && !payload.contains("1966-08-17"));
}

#[tokio::test]
async fn the_erasure_of_a_removed_record_tells_that_the_person_is_deleted() {
    if !e2e_enabled() {
        return;
    }
    assert_deletion_is_told("active").await;
}

#[tokio::test]
async fn a_subscriber_that_is_off_finds_the_deletion_when_it_comes_back() {
    if !e2e_enabled() {
        return;
    }
    assert_deletion_is_told("off").await;
}

/// Queues an XCPD answer with `payload` and returns its id.
async fn answer(store: &Store, payload: String) -> Uuid {
    let message = Message {
        channel: Channel::Xcpd,
        destination: String::from("https://ig.example.org/replies"),
        media_type: "application/soap+xml; charset=UTF-8",
        payload: SecretString::from(payload),
        max_attempts: 3,
        subscription: None,
        consumer: None,
        carrying: None,
    };
    outbox::enqueue(store.pool(), store.sealer(), &message)
        .await
        .expect("written")
        .expect("a row")
}

#[tokio::test]
async fn a_waiting_xcpd_answer_with_a_shared_number_alone_is_withdrawn() {
    if !e2e_enabled() {
        return;
    }
    let harness = Harness::start(synthetic_seeds()).await;
    both(&harness).await;
    let store = &harness.store;
    for number in [bsn(81), bsn(82)] {
        let id = format!(r#"<id root="2.999.1" extension="{}"/>"#, number.expose());
        answer(store, id).await;
    }
    let asked = asked(store, HOSPITAL).await;
    let done = erased(store, &asked).await.expect("erased");
    assert_eq!(1, done.messages);
    let waiting = waits(store).await;
    assert_eq!(1, waiting.len());
    assert!(
        waiting[0].contains(bsn(82).expose()),
        "the other patient's answer still goes"
    );
}

#[tokio::test]
async fn a_waiting_message_that_does_not_open_refuses_the_erasure_and_is_named() {
    if !e2e_enabled() {
        return;
    }
    let harness = Harness::start(synthetic_seeds()).await;
    feed(&harness, HOSPITAL, None, None).await;
    let store = &harness.store;
    let id = answer(store, String::from("<answer/>")).await;
    sqlx::query("UPDATE pix.outbox SET payload_sealed = '\\x00' WHERE id = $1")
        .bind(id)
        .execute(store.pool())
        .await
        .expect("the payload is broken");
    let asked = asked(store, HOSPITAL).await;
    let refused = erased(store, &asked).await;
    assert!(
        matches!(&refused, Err(EraseError::Unreadable { message, .. }) if *message == id),
        "{refused:?}"
    );
    assert_eq!(1, count(store, "source_record").await, "nothing went");
}

#[tokio::test]
async fn a_subscription_that_names_the_patient_in_any_form_is_told_and_ended() {
    if !e2e_enabled() {
        return;
    }
    let harness = Harness::start(synthetic_seeds()).await;
    feed(&harness, HOSPITAL, None, None).await;
    let store = feeding(&harness, 3, &Wake::default());
    let asked = asked(&store, HOSPITAL).await;
    let person = person_of(&harness, HOSPITAL).await;
    let forms = [
        format!("Patient?identifier={}|{}", HOSPITAL.0, HOSPITAL.1),
        format!("Patient?identifier={}", HOSPITAL.1),
        format!("Patient?_id={person}"),
    ];
    for criteria in &forms {
        subscribe(&store, criteria, SUBSCRIBER).await;
    }
    erased(&store, &asked).await.expect("none refuses it");
    let live = "subscription WHERE deleted_at IS NULL";
    assert_eq!(0, count(&store, live).await, "each is ended");
    let left = holding(&harness, &[HOSPITAL.1, &person]).await;
    assert_eq!(Vec::<String>::new(), left, "and emptied");
    let waiting = waits(&store).await;
    assert_eq!(forms.len(), waiting.len(), "each is told first");
    assert!(waiting.iter().all(|payload| payload.contains("DELETE")));
}

#[tokio::test]
async fn a_subscription_that_names_a_longer_number_refuses_nothing() {
    if !e2e_enabled() {
        return;
    }
    let harness = Harness::start(synthetic_seeds()).await;
    feed(&harness, HOSPITAL, None, None).await;
    let store = feeding(&harness, 3, &Wake::default());
    let longer = format!("Patient?identifier={}|{}2", HOSPITAL.0, HOSPITAL.1);
    subscribe(&store, &longer, SUBSCRIBER).await;
    let asked = asked(&store, HOSPITAL).await;
    erased(&store, &asked).await.expect("erased");
    let kept: String = sqlx::query_scalar("SELECT criteria FROM pix.subscription")
        .fetch_one(store.pool())
        .await
        .expect("the subscription stands");
    assert_eq!(longer, kept);
}

#[tokio::test]
async fn nothing_is_erased_while_a_message_about_the_patient_is_with_a_sender() {
    if !e2e_enabled() {
        return;
    }
    let harness = Harness::start(synthetic_seeds()).await;
    feed(&harness, HOSPITAL, None, None).await;
    let store = feeding(&harness, 3, &Wake::default());
    subscribe(&store, "Patient", SUBSCRIBER).await;
    updated(&harness, &store).await;
    let asked = asked(&store, HOSPITAL).await;
    let sent = outbox::claim(&store, 1, outbox::LEASE)
        .await
        .expect("it is read");
    assert_eq!(1, sent.len(), "a sender has it");
    let refused = erased(&store, &asked).await;
    assert!(refused.is_err(), "it would arrive after the deletion");
    assert_eq!(1, count(&store, "source_record").await);
    assert_eq!(0, count(&store, "erasure").await);
    let again = std::time::Duration::from_secs(60);
    outbox::failed(&store, sent[0].id, "no answer", Some(again))
        .await
        .expect("it waits for its next try");
    let done = erased(&store, &asked).await.expect("no sender has it");
    assert_eq!(1, done.messages, "it is withdrawn");
    let waiting = waits(&store).await;
    assert!(waiting.len() == 1 && waiting[0].contains("DELETE"));
}

#[tokio::test]
async fn a_second_erasure_leaves_the_deletion_of_the_first_waiting() {
    if !e2e_enabled() {
        return;
    }
    let harness = Harness::start(synthetic_seeds()).await;
    // One national number, and nothing else that is alike: two persons.
    let second = (LABORATORY.0, LABORATORY.1, "Quastorix");
    feed(&harness, HOSPITAL, Some(81), None).await;
    feed(&harness, second, Some(81), None).await;
    let persons = [
        person_of(&harness, HOSPITAL).await,
        person_of(&harness, second).await,
    ];
    assert_ne!(persons[0], persons[1], "two persons");
    let store = feeding(&harness, 3, &Wake::default());
    subscribe(&store, "Patient", SUBSCRIBER).await;
    for own in [HOSPITAL, second] {
        let asked = asked(&store, own).await;
        let done = erased(&store, &asked).await.expect("erased");
        assert_eq!((1, 0), (done.persons, done.messages), "none is withdrawn");
    }
    let waiting = waits(&store).await;
    assert_eq!(2, waiting.len(), "the subscriber holds both: {waiting:?}");
    for (payload, person) in waiting.iter().zip(&persons) {
        assert!(payload.contains("DELETE") && payload.contains(person));
    }
}
