// SPDX-FileCopyrightText: Cadasto B.V.
// SPDX-License-Identifier: BUSL-1.1

//! The `[[pseudonym_domain]]` seed: the pseudonymisation domains written to
//! the store at start when they are absent, never updated, so the database
//! stays the record.
//!
//! A pseudonymisation domain is a namespace, the system a person's pseudonym
//! carries in ITI-83 (PIXm 3.1.0 §2:3.83.4.1.2.2), and names the clients
//! that read its pseudonyms, each of which mints one when it asks first. No
//! specification governs the seed: our own design.

use std::collections::BTreeSet;

use serde::{Deserialize, Serialize};

use crate::config::error::Error;
use crate::config::section::domain::{DomainSeed, is_system};

/// One `[[pseudonym_domain]]` entry as written.
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(default, deny_unknown_fields)]
pub struct PseudonymDomain {
    /// The namespace: an absolute URI, the system of the pseudonyms.
    pub namespace: String,
    /// The name a steward reads.
    pub name: String,
    /// The client ids that read the domain's pseudonyms in ITI-83, each
    /// minting one when it asks first; none when only a steward mints.
    pub consumer_client_ids: Vec<String>,
    /// The client ids that read a pseudonym already minted and never cause
    /// one.
    pub reader_client_ids: Vec<String>,
    /// The client ids whose PMIR subscriptions carry the pseudonyms, each one
    /// of those that read them.
    pub subscriber_client_ids: Vec<String>,
}

/// One seeded pseudonymisation domain, resolved.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PseudonymSeed {
    /// The namespace.
    pub namespace: String,
    /// The name a steward reads.
    pub name: String,
    /// The clients that read its pseudonyms in ITI-83.
    pub clients: Clients,
    /// The clients whose PMIR subscriptions carry them.
    pub subscribers: Vec<String>,
}

/// The clients a pseudonymisation domain names, each once.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Clients {
    /// Those that read its pseudonyms and mint one when they ask first.
    pub consumers: Vec<String>,
    /// Those that read a pseudonym already minted and never cause one.
    pub readers: Vec<String>,
}

impl Clients {
    /// Returns the clients `consumers` and `readers` name, trimmed, or `None`
    /// when one is blank or named twice in the two.
    #[must_use]
    pub fn named(consumers: &[String], readers: &[String]) -> Option<Self> {
        let mut seen = BTreeSet::new();
        let mut trimmed = |given: &[String]| -> Option<Vec<String>> {
            given
                .iter()
                .map(|client| client.trim())
                .map(|client| {
                    (!client.is_empty() && seen.insert(client.to_owned()))
                        .then(|| client.to_owned())
                })
                .collect()
        };
        Some(Self {
            consumers: trimmed(consumers)?,
            readers: trimmed(readers)?,
        })
    }

    /// Returns the clients `given` names whose subscriptions carry the
    /// pseudonyms, trimmed, or `None` when one is named twice or reads none.
    #[must_use]
    pub fn subscribing(&self, given: &[String]) -> Option<Vec<String>> {
        let mut seen = BTreeSet::new();
        given
            .iter()
            .map(|client| client.trim())
            .map(|client| {
                let reads = self.consumers.iter().chain(&self.readers);
                (reads.into_iter().any(|named| named == client) && seen.insert(client))
                    .then(|| client.to_owned())
            })
            .collect()
    }
}

/// Returns each client that may read the pseudonyms of a domain of `seeds` and that no
/// domain names as a subscriber, with the namespace it reads: its feed carries none.
#[must_use]
pub fn unfed(seeds: &[PseudonymSeed]) -> Vec<(&str, &str)> {
    let fed: BTreeSet<&String> = seeds.iter().flat_map(|seed| &seed.subscribers).collect();
    seeds
        .iter()
        .flat_map(|seed| {
            let reads = seed.clients.consumers.iter().chain(&seed.clients.readers);
            reads.map(|client| (client, seed.namespace.as_str()))
        })
        .filter(|(client, _)| !fed.contains(client))
        .map(|(client, namespace)| (client.as_str(), namespace))
        .collect()
}

/// Resolves the seed against the identifier domains `domains` it may not
/// share a system with.
///
/// # Errors
/// Returns [`Error::Missing`] for an entry without its namespace or name,
/// [`Error::Value`] for a namespace that is no absolute URI or a consumer
/// that is blank or named twice or a subscriber that reads none of the domain's
/// pseudonyms or is one in two domains, and [`Error::DuplicateNamespace`] for a
/// namespace seeded twice or held by an identifier domain.
pub fn resolve(
    entries: &[PseudonymDomain],
    domains: &[DomainSeed],
) -> Result<Vec<PseudonymSeed>, Error> {
    let systems: BTreeSet<&str> = domains
        .iter()
        .map(|domain| domain.system.as_str())
        .collect();
    let mut seen = BTreeSet::new();
    let mut seeds: Vec<PseudonymSeed> = Vec::with_capacity(entries.len());
    for (index, entry) in entries.iter().enumerate() {
        let key = |field: &str| format!("pseudonym_domain[{index}].{field}");
        for (field, text) in [("namespace", &entry.namespace), ("name", &entry.name)] {
            if text.trim().is_empty() {
                return Err(Error::Missing { key: key(field) });
            }
        }
        if !is_system(&entry.namespace) {
            return Err(Error::Value {
                key: key("namespace"),
                rule: "an absolute URI without whitespace, and a urn:oid: that is a FHIR R4 oid",
            });
        }
        let Some(clients) = Clients::named(&entry.consumer_client_ids, &entry.reader_client_ids)
        else {
            return Err(Error::Value {
                key: key("consumer_client_ids"),
                rule: "client ids, none blank and each named once, in these and in reader_client_ids",
            });
        };
        // NOTE: GDPR Art 4(5): one message with the pseudonyms of two domains links them.
        let subscribers = clients
            .subscribing(&entry.subscriber_client_ids)
            .filter(|named| {
                let mut taken = seeds.iter().flat_map(|seed| &seed.subscribers);
                !taken.any(|client| named.contains(client))
            });
        let Some(subscribers) = subscribers else {
            return Err(Error::Value {
                key: key("subscriber_client_ids"),
                rule: "client ids that consumer_client_ids or reader_client_ids name, each in one domain",
            });
        };
        if systems.contains(entry.namespace.as_str()) || !seen.insert(entry.namespace.as_str()) {
            return Err(Error::DuplicateNamespace {
                index,
                namespace: entry.namespace.clone(),
            });
        }
        seeds.push(PseudonymSeed {
            namespace: entry.namespace.clone(),
            name: entry.name.trim().to_owned(),
            clients,
            subscribers,
        });
    }
    Ok(seeds)
}

#[cfg(test)]
mod tests {
    use super::{PseudonymDomain, resolve, unfed};
    use crate::config::error::Error;
    use crate::config::section::domain::{DomainKind, DomainSeed};

    fn entry(namespace: &str) -> PseudonymDomain {
        PseudonymDomain {
            namespace: namespace.to_owned(),
            name: String::from("Clinical domain"),
            consumer_client_ids: vec![String::from("ferroehr"), String::from(" ferrobridge ")],
            ..PseudonymDomain::default()
        }
    }

    #[test]
    fn a_namespace_is_a_uri_seeded_once_and_held_by_no_identifier_domain() {
        let domain = DomainSeed {
            system: String::from("urn:oid:2.999.1.1"),
            name: String::from("East"),
            kind: DomainKind::Local,
            identifier_type: ferropix_operator_api::patient::IdentifierType::Pi,
            source_client_id: String::from("east-lab"),
            sensitive: true,
            time_zone: None,
        };
        let seeds = resolve(&[entry("urn:oid:2.999.9.1")], std::slice::from_ref(&domain))
            .expect("resolves");
        assert_eq!(vec!["ferroehr", "ferrobridge"], seeds[0].clients.consumers);
        assert!(matches!(
            resolve(&[entry("not a uri")], &[]),
            Err(Error::Value { .. })
        ));
        assert!(matches!(
            resolve(
                &[entry("urn:oid:2.999.9.1"), entry("urn:oid:2.999.9.1")],
                &[]
            ),
            Err(Error::DuplicateNamespace { index: 1, .. })
        ));
        assert!(matches!(
            resolve(&[entry("urn:oid:2.999.1.1")], &[domain]),
            Err(Error::DuplicateNamespace { index: 0, .. })
        ));
    }

    #[test]
    fn a_consumer_is_named_once_and_never_blank() {
        for named in [vec!["ferroehr", " "], vec!["ferroehr", "ferroehr "]] {
            let entry = PseudonymDomain {
                consumer_client_ids: named.into_iter().map(str::to_owned).collect(),
                ..entry("urn:oid:2.999.9.1")
            };
            assert!(matches!(resolve(&[entry], &[]), Err(Error::Value { .. })));
        }
        let both = PseudonymDomain {
            reader_client_ids: vec![String::from("ferroehr")],
            ..entry("urn:oid:2.999.9.1")
        };
        assert!(
            matches!(resolve(&[both], &[]), Err(Error::Value { .. })),
            "a client mints or only reads"
        );
    }

    #[test]
    fn a_subscriber_reads_the_domain_and_is_one_in_no_other() {
        let subscribing = |namespace: &str, clients: &[&str]| PseudonymDomain {
            subscriber_client_ids: clients.iter().map(|&client| client.to_owned()).collect(),
            ..entry(namespace)
        };
        let seeds = resolve(&[subscribing("urn:oid:2.999.9.1", &["ferroehr "])], &[])
            .expect("a reader may subscribe");
        assert_eq!(vec!["ferroehr"], seeds[0].subscribers);
        for refused in [
            vec![subscribing("urn:oid:2.999.9.1", &["other"])],
            vec![subscribing("urn:oid:2.999.9.1", &["ferroehr", "ferroehr"])],
            vec![
                subscribing("urn:oid:2.999.9.1", &["ferroehr"]),
                subscribing("urn:oid:2.999.9.2", &["ferroehr"]),
            ],
        ] {
            assert!(matches!(resolve(&refused, &[]), Err(Error::Value { .. })));
        }
    }

    #[test]
    fn a_reader_no_domain_names_as_a_subscriber_is_unfed() {
        let mut fed = entry("urn:oid:2.999.9.1");
        fed.subscriber_client_ids = vec![String::from("ferroehr")];
        let seeds = resolve(&[fed, entry("urn:oid:2.999.9.2")], &[]).expect("two domains");
        assert_eq!(
            vec![
                ("ferrobridge", "urn:oid:2.999.9.1"),
                ("ferrobridge", "urn:oid:2.999.9.2"),
            ],
            unfed(&seeds)
        );
    }

    #[test]
    fn the_one_consumer_client_id_of_before_the_list_is_an_unknown_key() {
        let refused = toml::from_str::<PseudonymDomain>(
            "namespace = \"urn:oid:2.999.9.1\"\nname = \"Clinical\"\nconsumer_client_id = \"ferroehr\"\n",
        )
        .expect_err("the key is refused");
        assert!(
            refused.to_string().contains("consumer_client_id"),
            "{refused}"
        );
    }
}
