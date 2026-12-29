// SPDX-FileCopyrightText: Cadasto B.V.
// SPDX-License-Identifier: BUSL-1.1

//! An erased number that is taken again (#1352), in the store and after a restore: the
//! messages of the person who has it now are never written over the one who had it. How a
//! number is accepted is our own design.

use std::collections::BTreeSet;

use ferropix_server::config::section::db::SealingKey;
use ferropix_server::feed::erase::accept::{Whom, accept};
use ferropix_server::feed::erase::journal::Journal;
use ferropix_server::feed::erase::replay::{self, Order};
use ferropix_server::feed::erase::standing;
use ferropix_server::store::Store;
use ferropix_testkit::containers::e2e_enabled;

use super::restored::{Site, assert_lacks_after, line_of, replayed, sent_again};
use super::{HOSPITAL, asked, count, erased, feed, journal_of, journal_settings};

#[tokio::test]
async fn a_replay_refuses_no_number_that_was_accepted_after_the_erasure() {
    if !e2e_enabled() {
        return;
    }
    let site = Site::start().await;
    feed(&site.harness, HOSPITAL, None, None).await;
    let journal = journal_of(site.store()).await;
    let night = site.night().await;
    let asked = asked(site.store(), HOSPITAL).await;
    erased(site.store(), &asked).await.expect("erased");
    let number = (HOSPITAL.0, HOSPITAL.1);
    let by = super::context();
    let accepting = accept(site.store(), &journal, number, Whom::Another, &by)
        .await
        .expect("it is accepted");
    assert!(
        accepting.commit().await.expect("it commits"),
        "with its line"
    );
    let (owed, said) = replayed((&night, &journal), true, &[], &[]).await;
    assert_eq!(0, owed, "{said:?}");
    assert!(
        said[2].contains("taken again (for another-person)"),
        "{said:?}"
    );
    assert_eq!(0, count(&night, "source_record").await, "the record went");
    assert_eq!(
        0,
        count(&night, "erased_number").await,
        "the number is free"
    );
    assert_eq!(
        1,
        count(&night, "erasure").await,
        "the acceptance is no erasure"
    );
    standing::admitted(&night, Some(&journal))
        .await
        .expect("the store is served");
}

/// A store that was restored from before the erasure of the hospital's patient, whose
/// source sent them again meanwhile, with the journal, which holds the acceptance of the
/// number for another person too when `accepted`.
async fn restored_with_the_patient(site: &Site, accepted: bool) -> (Store, Journal) {
    feed(&site.harness, HOSPITAL, None, None).await;
    let journal = journal_of(site.store()).await;
    let night = site.night().await;
    let asked = asked(site.store(), HOSPITAL).await;
    erased(site.store(), &asked).await.expect("erased");
    if accepted {
        let number = (HOSPITAL.0, HOSPITAL.1);
        let by = super::context();
        let accepting = accept(site.store(), &journal, number, Whom::Another, &by).await;
        let accepting = accepting.expect("it is accepted");
        assert!(accepting.commit().await.expect("it commits"));
    }
    sent_again(&night, HOSPITAL.1).await;
    (night, journal)
}

#[tokio::test]
async fn a_number_is_not_given_to_another_person_while_a_record_left_standing_has_it() {
    if !e2e_enabled() {
        return;
    }
    let site = Site::start().await;
    let (night, journal) = restored_with_the_patient(&site, false).await;
    let (owed, said) = replayed((&night, &journal), true, &[], &[1]).await;
    assert_eq!(0, owed, "{said:?}");
    let number = (HOSPITAL.0, HOSPITAL.1);
    let by = super::context();
    let refused = accept(&night, &journal, number, Whom::Another, &by).await;
    assert!(
        refused.is_err(),
        "the next message would be written over it"
    );
    assert_eq!(1, count(&night, "erased_number").await, "nothing changed");
    let same = accept(&night, &journal, number, Whom::Same, &by).await;
    let same = same.expect("the same patient goes on with the record");
    assert!(same.commit().await.expect("it commits"));
    assert_eq!(1, count(&night, "source_record").await);
}

#[tokio::test]
async fn a_replay_gives_no_number_to_another_person_while_a_record_left_standing_has_it() {
    if !e2e_enabled() {
        return;
    }
    let site = Site::start().await;
    let (night, journal) = restored_with_the_patient(&site, true).await;
    let (owed, said) = replayed((&night, &journal), true, &[], &[1]).await;
    assert_eq!(1, owed, "{said:?}");
    let last = said.last().expect("an answer");
    assert!(
        last.contains("by hand") && last.contains("another-person"),
        "{last}"
    );
    assert!(!last.contains(HOSPITAL.1), "it names no number");
    assert_eq!(1, count(&night, "erased_number").await);
    let base = url::Url::parse("https://pix.example.org").expect("a URL");
    let leave = BTreeSet::from([2]);
    let order = Order::new("a", true, BTreeSet::new(), leave, Some("why")).expect("an order");
    let refused = replay::run(&night, &journal, &base, &order, &mut |_line| {}).await;
    assert!(refused.is_err(), "the acceptance is not left either");
    assert_lacks_after(&night, &journal, 1).await;
}

#[tokio::test]
async fn an_acceptance_of_another_key_is_a_persons() {
    if !e2e_enabled() {
        return;
    }
    let site = Site::start().await;
    let (night, _journal) = restored_with_the_patient(&site, true).await;
    let line = line_of(site.store(), 1).await;
    let mut other = journal_settings(line.parent().expect("the directory of the journal"));
    other.number_key =
        SealingKey::from_base64("AQEBAQEBAQEBAQEBAQEBAQEBAQEBAQEBAQEBAQEBAQE=").expect("a key");
    let other = Journal::open(&other).expect("the journal opens");
    let (owed, said) = replayed((&night, &other), true, &[], &[1]).await;
    assert_eq!(1, owed, "nobody can say whether a record has it: {said:?}");
    let last = said.last().expect("an answer");
    assert!(last.contains("by hand"), "{last}");
    assert_eq!(1, count(&night, "source_record").await);
    let (owed, said) = replayed((&night, &other), true, &[], &[2]).await;
    assert_eq!(0, owed, "a person looked: {said:?}");
    standing::admitted(&night, Some(&other))
        .await
        .expect("the store is served");
}

#[tokio::test]
async fn an_acceptance_erases_the_record_that_was_left_and_takes_the_number_again() {
    if !e2e_enabled() {
        return;
    }
    let site = Site::start().await;
    feed(&site.harness, HOSPITAL, None, None).await;
    journal_of(site.store()).await;
    let later = site.night_as("later").await;
    let (night, journal) = restored_with_the_patient(&site, true).await;
    let (owed, said) = replayed((&night, &journal), true, &[], &[1]).await;
    assert_eq!(1, owed, "{said:?}");
    let last = said.last().expect("an answer");
    assert!(last.contains("by hand") && last.contains("--do"), "{last}");
    let (owed, said) = replayed((&night, &journal), true, &[2], &[]).await;
    assert_eq!(0, owed, "{said:?}");
    assert!(said[1].contains("erased: 1 record(s)"), "{said:?}");
    assert_eq!(0, count(&night, "source_record").await);
    assert_eq!(0, count(&night, "erased_number").await, "it is taken again");
    standing::admitted(&night, Some(&journal))
        .await
        .expect("the store is served");
    let (owed, said) = replayed((&later, &journal), true, &[], &[]).await;
    assert_eq!(0, owed, "a second restore asks nobody: {said:?}");
    assert_eq!(0, count(&later, "source_record").await);
    assert_eq!(0, count(&later, "erased_number").await);
}

#[tokio::test]
async fn a_record_that_no_erasure_names_is_said_to_be_the_new_persons() {
    if !e2e_enabled() {
        return;
    }
    let site = Site::start().await;
    let theirs = (HOSPITAL.0, "HX-7703", "Quastorix");
    feed(&site.harness, theirs, None, None).await;
    let (night, journal) = restored_with_the_patient(&site, true).await;
    // The store was in use after the restore, and the new person got the number there.
    sqlx::query("UPDATE pix.source_record SET identifier_value = $1 WHERE identifier_value = $2")
        .bind(HOSPITAL.1)
        .bind(theirs.1)
        .execute(night.pool())
        .await
        .expect("the record has the number");
    let (owed, said) = replayed((&night, &journal), true, &[1], &[]).await;
    assert_eq!(1, owed, "{said:?}");
    let last = said.last().expect("an answer");
    assert!(
        last.contains("by hand") && last.contains("--leave"),
        "{last}"
    );
    let base = url::Url::parse("https://pix.example.org").expect("a URL");
    let again = BTreeSet::from([2]);
    let order = Order::new("a", true, again, BTreeSet::new(), None).expect("an order");
    let refused = replay::run(&night, &journal, &base, &order, &mut |_line| {}).await;
    assert!(refused.is_err(), "no line would cover that erasure");
    let (owed, said) = replayed((&night, &journal), true, &[], &[2]).await;
    assert_eq!(0, owed, "{said:?}");
    assert_eq!(1, count(&night, "source_record").await, "nothing is erased");
    assert_eq!(0, count(&night, "erased_number").await, "it is taken again");
}
