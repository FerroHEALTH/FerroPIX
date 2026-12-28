// SPDX-FileCopyrightText: Cadasto B.V.
// SPDX-License-Identifier: BUSL-1.1

//! The identifier domain an HL7 v2 assigning authority names, and the
//! assigning authority a domain is written with.
//!
//! An assigning authority is the `HD` in CX-4: a namespace id, or a universal
//! id with its type, or all three, which then name the same entity (ITI TF-2
//! §3.8.4.1.2.3, §3.9.4.1.2.2). A domain is the `system` of a FHIR
//! identifier. A universal id of type `ISO` is the OID of the system
//! `urn:oid:<oid>` and one of type `URI` is the system itself; a namespace
//! id is found in `[hl7v2.namespaces]`. The universal id decides over a name
//! beside it, and one sent without its type can contradict it. An answer writes every subcomponent
//! (ITI TF-2 §3.9.4.2.2.5: "the Assigning Authority component returned shall
//! include ALL subcomponents"), the namespace id empty for a domain the
//! configuration names none for. The mapping from an `HD` to a FHIR system
//! follows ITI TF-2 §Z.9.1, where FHIR names the assigning
//! authority by a URI, an OID as `urn:oid:`, and an actor maps between an
//! `HD` and a URI by configuration, and ITI TF-2 §Z.9.1.2, where CX-4 is
//! `Identifier.system` (with `&1.2.3.4.5.6&ISO` as `urn:oid:1.2.3.4.5.6`);
//! the HL7 v2-to-FHIR 1.0.0 map `datatype-cx-to-identifier` also maps CX-4 to
//! `Identifier.system`.

use std::collections::BTreeMap;

use ferrobridge_hl7v2::parse::Component;
use ferrobridge_hl7v2::parse::authority::Authority;

/// The prefix of a system that names an OID.
const OID: &str = "urn:oid:";

/// One assigning authority as a message carries it.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Hd {
    /// HD-1, the namespace id.
    pub namespace: Option<String>,
    /// HD-2, the universal id.
    pub universal: Option<String>,
    /// HD-3, the universal id's type.
    pub kind: Option<String>,
}

impl Hd {
    /// Reads the assigning authority from the subcomponents of `component`.
    #[must_use]
    pub fn of(component: Option<&Component>) -> Self {
        let part = |position: usize| {
            component
                .and_then(|component| component.subcomponent(position))
                .map(str::to_owned)
        };
        Self {
            namespace: part(1),
            universal: part(2),
            kind: part(3),
        }
    }

    /// Returns whether no subcomponent is valued.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.namespace.is_none() && self.universal.is_none() && self.kind.is_none()
    }
}

/// The namespace ids of the domains, both ways.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Authorities {
    /// The system each namespace id names.
    by_namespace: BTreeMap<String, String>,
    /// The namespace id of each system.
    by_system: BTreeMap<String, String>,
}

impl Authorities {
    /// Returns the authorities of `namespaces`, the namespace id of each
    /// system, which the configuration admitted one per namespace.
    #[must_use]
    pub fn new(namespaces: &BTreeMap<String, String>) -> Self {
        Self {
            by_namespace: namespaces
                .iter()
                .map(|(system, namespace)| (namespace.clone(), system.clone()))
                .collect(),
            by_system: namespaces.clone(),
        }
    }

    /// Returns the system `hd` names, `None` for one it names no domain by.
    ///
    /// A universal id with its type decides, whatever name stands beside it. A
    /// name decides beside any other universal id, unless that is the OID of
    /// another domain: then the two contradict each other and name none.
    // NOTE: ITI TF-2 §3.8.4.1.2.3: with all three valued, "the first subcomponent shall reference
    // the same entity as is referenced by the second and third components".
    #[must_use]
    pub fn system(&self, hd: &Hd) -> Option<String> {
        if let (Some(universal), Some(kind)) = (&hd.universal, &hd.kind) {
            if kind.eq_ignore_ascii_case("ISO") {
                return Some(format!("{OID}{universal}"));
            }
            if kind.eq_ignore_ascii_case("URI") {
                return Some(universal.clone());
            }
        }
        let named = self.by_namespace.get(hd.namespace.as_ref()?)?;
        (!self.contradicts(hd, named)).then(|| named.clone())
    }

    /// Whether the universal id of `hd` is an OID sent without the type `ISO`
    /// and names another domain than `named`, the system of its name.
    ///
    /// A `named` that is no OID is contradicted only by the OID of a domain
    /// `[hl7v2.namespaces]` holds, since one authority can have both. No
    /// specification governs this: our own design.
    fn contradicts(&self, hd: &Hd, named: &str) -> bool {
        let Some(id) = hd.universal.as_deref() else {
            return false;
        };
        let kind = hd.kind.as_deref().unwrap_or_default();
        if !(Authority::Universal { id, kind }).is_untyped_oid() {
            return false;
        }
        let id = id.trim_matches(' ');
        let system = format!("{OID}{}", id.strip_prefix(OID).unwrap_or(id));
        system != named && (named.starts_with(OID) || self.by_system.contains_key(&system))
    }

    /// Returns the assigning authority of `system`: its namespace id, its
    /// universal id and the universal id's type.
    #[must_use]
    pub fn of_system(&self, system: &str) -> [String; 3] {
        let namespace = self.by_system.get(system).cloned().unwrap_or_default();
        match system.strip_prefix(OID) {
            Some(oid) => [namespace, oid.to_owned(), String::from("ISO")],
            None => [namespace, system.to_owned(), String::from("URI")],
        }
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use super::{Authorities, Hd};

    fn authorities() -> Authorities {
        Authorities::new(&BTreeMap::from([(
            String::from("urn:oid:2.999.1.1"),
            String::from("EAST"),
        )]))
    }

    fn hd(namespace: Option<&str>, universal: Option<&str>, kind: Option<&str>) -> Hd {
        Hd {
            namespace: namespace.map(str::to_owned),
            universal: universal.map(str::to_owned),
            kind: kind.map(str::to_owned),
        }
    }

    #[test]
    fn every_form_of_an_assigning_authority_names_its_domain() {
        let authorities = authorities();
        let east = Some(String::from("urn:oid:2.999.1.1"));
        assert_eq!(authorities.system(&hd(Some("EAST"), None, None)), east);
        assert_eq!(
            authorities.system(&hd(None, Some("2.999.1.1"), Some("ISO"))),
            east
        );
        assert_eq!(
            authorities.system(&hd(Some("EAST"), Some("2.999.1.1"), Some("ISO"))),
            east
        );
        assert_eq!(
            authorities.system(&hd(None, Some("https://example.org/mrn"), Some("URI"))),
            Some(String::from("https://example.org/mrn"))
        );
        assert_eq!(authorities.system(&hd(Some("WEST"), None, None)), None);
        assert_eq!(
            authorities.system(&hd(None, Some("example.org"), Some("DNS"))),
            None
        );
    }

    #[test]
    fn a_universal_id_with_its_type_decides_over_the_name() {
        let authorities = authorities();
        assert_eq!(
            authorities.system(&hd(Some("EAST"), Some("2.999.9.9"), Some("ISO"))),
            Some(String::from("urn:oid:2.999.9.9"))
        );
        assert_eq!(
            authorities.system(&hd(Some("WEST"), Some("2.999.1.1"), Some("ISO"))),
            Some(String::from("urn:oid:2.999.1.1"))
        );
    }

    #[test]
    fn an_oid_without_its_type_that_contradicts_the_name_names_no_domain() {
        let authorities = authorities();
        for (id, kind) in [
            ("2.999.9.9", None),
            (" 2.999.9.9 ", None),
            ("urn:oid:2.999.9.9", None),
            ("2.999.9.9", Some("L")),
        ] {
            let read = authorities.system(&hd(Some("EAST"), Some(id), kind));
            assert_eq!(read, None, "{id:?} of the type {kind:?}");
        }
    }

    #[test]
    fn a_universal_id_that_does_not_contradict_the_name_leaves_it_to_decide() {
        let authorities = authorities();
        let east = Some(String::from("urn:oid:2.999.1.1"));
        for (id, kind) in [
            ("2.999.1.1", None),
            (" 2.999.1.1", None),
            ("urn:oid:2.999.1.1", None),
            ("east.example.org", Some("DNS")),
            ("east.example.org", None),
        ] {
            let read = authorities.system(&hd(Some("EAST"), Some(id), kind));
            assert_eq!(read, east, "{id:?} of the type {kind:?}");
        }
    }

    #[test]
    fn a_name_of_a_uri_is_contradicted_by_the_oid_of_another_known_domain_alone() {
        let lab = String::from("https://lab.example/mrn");
        let authorities = Authorities::new(&BTreeMap::from([
            (lab.clone(), String::from("LAB")),
            (String::from("urn:oid:2.999.1.1"), String::from("EAST")),
        ]));
        let named = |id| authorities.system(&hd(Some("LAB"), Some(id), None));
        assert_eq!(named("2.999.1.1"), None);
        assert_eq!(named("2.999.9.9"), Some(lab));
    }

    #[test]
    fn an_answer_writes_every_subcomponent() {
        let authorities = authorities();
        assert_eq!(
            authorities.of_system("urn:oid:2.999.1.1"),
            [
                String::from("EAST"),
                String::from("2.999.1.1"),
                String::from("ISO")
            ]
        );
        assert_eq!(
            authorities.of_system("https://ferropix.example/"),
            [
                String::new(),
                String::from("https://ferropix.example/"),
                String::from("URI")
            ]
        );
    }
}
