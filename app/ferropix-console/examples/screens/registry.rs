// SPDX-FileCopyrightText: Cadasto B.V.
// SPDX-License-Identifier: BUSL-1.1

//! The operator API documents the registry pages read, as the wiremock
//! server answers them. Every source, domain and message is invented.

use ferropix_operator_api::configuration::{Origin, Setting};
use ferropix_operator_api::patient::Channel;
use ferropix_operator_api::source::{
    Admission, EventCount, Health, HourMessages, Message, Source, SourcePage, Sources, Today,
};
use stub_server::MockServer;
use wiremock::matchers::{method, path};
use wiremock::{Mock, ResponseTemplate};

/// The HL7 v2 sender the source page shows.
pub(super) const SENDER: &str = "GPNET.ADT";

/// A FHIR client `issuer` vouches for.
fn client(id: &str, domains: &[&str], last: &str, today: u64) -> Source {
    Source {
        id: id.to_owned(),
        name: id.to_owned(),
        channel: Channel::Fhir,
        admission: Admission::IdentityProvider {
            issuer: String::from("acme-idp"),
        },
        domains: domains.iter().map(|domain| (*domain).to_owned()).collect(),
        last_activity: Some(last.to_owned()),
        messages_today: today,
        rejected_today: None,
        lag_seconds: None,
        health: Health::Healthy,
    }
}

/// An HL7 v2 sender of `facility` feeding `domain`.
fn sender(facility: &str, domain: &str, last: &str, counts: (u64, u64), lag: u64) -> Source {
    Source {
        id: format!("{facility}.ADT"),
        name: format!("{facility}|ADT"),
        channel: Channel::V2,
        admission: Admission::RegisteredSender {
            application: String::from("ADT"),
            facility: facility.to_owned(),
        },
        domains: vec![domain.to_owned()],
        last_activity: Some(last.to_owned()),
        messages_today: counts.0,
        rejected_today: Some(counts.1),
        lag_seconds: Some(lag),
        health: Health::of(&[0, 1], Some(lag)),
    }
}

/// The sources the list shows.
fn all() -> Vec<Source> {
    vec![
        sender(
            "GPNET",
            "urn:oid:2.999.10.2",
            "2026-12-18T13:58:02Z",
            (1_571, 6),
            240,
        ),
        client(
            "hospital-ehr",
            &["urn:oid:2.999.10.0", "urn:oid:2.999.10.1"],
            "2026-12-18T14:01:57Z",
            2_204,
        ),
        sender(
            "LABSYS",
            "urn:oid:2.999.10.3",
            "2026-12-18T14:01:48Z",
            (897, 17),
            2,
        ),
        client(
            "pharmacy",
            &["urn:oid:2.999.10.4"],
            "2026-12-18T14:01:20Z",
            140,
        ),
        Source {
            health: Health::Quiet,
            ..client("regio-xchg", &[], "2026-12-11T12:02:00Z", 0)
        },
        Source {
            health: Health::NoMessages,
            last_activity: None,
            lag_seconds: None,
            ..sender(
                "REGIONAL-REHABILITATION-CENTRE-VOORBEELDENBERG",
                "urn:oid:2.999.10.5",
                "",
                (0, 0),
                0,
            )
        },
    ]
}

/// `GET /operator/sources`.
fn sources() -> Sources {
    Sources {
        sources: all(),
        file: Some(String::from("ferropix.toml")),
    }
}

/// `GET /operator/sources/GPNET.ADT`.
fn source() -> SourcePage {
    let messages = [
        ("13:58:02", "A08", "88213", "AA", Some("7c1e"), None, 240),
        ("13:57:40", "A04", "88212", "AA", Some("81f0"), None, 236),
        ("13:55:11", "A40", "88209", "AA", Some("e811"), None, 3),
        ("13:51:27", "A04", "88204", "AE", None, Some("204"), 2),
        ("13:49:03", "A08", "88201", "AA", Some("5d22"), None, 2),
    ]
    .into_iter()
    .map(
        |(at, event, control, outcome, person, error, lag)| Message {
            at: format!("2026-12-18T{at}Z"),
            channel: Channel::V2,
            action: String::from("message"),
            outcome: outcome.to_owned(),
            control_id: Some(format!("GPN-20261218-{control}")),
            event: Some(event.to_owned()),
            person: person.map(|tail| format!("0193f2a4-{tail}-7000-8000-000000000001")),
            error: error.map(str::to_owned),
            lag_seconds: Some(lag),
        },
    )
    .collect();
    let setting = |key: &str, value: &str, origin: Origin| Setting {
        key: key.to_owned(),
        value: value.to_owned(),
        origin,
    };
    SourcePage {
        source: all().swap_remove(0),
        today: Today {
            hours: (0..=13)
                .map(|hour: u64| HourMessages {
                    hour: format!("2026-12-18T{hour:02}:00:00Z"),
                    accepted: if hour < 6 {
                        8 + hour
                    } else {
                        150 + (hour * 17) % 41
                    },
                    rejected: Some(u64::from(hour % 5 == 3)),
                })
                .collect(),
            events: [("A04", 812), ("A08", 702), ("A40", 57)]
                .into_iter()
                .map(|(event, messages)| EventCount {
                    event: event.to_owned(),
                    messages,
                })
                .collect(),
            usual_lag_seconds: Some(3),
            last_rejected: Some(String::from("2026-12-18T13:51:27Z")),
            unknown_identifiers: Some(6),
        },
        admission: vec![
            setting("hl7v2.senders", "GPNET|ADT", Origin::File),
            setting("hl7v2.listen", "2575", Origin::Environment),
            setting("matching.auto_link", "true", Origin::File),
        ],
        messages,
    }
}

/// Answers the registry pages' reads on `pix`.
pub(super) async fn mount(pix: &MockServer) {
    Mock::given(method("GET"))
        .and(path("/operator/sources"))
        .respond_with(ResponseTemplate::new(200).set_body_json(sources()))
        .mount(pix)
        .await;
    Mock::given(method("GET"))
        .and(path(format!("/operator/sources/{SENDER}")))
        .respond_with(ResponseTemplate::new(200).set_body_json(source()))
        .mount(pix)
        .await;
}
