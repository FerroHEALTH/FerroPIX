// SPDX-FileCopyrightText: Cadasto B.V.
// SPDX-License-Identifier: BUSL-1.1

//! The identifier and pseudonymisation domains the registry pages read, as
//! the wiremock server answers them. Every domain, actor and reason is
//! invented.

use ferropix_operator_api::domain::{
    DayFeeds, Domain, DomainPage, Domains, Feed, FeedOutcome, Unread,
};
use ferropix_operator_api::patient::{Channel, DomainKind, IdentifierType};
use ferropix_operator_api::pseudonym::{
    PseudonymDomain, PseudonymDomainPage, PseudonymDomains, ResolutionEntry,
};
use ferropix_testkit::problem::{ProblemError, refusal};
use wiremock::matchers::{body_string_contains, method, path};
use wiremock::{Mock, MockServer, ResponseTemplate};

use super::PERSON;

/// The identifier domain the domain page shows.
pub(super) const LABORATORY: &str = "0193f2c0-0000-7000-8000-000000000013";

/// The pseudonymisation domain its page shows.
pub(super) const COHORT: &str = "0193f2c0-0000-7000-8000-000000000040";

/// One identifier domain, fed by `source`, last fed at `last`.
fn domain(
    (id, system, name): (&str, &str, &str),
    kind: DomainKind,
    source: &str,
    (records, last): (u64, &str),
) -> Domain {
    Domain {
        id: format!("0193f2c0-0000-7000-8000-0000000000{id}"),
        system: format!("urn:oid:{system}"),
        name: name.to_owned(),
        kind,
        identifier_type: if kind == DomainKind::Authoritative {
            IdentifierType::Ni
        } else {
            IdentifierType::Mr
        },
        sensitive: kind == DomainKind::Authoritative,
        source_client_id: source.to_owned(),
        time_zone: None,
        answered_by: None,
        created_at: String::from("2025-02-04T09:00:00Z"),
        created_by: (id == "13").then(|| String::from("Ava Steward")),
        match_exactly: kind == DomainKind::Authoritative,
        retired_at: None,
        records,
        last_fed: Some(last.to_owned()),
        moments_kept: None,
    }
}

/// Every identifier domain.
pub(super) fn domains() -> Domains {
    let local = DomainKind::Local;
    let mut retired = domain(
        ("19", "2.999.10.9", "Old lab system"),
        local,
        "hospital-ehr",
        (61_118, "2025-03-02T10:00:00Z"),
    );
    retired.retired_at = Some(String::from("2025-03-02T10:00:00Z"));
    Domains {
        domains: vec![
            domain(
                ("10", "2.999.10.0", "National ID (BSN)"),
                DomainKind::Authoritative,
                "hospital-ehr",
                (391_204, "2026-12-18T13:59:57Z"),
            ),
            domain(
                ("11", "2.999.10.1", "Hospital EHR"),
                local,
                "hospital-ehr",
                (402_877, "2026-12-18T13:59:57Z"),
            ),
            domain(
                ("12", "2.999.10.2", "GP network"),
                local,
                "hospital-ehr",
                (188_310, "2026-12-18T13:56:00Z"),
            ),
            domain(
                ("13", "2.999.10.3", "Laboratory"),
                local,
                "hospital-ehr",
                (256_019, "2026-12-18T13:59:48Z"),
            ),
            domain(
                ("14", "2.999.10.4", "Pharmacy"),
                local,
                "pharmacy",
                (97_442, "2026-12-18T13:59:20Z"),
            ),
            retired,
        ],
        next: None,
    }
}

/// The laboratory's page: thirty days of feeds and its last four.
fn laboratory() -> DomainPage {
    let feed = |at: &str, outcome: FeedOutcome, person: Option<&str>| Feed {
        at: format!("2026-12-18T{at}Z"),
        channel: Channel::V2,
        outcome,
        person: person.map(str::to_owned),
    };
    DomainPage {
        domain: domains().domains.swap_remove(3),
        feeds: vec![
            feed("13:59:48", FeedOutcome::Revised, Some(PERSON)),
            feed(
                "13:59:31",
                FeedOutcome::Created,
                Some("0193f2a4-82a1-7000-8000-000000000002"),
            ),
            feed("13:58:57", FeedOutcome::Created, None),
            feed(
                "13:58:12",
                FeedOutcome::Revised,
                Some("0193f2a4-9b03-7000-8000-000000000003"),
            ),
        ],
        fed_per_day: (19..=48)
            .map(|day: u64| DayFeeds {
                day: if day <= 30 {
                    format!("2026-11-{day:02}")
                } else {
                    format!("2026-12-{:02}", day - 30)
                },
                versions: 7_400 + (day * 397) % 1_900 - if day % 7 < 2 { 4_100 } else { 0 },
            })
            .collect(),
        unread: Unread {
            births: 1_284,
            genders: 0,
        },
    }
}

/// One pseudonymisation domain for `recipients`.
fn pseudonym_domain(
    (id, namespace, name): (&str, &str, &str),
    recipients: &[&str],
    (pseudonyms, resolutions): (u64, u64),
    created_at: &str,
) -> PseudonymDomain {
    PseudonymDomain {
        id: format!("0193f2c0-0000-7000-8000-0000000000{id}"),
        namespace: format!("urn:oid:{namespace}"),
        name: name.to_owned(),
        consumer_client_ids: recipients.iter().map(|&client| client.to_owned()).collect(),
        subscriber_client_ids: Vec::new(),
        reader_client_ids: (id == "40")
            .then(|| String::from("cohort-query"))
            .into_iter()
            .collect(),
        created_at: created_at.to_owned(),
        retired_at: None,
        pseudonyms,
        resolutions_30d: resolutions,
        created_by: (id == "40").then(|| String::from("Ava Steward")),
    }
}

/// Every pseudonymisation domain.
pub(super) fn pseudonym_domains() -> PseudonymDomains {
    let mut pilot = pseudonym_domain(
        ("43", "2.999.40.9", "Pilot study 2023"),
        &["research-office"],
        (2_041, 0),
        "2023-02-01T09:00:00Z",
    );
    pilot.retired_at = Some(String::from("2024-02-01T09:00:00Z"));
    PseudonymDomains {
        domains: vec![
            pseudonym_domain(
                ("40", "2.999.40.1", "Research cohort A"),
                &["research-office", "cohort-data-warehouse"],
                (48_210, 3),
                "2025-01-14T09:00:00Z",
            ),
            pseudonym_domain(
                ("41", "2.999.40.2", "Quality registry"),
                &["quality-department"],
                (112_904, 0),
                "2024-05-06T09:00:00Z",
            ),
            pseudonym_domain(
                ("42", "2.999.40.3", "Regional exchange"),
                &["regio-xchg"],
                (9_377, 1),
                "2026-10-01T09:00:00Z",
            ),
            pilot,
        ],
    }
}

/// The cohort's page: its month and its three latest resolutions.
fn cohort() -> PseudonymDomainPage {
    let entry = |at: &str, actor: &str, reason: &str| ResolutionEntry {
        at: at.to_owned(),
        actor: actor.to_owned(),
        reason: reason.to_owned(),
    };
    PseudonymDomainPage {
        domain: pseudonym_domains().domains.swap_remove(0),
        added_this_month: 312,
        repointed_this_month: 14,
        subscribers_without: vec![String::from("cohort-query")],
        latest: vec![
            entry(
                "2026-12-12T11:40:00Z",
                "Noor Reviewer",
                "Re-contact for consent, study RA-14",
            ),
            entry(
                "2026-12-02T09:05:00Z",
                "Noor Reviewer",
                "Data correction requested by the person",
            ),
            entry(
                "2026-11-24T15:22:00Z",
                "Ava Steward",
                "Safety follow-up, study RA-09",
            ),
        ],
    }
}

/// Answers the domain pages' reads on `pix`, and refuses a new domain of the
/// system the laboratory holds, as the server does.
pub(super) async fn mount(pix: &MockServer) -> Result<(), ProblemError> {
    Mock::given(method("POST"))
        .and(path("/operator/domains"))
        .and(body_string_contains("urn:oid:2.999.10.3"))
        .respond_with(refusal("already-held")?)
        .mount(pix)
        .await;
    Mock::given(method("GET"))
        .and(path("/operator/domains"))
        .respond_with(ResponseTemplate::new(200).set_body_json(domains()))
        .mount(pix)
        .await;
    Mock::given(method("GET"))
        .and(path(format!("/operator/domains/{LABORATORY}")))
        .respond_with(ResponseTemplate::new(200).set_body_json(laboratory()))
        .mount(pix)
        .await;
    Mock::given(method("GET"))
        .and(path("/operator/pseudonym-domains"))
        .respond_with(ResponseTemplate::new(200).set_body_json(pseudonym_domains()))
        .mount(pix)
        .await;
    Mock::given(method("GET"))
        .and(path(format!("/operator/pseudonym-domains/{COHORT}")))
        .respond_with(ResponseTemplate::new(200).set_body_json(cohort()))
        .mount(pix)
        .await;
    Ok(())
}
