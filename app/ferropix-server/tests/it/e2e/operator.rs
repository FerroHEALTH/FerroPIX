// SPDX-FileCopyrightText: Cadasto B.V.
// SPDX-License-Identifier: BUSL-1.1

//! The operator API over PostgreSQL 19 (#90), behind `FERROPIX_E2E`: every
//! served route's document read from a store the PIXm feed filled, each
//! answered `no-store`, with no identifier value in any answer, and the
//! steward actions and BALP records a view, a search and an export write.

use ferropix_operator_api::actions::{Actions, EXPORT_LIMIT, EXPORT_NEXT};
use ferropix_operator_api::domain::{DomainPage, Domains, FED_DAYS, Unread};
use ferropix_operator_api::overview::{
    Backlog, Behind, FEED_HOURS, HttpListener, NotificationChannel, Overview, QUEUE_DAYS,
};
use ferropix_operator_api::patient::PersonStatus;
use ferropix_operator_api::person::{IdentifierHandle, Person, RecordState};
use ferropix_operator_api::search::Results;
use ferropix_operator_api::source::{Admission, Health, SourcePage, Sources};
use ferropix_testkit::containers::e2e_enabled;
use ferropix_testkit::synthetic::{HOSPITAL_DOMAIN, LABORATORY_DOMAIN};
use http::{Method, StatusCode, header};

use super::BSN_SYSTEM;
use super::decisions;
use super::pixm::{Answer, Harness, LAB, SOURCE, carrying, feed_both, synthetic_seeds};

/// Asserts `answer` is a `200` no cache keeps and reads its body as `T`.
pub(crate) fn document<T: serde::de::DeserializeOwned>(answer: &Answer, label: &str) -> T {
    assert_eq!(StatusCode::OK, answer.status, "{label}: {}", answer.body);
    assert_eq!(
        Some("no-store"),
        answer
            .headers
            .get(header::CACHE_CONTROL)
            .and_then(|value| value.to_str().ok()),
        "{label}"
    );
    serde_json::from_str(&answer.body).unwrap_or_else(|_| panic!("{label}: {}", answer.body))
}

/// `GET uri` as the steward.
pub(crate) async fn get(harness: &Harness, uri: &str) -> Answer {
    harness
        .send(Method::GET, uri, Some(&harness.steward()), &[], None)
        .await
}

/// `POST uri` of the JSON `body` as the steward.
pub(crate) async fn post(harness: &Harness, uri: &str, body: &str) -> Answer {
    harness
        .send(
            Method::POST,
            uri,
            Some(&harness.steward()),
            &[(header::CONTENT_TYPE, "application/json")],
            Some(body.to_owned()),
        )
        .await
}

/// The subject of the synthetic steward's token, the actor of what it does.
pub(crate) const STEWARD: &str = "synthetic-subject-17";

/// The actors of the `view` steward actions of `person`, oldest first.
pub(crate) async fn viewers(harness: &Harness, person: &str) -> Vec<String> {
    sqlx::query_scalar(
        "SELECT actor FROM pix.steward_action
         WHERE kind = 'view' AND person_id = $1::uuid ORDER BY at, id",
    )
    .bind(person)
    .fetch_all(harness.store.pool())
    .await
    .expect("the views read")
}

/// Counts every `view` steward action.
pub(crate) async fn views(harness: &Harness) -> i64 {
    sqlx::query_scalar("SELECT count(*) FROM pix.steward_action WHERE kind = 'view'")
        .fetch_one(harness.store.pool())
        .await
        .expect("the views count")
}

/// Asserts no identifier value of the fed patients is in `text`.
fn holds_no_identifier(text: &str, values: &[&str], label: &str) {
    for value in values {
        assert!(!text.contains(value), "{label} holds an identifier: {text}");
    }
}

/// A Manager fed the hospital and the laboratory, joined by the BSN, with
/// the id of their one person.
pub(crate) struct Fed {
    pub(crate) harness: Harness,
    pub(crate) hospital: String,
    pub(crate) bsn: String,
    pub(crate) person: String,
}

impl Fed {
    /// Starts the Manager, feeds both records and finds their person.
    pub(crate) async fn start() -> Self {
        let harness = Harness::start(synthetic_seeds()).await;
        let (hospital, bsn) = feed_both(&harness).await;
        let found: Results = document(
            &post(
                &harness,
                "/operator/search/identifier",
                &format!(r#"{{"system":"{HOSPITAL_DOMAIN}","value":"{hospital}"}}"#),
            )
            .await,
            "search by identifier",
        );
        let person = found.persons[0].id.clone();
        Self {
            harness,
            hospital,
            bsn,
            person,
        }
    }

    /// Asserts no fed identifier value is in `text`.
    pub(crate) fn holds_no_identifier(&self, text: &str, label: &str) {
        holds_no_identifier(text, &[&self.hospital, &self.bsn, LAB], label);
    }
}

#[tokio::test]
async fn the_overview_counts_the_records_the_links_and_the_feeds_of_the_store() {
    if !e2e_enabled() {
        return;
    }
    let fed = Fed::start().await;
    let overview: Overview = document(&get(&fed.harness, "/operator/overview").await, "overview");
    assert_eq!(2, overview.records_created_24h);
    assert_eq!(
        0, overview.records_linked_24h,
        "the BSN joined the two records, and no scorer linked them alone"
    );
    assert_eq!(2, overview.versions_fed_today);
    assert_eq!(QUEUE_DAYS, overview.queue_depth.len());
    assert_eq!(FEED_HOURS, overview.feeds_per_hour.len());
    let fhir: u64 = overview.feeds_per_hour.iter().map(|hour| hour.fhir).sum();
    assert_eq!(2, fhir);
    assert_eq!(0, overview.queue.open);
}

#[tokio::test]
async fn the_overview_counts_the_sources_fed_against_those_admitted() {
    if !e2e_enabled() {
        return;
    }
    let fed = Fed::start().await;
    let overview: Overview = document(&get(&fed.harness, "/operator/overview").await, "overview");
    let sources: Sources = document(&get(&fed.harness, "/operator/sources").await, "sources");
    assert_eq!(
        u64::try_from(sources.sources.len()).expect("a count"),
        overview.sources
    );
    assert_eq!(1, overview.sources_fed_today, "{SOURCE} fed both records");
    assert_eq!(0, overview.merges.made);
    assert_eq!(
        HttpListener {
            port: 8080,
            requests_last_minute: 0,
        },
        overview.listeners.http,
        "the harness serves without the request log's rate"
    );
}

#[tokio::test]
async fn the_overview_counts_refused_messages_and_the_senders_seen_today() {
    if !e2e_enabled() {
        return;
    }
    let fed = Fed::start().await;
    for (control, sender, ack) in [
        ("C-1", "EAST|ADT", "AA"),
        ("C-2", "EAST|ADT", "AR"),
        ("C-3", "WEST|LAB", "AE"),
    ] {
        sqlx::query(
            "INSERT INTO pix.v2_receipt (control_id, sending_facility, ack_code) VALUES ($1, $2, $3)",
        )
        .bind(control)
        .bind(sender)
        .bind(ack)
        .execute(fed.harness.store.pool())
        .await
        .expect("a receipt written");
    }
    let overview: Overview = document(&get(&fed.harness, "/operator/overview").await, "overview");
    assert_eq!(2, overview.v2_refused_today, "an AR and an AE");
    let mllp = overview.listeners.mllp.expect("the HL7 v2 face runs");
    assert_eq!(2575, mllp.port);
    assert_eq!(
        (1, 1),
        (mllp.senders_seen_today, mllp.senders),
        "WEST|LAB is no admitted sender"
    );
    assert!(mllp.last_message.is_some());
    assert_eq!(2, overview.sources_fed_today, "{SOURCE} and EAST|ADT");
}

#[tokio::test]
async fn the_overview_names_each_backlog_by_its_host_or_its_consumer() {
    if !e2e_enabled() {
        return;
    }
    let fed = Fed::start().await;
    for (channel, destination, consumer, failure, abandoned) in [
        (
            "xcpd",
            "https://gateway.example.org/reply?ticket=synthetic-7",
            None,
            None,
            false,
        ),
        (
            "xcpd",
            "https://gateway.example.org/reply?ticket=synthetic-8",
            None,
            Some("503"),
            false,
        ),
        (
            "xcpd",
            "https://gateway.example.org/reply?ticket=synthetic-9",
            None,
            Some("503"),
            true,
        ),
        ("hl7v2", "pharmacy", Some("pharmacy"), None, false),
    ] {
        sqlx::query(
            "INSERT INTO pix.outbox
                 (channel, destination, media_type, payload_sealed, key_id, max_attempts,
                  consumer, last_failure, abandoned_at)
             VALUES ($1, $2, 'text/plain', '\\x00', '\\x00000000000000000000000000000000', 3,
                     $3, $4, CASE WHEN $5 THEN now() END)",
        )
        .bind(channel)
        .bind(destination)
        .bind(consumer)
        .bind(failure)
        .bind(abandoned)
        .execute(fed.harness.store.pool())
        .await
        .expect("a notification written");
    }
    let answer = get(&fed.harness, "/operator/overview").await;
    assert!(
        !answer.body.contains("synthetic-"),
        "a full address: {}",
        answer.body
    );
    let overview: Overview = document(&answer, "overview");
    let shape: Vec<(NotificationChannel, &str, u64, u64, u64, bool)> = overview
        .notifications
        .iter()
        .map(|backlog: &Backlog| {
            (
                backlog.channel,
                backlog.destination.as_str(),
                backlog.waiting,
                backlog.failing,
                backlog.abandoned_24h,
                backlog.oldest.is_some(),
            )
        })
        .collect();
    assert_eq!(
        vec![
            (
                NotificationChannel::Xcpd,
                "gateway.example.org",
                2,
                1,
                1,
                true
            ),
            (NotificationChannel::Hl7v2, "pharmacy", 1, 0, 0, true),
        ],
        shape
    );
}

#[tokio::test]
async fn an_identifier_search_finds_the_person_by_its_own_or_a_carried_identifier_masked() {
    if !e2e_enabled() {
        return;
    }
    let fed = Fed::start().await;
    let before = fed.harness.records().await;
    let viewed = viewers(&fed.harness, &fed.person).await.len();
    let answer = post(
        &fed.harness,
        "/operator/search/identifier",
        &format!(r#"{{"system":"{BSN_SYSTEM}","value":"{}"}}"#, fed.bsn),
    )
    .await;
    fed.holds_no_identifier(&answer.body, "an identifier search");
    let found: Results = document(&answer, "search by a carried BSN");
    assert_eq!(1, found.total);
    assert_eq!(fed.person, found.persons[0].id);
    assert_eq!(
        3,
        found.persons[0].identifiers.len(),
        "hospital, laboratory, BSN"
    );
    assert!(found.persons[0].score.is_none());
    assert_eq!(BSN_SYSTEM, found.persons[0].found_in[0].system);
    assert_eq!(
        before + 1,
        fed.harness.records().await,
        "one Patient Query record"
    );
    let after = viewers(&fed.harness, &fed.person).await;
    assert_eq!(viewed + 1, after.len(), "one view of the person found");
    assert_eq!(Some(STEWARD), after.last().map(String::as_str));
    let all = views(&fed.harness).await;
    let none: Results = document(
        &post(
            &fed.harness,
            "/operator/search/identifier",
            &format!(r#"{{"system":"{HOSPITAL_DOMAIN}","value":"H-999999"}}"#),
        )
        .await,
        "search by an unknown identifier",
    );
    assert_eq!((0, 0), (none.total, none.persons.len()));
    assert_eq!(before + 2, fed.harness.records().await, "one Query record");
    assert_eq!(
        all,
        views(&fed.harness).await,
        "a search that finds no one records no view"
    );
    let unknown = post(
        &fed.harness,
        "/operator/search/identifier",
        r#"{"system":"urn:oid:2.999.9.9","value":"x"}"#,
    )
    .await;
    assert_eq!(StatusCode::UNPROCESSABLE_ENTITY, unknown.status);
}

#[tokio::test]
async fn an_identifier_search_in_every_domain_lists_a_person_once_and_names_the_domains() {
    if !e2e_enabled() {
        return;
    }
    let fed = Fed::start().await;
    // The laboratory gives the person the number the hospital gave, and the BSN joins them.
    let same = decisions::patient(
        LABORATORY_DOMAIN,
        &fed.hospital,
        "Proefsma",
        "Ada",
        "1961-04-12",
    );
    let same = carrying(&same, BSN_SYSTEM, &fed.bsn);
    decisions::fed(&fed.harness, LABORATORY_DOMAIN, &fed.hospital, &same).await;
    let before = fed.harness.records().await;
    let viewed = viewers(&fed.harness, &fed.person).await.len();
    let answer = post(
        &fed.harness,
        "/operator/search/identifier",
        &format!(r#"{{"value":"{}"}}"#, fed.hospital),
    )
    .await;
    fed.holds_no_identifier(&answer.body, "a search in every domain");
    let found: Results = document(&answer, "search in every domain");
    assert_eq!((1, 1), (found.total, found.persons.len()));
    assert_eq!(fed.person, found.persons[0].id);
    let mut systems = vec![HOSPITAL_DOMAIN, LABORATORY_DOMAIN];
    systems.sort_unstable();
    assert_eq!(
        systems,
        found.persons[0]
            .found_in
            .iter()
            .map(|domain| domain.system.as_str())
            .collect::<Vec<_>>()
    );
    assert_eq!(before + 1, fed.harness.records().await, "one audit record");
    assert_eq!(
        viewed + 1,
        viewers(&fed.harness, &fed.person).await.len(),
        "one view"
    );
    sqlx::query("UPDATE pix.identifier_domain SET retired_at = now() WHERE system = $1")
        .bind(LABORATORY_DOMAIN)
        .execute(fed.harness.store.pool())
        .await
        .expect("the domain is retired");
    let found: Results = document(
        &post(
            &fed.harness,
            "/operator/search/identifier",
            &format!(r#"{{"value":"{}"}}"#, fed.hospital),
        )
        .await,
        "search past a retired domain",
    );
    assert_eq!(
        vec![HOSPITAL_DOMAIN],
        found.persons[0]
            .found_in
            .iter()
            .map(|domain| domain.system.as_str())
            .collect::<Vec<_>>()
    );
}

#[tokio::test]
async fn a_demographics_search_scores_and_grades_the_person() {
    if !e2e_enabled() {
        return;
    }
    let fed = Fed::start().await;
    let viewed = viewers(&fed.harness, &fed.person).await.len();
    let answer = post(
        &fed.harness,
        "/operator/search/demographics",
        r#"{"family":"Proefsma","birth_date":"1961-04-12","postal_code":"0000 AA"}"#,
    )
    .await;
    fed.holds_no_identifier(&answer.body, "a demographics search");
    let scored: Results = document(&answer, "search by demographics");
    assert_eq!(1, scored.total);
    assert_eq!(fed.person, scored.persons[0].id);
    assert!(scored.persons[0].score.is_some_and(|score| score > 0.0));
    assert!(scored.persons[0].grade.is_some());
    let after = viewers(&fed.harness, &fed.person).await;
    assert_eq!(viewed + 1, after.len(), "one view of the person scored");
    assert_eq!(Some(STEWARD), after.last().map(String::as_str));
}

#[tokio::test]
async fn the_person_shows_its_identifiers_masked_its_records_and_history_and_records_the_view() {
    if !e2e_enabled() {
        return;
    }
    let fed = Fed::start().await;
    let before = fed.harness.records().await;
    let viewed = viewers(&fed.harness, &fed.person).await.len();
    let answer = get(&fed.harness, &format!("/operator/persons/{}", fed.person)).await;
    fed.holds_no_identifier(&answer.body, "the person");
    let person: Person = document(&answer, "person");
    assert_eq!(PersonStatus::Active, person.status);
    assert_eq!(3, person.identifiers.len());
    assert_eq!(2, person.records.len());
    assert!(
        person.identifiers.iter().any(|row| {
            matches!(row.handle, IdentifierHandle::Carried(_)) && row.domain.system == BSN_SYSTEM
        }),
        "the BSN no Source feeds is carried"
    );
    assert!(
        person
            .records
            .iter()
            .all(|r| r.state == RecordState::Active)
    );
    assert!(
        person
            .records
            .iter()
            .any(|record| record.domain.system == LABORATORY_DOMAIN)
    );
    assert_eq!(
        Some("Proefsma"),
        person
            .leading
            .as_ref()
            .and_then(|leading| leading.names.first())
            .and_then(|name| name.family.as_deref())
    );
    assert_ne!(0, person.history.len());
    assert_eq!(
        before + 1,
        fed.harness.records().await,
        "one Patient Read record"
    );
    let trail: Actions = document(
        &get(
            &fed.harness,
            &format!("/operator/actions?person={}&kind=view", fed.person),
        )
        .await,
        "the trail",
    );
    assert_eq!(
        viewed + 1,
        trail.actions.len(),
        "the view of the page, beside the search's"
    );
    assert!(trail.actions.iter().all(|action| action.actor == STEWARD));
    let missing = get(
        &fed.harness,
        "/operator/persons/00000000-0000-7000-8000-000000000000",
    )
    .await;
    assert_eq!(StatusCode::NOT_FOUND, missing.status);
}

#[tokio::test]
async fn the_domains_are_paged_by_system_and_a_domain_shows_its_feeds() {
    if !e2e_enabled() {
        return;
    }
    let fed = Fed::start().await;
    let first: Domains = document(
        &get(&fed.harness, "/operator/domains?limit=2").await,
        "domains",
    );
    assert_eq!(2, first.domains.len());
    let next = first.next.clone().expect("two more domains follow");
    let rest: Domains = document(
        &get(
            &fed.harness,
            &format!("/operator/domains?after={}", urlencode(&next)),
        )
        .await,
        "the next page of domains",
    );
    assert_eq!(2, rest.domains.len());
    assert!(rest.next.is_none());
    let hospital = first
        .domains
        .iter()
        .chain(&rest.domains)
        .find(|domain| domain.system == HOSPITAL_DOMAIN)
        .expect("the hospital domain");
    assert_eq!(1, hospital.records);
    let page: DomainPage = document(
        &get(&fed.harness, &format!("/operator/domains/{}", hospital.id)).await,
        "domain",
    );
    assert_eq!(1, page.feeds.len());
    assert!(
        page.feeds[0].person.is_some(),
        "the fed record is in a person"
    );
    assert_eq!(FED_DAYS, page.fed_per_day.len(), "one entry a day");
    assert_eq!(
        Some(1),
        page.fed_per_day.last().map(|day| day.versions),
        "today holds the one feed"
    );
    assert_eq!(Unread::default(), page.unread, "every value was read");
    assert_eq!(
        None, page.domain.created_by,
        "a seeded domain has no creator"
    );
}

#[tokio::test]
async fn the_sources_name_their_admission_their_domains_and_their_activity() {
    if !e2e_enabled() {
        return;
    }
    let fed = Fed::start().await;
    let answer = get(&fed.harness, "/operator/sources").await;
    assert_eq!(
        Some("no-store"),
        answer
            .headers
            .get(header::CACHE_CONTROL)
            .and_then(|value| value.to_str().ok())
    );
    let listed: Sources = document(&answer, "sources");
    let lab = listed
        .sources
        .iter()
        .find(|source| source.id == SOURCE)
        .expect("the Source of the seeded domains");
    assert!(matches!(lab.admission, Admission::IdentityProvider { .. }));
    assert!(lab.domains.contains(&HOSPITAL_DOMAIN.to_owned()));
    assert!(lab.last_activity.is_some(), "the feeds are its activity");
    let sender = listed
        .sources
        .iter()
        .find(|source| source.id == "EAST.ADT")
        .expect("the HL7 v2 sender");
    assert_eq!(sender.name, "EAST|ADT");
    assert!(matches!(
        sender.admission,
        Admission::RegisteredSender { .. }
    ));
    assert!(sender.last_activity.is_none());
    let one = get(&fed.harness, &format!("/operator/sources/{SOURCE}")).await;
    fed.holds_no_identifier(&one.body, "a source's messages");
    let page: SourcePage = document(&one, "source");
    assert_ne!(0, page.messages.len(), "the feeds are its messages");
    assert!(
        page.messages
            .iter()
            .all(|message| message.outcome == "applied")
    );
    let missing = get(&fed.harness, "/operator/sources/nobody").await;
    assert_eq!(StatusCode::NOT_FOUND, missing.status);
}

#[tokio::test]
async fn a_sender_carries_its_lag_its_day_and_its_messages() {
    if !e2e_enabled() {
        return;
    }
    let fed = Fed::start().await;
    for (control, ack, lag, event, error, ago) in [
        ("C-1", "AA", Some(10_i32), "A04", None, 30.0),
        ("C-2", "AE", Some(20_i32), "A08", Some("204"), 20.0),
        ("C-3", "AA", Some(240_i32), "A04", None, 10.0),
        ("C-4", "AA", None, "A04", None, 5.0),
    ] {
        sqlx::query(
            "INSERT INTO pix.v2_receipt
                 (control_id, sending_facility, ack_code, event, error_code, received_at, lag_seconds)
             VALUES ($1, 'EAST|ADT', $2, $3, $4, now() - make_interval(secs => $5),
                     $6)",
        )
        .bind(control)
        .bind(ack)
        .bind(event)
        .bind(error)
        .bind(ago)
        .bind(lag)
        .execute(fed.harness.store.pool())
        .await
        .expect("a receipt written");
    }
    let listed: Sources = document(&get(&fed.harness, "/operator/sources").await, "sources");
    let sender = listed
        .sources
        .iter()
        .find(|source| source.id == "EAST.ADT")
        .expect("the HL7 v2 sender");
    assert_eq!(4, sender.messages_today);
    assert_eq!(Some(1), sender.rejected_today, "the AE");
    assert_eq!(
        Some(240),
        sender.lag_seconds,
        "the last message that named the time it was sent"
    );
    assert_eq!(Health::Slow, sender.health);
    let fhir = listed
        .sources
        .iter()
        .find(|source| source.id == SOURCE)
        .expect("the FHIR client");
    assert_eq!((None, None), (fhir.rejected_today, fhir.lag_seconds));
    assert_eq!(Health::TooLittleHistory, fhir.health, "fed today alone");
    let overview: Overview = document(&get(&fed.harness, "/operator/overview").await, "overview");
    assert_eq!(
        vec![Behind {
            source: String::from("EAST.ADT"),
            name: String::from("EAST|ADT"),
            lag_seconds: 240,
        }],
        overview.sources_behind
    );
    let one = get(&fed.harness, "/operator/sources/EAST.ADT").await;
    fed.holds_no_identifier(&one.body, "a sender's messages");
    let page: SourcePage = document(&one, "source");
    let hours: u64 = page.today.hours.iter().map(|hour| hour.accepted).sum();
    let refused: u64 = page
        .today
        .hours
        .iter()
        .filter_map(|hour| hour.rejected)
        .sum();
    assert_eq!((3, 1), (hours, refused));
    assert_eq!(
        vec![("A04", 3), ("A08", 1)],
        page.today
            .events
            .iter()
            .map(|event| (event.event.as_str(), event.messages))
            .collect::<Vec<_>>()
    );
    assert_eq!(
        Some(20),
        page.today.usual_lag_seconds,
        "the median of 10, 20 and 240"
    );
    assert_eq!(Some(1), page.today.unknown_identifiers);
    assert!(page.today.last_rejected.is_some());
    let controls: Vec<&str> = page
        .messages
        .iter()
        .filter_map(|message| message.control_id.as_deref())
        .collect();
    assert_eq!(vec!["C-4", "C-3", "C-2", "C-1"], controls, "newest first");
    assert_eq!(Some("204"), page.messages[2].error.as_deref());
    assert_eq!(None, page.messages[0].lag_seconds, "C-4 named no time sent");
    assert!(
        page.admission
            .iter()
            .any(|setting| setting.key == "hl7v2.senders" && setting.value == "EAST|ADT")
    );
}

/// The health of the HL7 v2 sender `EAST.ADT` once it sent on the days
/// `ages` ago, and whether the overview names it quiet.
async fn sender_after(ages: &[i32]) -> (Health, bool) {
    let fed = Fed::start().await;
    for age in ages {
        sqlx::query(
            "INSERT INTO pix.v2_receipt (control_id, sending_facility, ack_code, received_at)
             VALUES ('D-' || $1, 'EAST|ADT', 'AA', now() - make_interval(days => $1))",
        )
        .bind(age)
        .execute(fed.harness.store.pool())
        .await
        .expect("a receipt written");
    }
    let listed: Sources = document(&get(&fed.harness, "/operator/sources").await, "sources");
    let health = listed
        .sources
        .iter()
        .find(|source| source.id == "EAST.ADT")
        .expect("the HL7 v2 sender")
        .health;
    let overview: Overview = document(&get(&fed.harness, "/operator/overview").await, "overview");
    let quiet = overview
        .sources_quiet
        .iter()
        .any(|quiet| quiet.source == "EAST.ADT");
    (health, quiet)
}

#[tokio::test]
async fn a_source_is_as_well_as_the_days_it_sent_on() {
    if !e2e_enabled() {
        return;
    }
    assert_eq!(
        (Health::NoMessages, true),
        Box::pin(sender_after(&[])).await
    );
    assert_eq!(
        (Health::Healthy, false),
        Box::pin(sender_after(&[1, 2, 3])).await
    );
    assert_eq!(
        (Health::Quiet, true),
        Box::pin(sender_after(&[3, 4, 5])).await
    );
    assert_eq!(
        (Health::TooLittleHistory, false),
        Box::pin(sender_after(&[3])).await,
        "one message says nothing of what is usual"
    );
}

#[tokio::test]
async fn the_trail_is_paged_and_its_export_is_csv_recorded_as_an_action() {
    if !e2e_enabled() {
        return;
    }
    let fed = Fed::start().await;
    let first: Actions = document(
        &get(&fed.harness, "/operator/actions?limit=1").await,
        "a page",
    );
    assert_eq!(1, first.actions.len());
    assert!(first.total >= 2, "more actions follow: {}", first.total);
    let second: Actions = document(
        &get(&fed.harness, "/operator/actions?limit=1&offset=1").await,
        "the next page",
    );
    assert_eq!(
        first.total, second.total,
        "every page counts the whole trail"
    );
    assert_ne!(first.actions[0].id, second.actions[0].id);
    let before = fed.harness.records().await;
    let export = post(&fed.harness, "/operator/actions/export", r#"{"limit":1}"#).await;
    assert_eq!(StatusCode::OK, export.status, "{}", export.body);
    assert_eq!(
        Some("no-store"),
        export
            .headers
            .get(header::CACHE_CONTROL)
            .and_then(|value| value.to_str().ok())
    );
    assert!(export.body.starts_with("id,kind,actor,at,person,"));
    assert_eq!(2, export.body.lines().count(), "the header and one action");
    assert_eq!(
        export
            .body
            .lines()
            .nth(1)
            .and_then(|row| row.split(',').next()),
        export
            .headers
            .get(EXPORT_NEXT)
            .and_then(|value| value.to_str().ok()),
        "the export names the last action it holds"
    );
    fed.holds_no_identifier(&export.body, "the export");
    assert_eq!(before + 1, fed.harness.records().await, "one Export record");
    let exports: Actions = document(
        &get(&fed.harness, "/operator/actions?kind=export").await,
        "the exports",
    );
    assert_eq!(1, exports.actions.len(), "an export is itself an action");
}

/// The id in each row of the export `csv`, after its header row.
fn exported(csv: &str) -> Vec<String> {
    csv.lines()
        .skip(1)
        .filter_map(|row| row.split(',').next().map(str::to_owned))
        .collect()
}

#[tokio::test]
async fn an_export_of_one_action_more_than_the_limit_continues_before_its_last_action() {
    if !e2e_enabled() {
        return;
    }
    let harness = Harness::start(synthetic_seeds()).await;
    sqlx::query(
        "INSERT INTO pix.steward_action (kind, actor)
         SELECT 'view', 'synthetic auditor' FROM generate_series(1, $1)",
    )
    .bind(i64::from(EXPORT_LIMIT) + 1)
    .execute(harness.store.pool())
    .await
    .expect("the actions are written");
    let filter = r#""actor":"synthetic auditor""#;
    let first = post(
        &harness,
        "/operator/actions/export",
        &format!("{{{filter}}}"),
    )
    .await;
    let mut ids = exported(&first.body);
    assert_eq!(usize::try_from(EXPORT_LIMIT).ok(), Some(ids.len()));
    let next = first
        .headers
        .get(EXPORT_NEXT)
        .and_then(|value| value.to_str().ok())
        .expect("the export names where the rest begins");
    // An action made between the two parts moves no row of the second.
    sqlx::query(
        "INSERT INTO pix.steward_action (kind, actor) VALUES ('view', 'synthetic auditor')",
    )
    .execute(harness.store.pool())
    .await
    .expect("a later action is written");
    let rest = post(
        &harness,
        "/operator/actions/export",
        &format!(r#"{{{filter},"before":"{next}"}}"#),
    )
    .await;
    assert_eq!(None, rest.headers.get(EXPORT_NEXT), "nothing is left");
    ids.extend(exported(&rest.body));
    let held = ids.len();
    ids.sort();
    ids.dedup();
    assert_eq!(held, ids.len(), "no action is exported twice");
    assert_eq!(usize::try_from(EXPORT_LIMIT + 1).ok(), Some(held));
}

/// Percent-encodes `text` as a query value.
fn urlencode(text: &str) -> String {
    url::form_urlencoded::byte_serialize(text.as_bytes()).collect()
}
