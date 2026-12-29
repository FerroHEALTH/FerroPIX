// SPDX-FileCopyrightText: Cadasto B.V.
// SPDX-License-Identifier: BUSL-1.1

//! The `[auth]` section, which is `ferrohealth-smart`'s `AuthSection`, and
//! the `[trust]` section beside it.
//!
//! `[auth]` names the issuers whose tokens the server accepts, each an
//! `[auth.issuer.<name>]` table naming its `issuer`, a SMART App Launch 2.2
//! authorization server unless it declares `kind = "federation"`, its
//! audience the public base URL unless set, its tokens verified against the
//! issuer's key set or by its RFC 7662 introspection endpoint, the trust roots and the Basic users of the
//! development profile, each granted its scopes by `[basic_grants]`;
//! `ferrohealth-smart` resolves it, with the issuer URL
//! rule of RFC 8414 §2, the audience of RFC 9068 §4 and the asymmetric
//! algorithms of RFC 8725 §3.1. A Basic user is a person: a grant of a `system/`
//! scope is refused, since a machine uses the client credentials grant
//! (RFC 6749 §4.4). Its `product_scope` is the scope of a data steward,
//! `__ferropix.steward` unless set; the administrator's is `[operator]
//! admin_scope`. Both take an extension form of SMART App Launch 2.2.0,
//! Scopes and Launch Context, §Extensibility.
//!
//! `[[trust.issuer]]` lists, for each issuer by the name of its
//! `[auth.issuer.<name>]` table, the client ids a token of that issuer may
//! carry to feed a domain (PIXm 3.1.0 §2:3.104.5). The binding of
//! a client to its issuer is FerroPIX's own design: two authorization
//! servers may each mint a token for a client of the same name.

use std::collections::{BTreeMap, BTreeSet};

use ferrohealth_smart::basic::PasswordStore;
use ferrohealth_smart::config::{AuthSection, BasicGrants, Resolved};
use ferrohealth_smart::scope::{is_extension_scope, is_scope_token};
use serde::{Deserialize, Serialize};

use crate::config::Profile;
use crate::config::error::Error;
use crate::config::section::operator::Operator;

/// The steward scope when `[auth] product_scope` is empty.
pub const STEWARD_SCOPE: &str = "__ferropix.steward";

/// The key of the scope that erases a record.
const ERASURE_SCOPE: &str = "operator.erasure_scope";

/// The `[auth]` section as written: `ferrohealth-smart`'s.
#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(transparent)]
pub struct Auth(pub AuthSection);

/// The `[trust]` section as written.
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(default, deny_unknown_fields)]
pub struct Trust {
    /// What each issuer's tokens are honoured for (`[[trust.issuer]]`).
    pub issuer: Vec<TrustedIssuer>,
}

/// One `[[trust.issuer]]` entry.
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(default, deny_unknown_fields)]
pub struct TrustedIssuer {
    /// The issuer, by the name of its `[auth.issuer.<name>]` table.
    pub issuer: String,
    /// The client ids this issuer may vouch for as a Patient Identity Source.
    pub clients: Vec<String>,
}

/// The scopes of the people who work at the operator API, each other than the rest.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProductScopes {
    /// The scope of a data steward.
    pub steward: String,
    /// The scope of an administrator.
    pub admin: String,
    /// The scope that erases a record; `None` admits nobody.
    pub erasure: Option<String>,
}

/// The `[auth]` and `[trust]` sections, resolved.
#[derive(Debug)]
pub struct AuthSettings {
    /// What `ferrohealth-smart` resolved: the issuers' settings or the
    /// introspection check, and the Basic store.
    pub resolved: Resolved,
    /// The scopes of the operator API.
    pub scopes: ProductScopes,
    /// The Source clients each issuer may vouch for, by issuer identifier.
    pub clients: BTreeMap<String, BTreeSet<String>>,
}

impl AuthSettings {
    /// Returns whether a Source authenticated as `client` can be admitted:
    /// an issuer lists it in its `clients`. A Basic user never is one.
    #[must_use]
    pub fn admits(&self, client: &str) -> bool {
        self.clients
            .values()
            .any(|clients| clients.contains(client))
    }
}

impl Auth {
    /// Resolves the section under `profile`, with `trust`, the Basic users'
    /// `grants`, the scopes of `operator` and `base`, the public
    /// base URL, the audience of every issuer whose table names none.
    ///
    /// # Errors
    /// Returns [`Error::Value`] for `enabled = false`, an `[auth.dpop]` or
    /// `[auth.issuer.<name>.party]` table, a Basic user's
    /// granted `roles` or an issuer's `role_claims`,
    /// which FerroPIX would never apply, a
    /// product scope in no
    /// extension form, two equal product scopes, a `[[trust.issuer]]` that
    /// names no `[auth.issuer.<name>]` table or one named twice, or a client id
    /// outside RFC 6749 Appendix A.1; [`Error::DevelopmentOnly`] for Basic
    /// users or a scope that erases under production; [`Error::BasicSystemScope`] for a Basic user
    /// granted a `system/` scope; [`Error::BasicGrants`] for a grant naming a
    /// user `[[auth.basic.users]]` does not list; and [`Error::Auth`] for every rule
    /// `ferrohealth-smart` checks: no issuer and no Basic
    /// user, an issuer name outside the name form, an issuer outside the URL
    /// rule, a symmetric algorithm, a skew over the bound, a profile refused,
    /// an `[auth.issuer.introspection]` that breaks a rule, an `[auth.tls]` that
    /// is no PEM of certificates, a Basic user it refuses, and under
    /// `auth.post_quantum_only` an issuer `algorithms` naming an algorithm
    /// that is no ML-DSA parameter set.
    pub fn resolve(
        &self,
        profile: Profile,
        trust: &Trust,
        grants: &BasicGrants,
        operator: &Operator,
        base: &str,
    ) -> Result<AuthSettings, Error> {
        let section = &self.0;
        // NOTE: no specification governs this: our own design; every route but
        // health carries identity data, so the surface is never open.
        if !section.enabled {
            return Err(value(
                "auth.enabled",
                "FerroPIX always authenticates its callers",
            ));
        }
        unapplied(section, grants)?;
        if section.basic.is_some() && profile == Profile::Production {
            return Err(Error::DevelopmentOnly {
                key: String::from("auth.basic"),
                rule: "a Basic user sends a reusable password on every request",
            });
        }
        persons_only(grants)?;
        let steward_scope = if section.product_scope.is_empty() {
            STEWARD_SCOPE.to_owned()
        } else {
            section.product_scope.clone()
        };
        let erasure = operator.erasure_scope.as_deref();
        if erasure.is_some() && profile == Profile::Production {
            return Err(Error::DevelopmentOnly {
                key: String::from(ERASURE_SCOPE),
                rule: "no release erases a record yet",
            });
        }
        let admin_scope = operator.admin_scope.as_str();
        let scopes = [
            ("auth.product_scope", steward_scope.as_str()),
            ("operator.admin_scope", admin_scope),
        ];
        for (key, scope) in scopes
            .into_iter()
            .chain(erasure.map(|scope| (ERASURE_SCOPE, scope)))
        {
            if !(is_scope_token(scope) && is_extension_scope(scope)) {
                return Err(value(
                    key,
                    "a scope token that is a full URI or starts with __ (SMART App Launch 2.2.0)",
                ));
            }
        }
        if steward_scope == admin_scope {
            return Err(value(
                "operator.admin_scope",
                "it must differ from the steward scope, auth.product_scope",
            ));
        }
        if erasure.is_some_and(|scope| scope == steward_scope || scope == admin_scope) {
            return Err(value(
                ERASURE_SCOPE,
                "it must differ from auth.product_scope and operator.admin_scope",
            ));
        }
        let mut resolved = section
            .resolve_with_tls(&ferrohealth_smart::config::ServerTls, &[base])
            .map_err(|source| Error::Auth { source })?;
        resolved.basic = granted(resolved.basic.take(), grants)?;
        let clients = clients(section, trust)?;
        Ok(AuthSettings {
            resolved,
            scopes: ProductScopes {
                steward: steward_scope,
                admin: admin_scope.to_owned(),
                erasure: erasure.map(str::to_owned),
            },
            clients,
        })
    }
}

/// Refuses each table of `section` FerroPIX would read and never apply, as
/// it refuses `server.caller_rate`.
///
/// `[auth.dpop]` sets the `DPoP` proof check (RFC 9449) a product builds with
/// its own replay store, and FerroPIX builds none: its callers are backend
/// services and persons holding bearer tokens, and no IHE profile it serves
/// asks for `DPoP`. `[auth.issuer.<name>.party]` binds a person's login to a
/// party, and FerroPIX keeps no party. A Basic user's granted `roles` and
/// an issuer's `role_claims` are refused too, since the permission table reads
/// scopes. An issuer's `federation` and `attributes` tables are applied: the
/// first classifies the tokens of a `federation` issuer, the second states the
/// professional's attributes the audit record carries ([`crate::audit::records::Call::of`]).
fn unapplied(section: &AuthSection, grants: &BasicGrants) -> Result<(), Error> {
    // NOTE: no specification governs this: our own design; a key that would be read and
    // never applied is refused, so an operator never believes it is in force.
    if section.dpop.is_some() {
        return Err(value(
            "auth.dpop",
            "FerroPIX checks no DPoP proof (RFC 9449), so the table would never apply",
        ));
    }
    if let Some(user) = grants
        .users
        .iter()
        .find_map(|(user, grant)| (!grant.roles.is_empty()).then_some(user))
    {
        return Err(value(
            &format!("basic_grants.{user}.roles"),
            "FerroPIX's permission table reads scopes, so a role would never apply",
        ));
    }
    for (name, entry) in section.issuers() {
        if entry.party.is_some() {
            return Err(value(
                &format!("auth.issuer.{name}.party"),
                "FerroPIX binds no login to a party, so the table would never apply",
            ));
        }
        if entry.role_claims.is_some() {
            return Err(value(
                &format!("auth.issuer.{name}.role_claims"),
                "FerroPIX's permission table reads scopes, so a role would never apply",
            ));
        }
    }
    Ok(())
}

/// Refuses a Basic user `grants` grants a `system/` scope.
///
/// A Basic credential is a person's, never a machine's, and
/// `ferrohealth-smart` classifies it as a person (its `Caller::basic`); a
/// `system/` scope (SMART App Launch 2.2.0, Scopes and Launch Context) on
/// it would grant a person what only a client credentials token (RFC 6749
/// §4.4) may hold.
fn persons_only(grants: &BasicGrants) -> Result<(), Error> {
    for (user, grant) in &grants.users {
        if grant
            .scopes
            .iter()
            .any(|scope| scope.split(' ').any(|token| token.starts_with("system/")))
        {
            return Err(Error::BasicSystemScope { user: user.clone() });
        }
    }
    Ok(())
}

/// Returns the Basic users of `store` with the scopes of `grants` granted,
/// `None` when `[auth]` admits no Basic user and nothing is granted.
///
/// A grant naming a user the store does not admit is refused, also when
/// `[auth]` lists no Basic user at all, so a misspelt user-id never grants
/// silently (no specification governs this: our own design).
fn granted(
    store: Option<PasswordStore>,
    grants: &BasicGrants,
) -> Result<Option<PasswordStore>, Error> {
    let store = match store {
        Some(store) => store,
        None if grants.users.is_empty() => return Ok(None),
        None => PasswordStore::new(),
    };
    store
        .with_grants(grants)
        .map(Some)
        .map_err(|source| Error::BasicGrants { source })
}

/// Returns the Source clients of each `[[trust.issuer]]`, by the identifier
/// of the issuer it names, each the name of an `[auth.issuer.<name>]` table
/// of `section`.
fn clients(
    section: &AuthSection,
    trust: &Trust,
) -> Result<BTreeMap<String, BTreeSet<String>>, Error> {
    let mut clients = BTreeMap::new();
    for (index, entry) in trust.issuer.iter().enumerate() {
        let Some(identifier) = section
            .issuer
            .get(&entry.issuer)
            .map(|issuer| issuer.issuer.expose().to_owned())
        else {
            return Err(value(
                &format!("trust.issuer[{index}].issuer"),
                "the name of an [auth.issuer.<name>] table",
            ));
        };
        if !entry.clients.iter().all(|client| is_client_id(client)) {
            return Err(value(
                &format!("trust.issuer[{index}].clients"),
                "a client id of the RFC 6749 Appendix A.1 characters, not empty",
            ));
        }
        let listed: BTreeSet<String> = entry.clients.iter().cloned().collect();
        if clients.insert(identifier, listed).is_some() {
            return Err(value(
                &format!("trust.issuer[{index}].issuer"),
                "an earlier entry names this issuer",
            ));
        }
    }
    Ok(clients)
}

/// Returns an [`Error::Value`] under `key`.
fn value(key: &str, rule: &'static str) -> Error {
    Error::Value {
        key: key.to_owned(),
        rule,
    }
}

/// Returns whether `client` is a client id of RFC 6749 Appendix A.1:
/// `*VSCHAR`, `%x20-7E`, here not empty.
fn is_client_id(client: &str) -> bool {
    !client.is_empty() && client.chars().all(|c| matches!(c, ' '..='~'))
}

#[cfg(test)]
mod tests {
    use ferrohealth_secret::secret_url::SecretUrl;
    use ferrohealth_smart::basic::StoreError;
    use ferrohealth_smart::config::{
        AuthSection, BasicGrant, BasicGrants, BasicSection, BasicUser, ConfigError, IssuerEntry,
    };
    use ferrohealth_smart::party::config::PartySection;
    use ferrohealth_smart::sender::proof::DpopSection;
    use secrecy::SecretString;

    use super::{Auth, STEWARD_SCOPE, Trust, TrustedIssuer, is_client_id};
    use crate::config::Profile;
    use crate::config::error::Error;
    use crate::config::section::operator::Operator;
    use ferrohealth_smart::jws::algorithm::Algorithm;

    const ADMIN: &str = "__ferropix.admin";

    /// The `[operator]` section with the scope [`ADMIN`] and no scope that erases.
    fn operator() -> Operator {
        operator_as(ADMIN)
    }

    /// The `[operator]` section with the administrator scope `admin` alone.
    fn operator_as(admin: &str) -> Operator {
        Operator {
            admin_scope: admin.to_owned(),
            ..Operator::default()
        }
    }

    const BASE: &str = "https://pix.example.org/fhir";

    /// Returns the section with one SMART issuer per URL of `issuers`,
    /// the first named `idp`, the next `idp1`, `idp2` and so on.
    fn auth(issuers: &[&str]) -> Auth {
        Auth(AuthSection {
            issuer: issuers
                .iter()
                .enumerate()
                .map(|(index, issuer)| {
                    (
                        name(index),
                        IssuerEntry {
                            issuer: SecretUrl::new(*issuer),
                            ..IssuerEntry::default()
                        },
                    )
                })
                .collect(),
            ..AuthSection::default()
        })
    }

    fn name(index: usize) -> String {
        if index == 0 {
            String::from("idp")
        } else {
            format!("idp{index}")
        }
    }

    fn basic(user: &str) -> BasicSection {
        BasicSection {
            users: vec![BasicUser {
                user: user.to_owned(),
                password_hash: Some(SecretString::from(
                    "$argon2id$v=19$m=19456,t=2,p=1$c3ludGhldGljLXNhbHQtMTY$AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA",
                )),
                ..BasicUser::default()
            }],
            ..BasicSection::default()
        }
    }

    fn grants(user: &str, scopes: &[&str], roles: &[&str]) -> BasicGrants {
        BasicGrants {
            users: [(
                user.to_owned(),
                BasicGrant {
                    scopes: scopes.iter().map(|scope| (*scope).to_owned()).collect(),
                    roles: roles.iter().map(|role| (*role).to_owned()).collect(),
                },
            )]
            .into(),
        }
    }

    fn trust(entries: &[(&str, &[&str])]) -> Trust {
        Trust {
            issuer: entries
                .iter()
                .map(|(issuer, clients)| TrustedIssuer {
                    issuer: (*issuer).to_owned(),
                    clients: clients.iter().map(|client| (*client).to_owned()).collect(),
                })
                .collect(),
        }
    }

    #[test]
    fn an_issuer_resolves_and_admits_exactly_the_clients_its_trust_entry_lists() {
        let url = "https://idp.example.org/realms/pix";
        let resolved = auth(&[url])
            .resolve(
                Profile::Production,
                &trust(&[("idp", &["lab-source"])]),
                &BasicGrants::default(),
                &operator(),
                BASE,
            )
            .expect("one issuer resolves");
        assert_eq!(1, resolved.resolved.issuers.len());
        assert!(resolved.admits("lab-source"));
        assert!(!resolved.admits("other-source"));
        assert_eq!(STEWARD_SCOPE, resolved.scopes.steward);
        assert_eq!(ADMIN, resolved.scopes.admin);
    }

    #[test]
    fn a_section_with_no_issuer_and_no_basic_user_and_a_disabled_one_are_refused() {
        let error = auth(&[])
            .resolve(
                Profile::Production,
                &Trust::default(),
                &BasicGrants::default(),
                &operator(),
                BASE,
            )
            .expect_err("a surface that admits no credential fails closed");
        assert!(matches!(error, Error::Auth { .. }), "{error:?}");
        let mut off = auth(&["https://idp.example.org"]);
        off.0.enabled = false;
        let error = off
            .resolve(
                Profile::Production,
                &Trust::default(),
                &BasicGrants::default(),
                &operator(),
                BASE,
            )
            .expect_err("FerroPIX is never open");
        assert!(
            matches!(&error, Error::Value { key, .. } if key == "auth.enabled"),
            "{error:?}"
        );
    }

    /// Resolves the scope that erases, `scope`, under `profile`.
    fn erasing(profile: Profile, scope: &str) -> Result<Option<String>, Error> {
        let operator = Operator {
            erasure_scope: Some(scope.to_owned()),
            ..operator()
        };
        let auth = auth(&["https://idp.example.org"]);
        let grants = BasicGrants::default();
        auth.resolve(profile, &Trust::default(), &grants, &operator, BASE)
            .map(|resolved| resolved.scopes.erasure)
    }

    #[test]
    fn a_scope_that_erases_is_its_own_and_no_production_server_has_one() {
        let own = "__ferropix.erasure";
        let resolved = erasing(Profile::Development, own).expect("it resolves");
        assert_eq!(Some(own), resolved.as_deref());
        let refused = erasing(Profile::Production, own);
        assert!(
            matches!(&refused, Err(Error::DevelopmentOnly { key, .. }) if key == "operator.erasure_scope"),
            "{refused:?}"
        );
        for scope in [ADMIN, STEWARD_SCOPE, "system/Patient.d", ""] {
            let refused = erasing(Profile::Development, scope);
            assert!(
                matches!(&refused, Err(Error::Value { key, .. }) if key == "operator.erasure_scope"),
                "{scope}: {refused:?}"
            );
        }
        assert_eq!(None, Operator::default().erasure_scope, "it has no default");
    }

    /// Resolves `auth` under `[auth] post_quantum_only = true`.
    fn post_quantum(auth: &Auth) -> Result<super::AuthSettings, Error> {
        let mut auth = auth.clone();
        auth.0.post_quantum_only = true;
        auth.resolve(
            Profile::Production,
            &Trust::default(),
            &BasicGrants::default(),
            &operator(),
            BASE,
        )
    }

    #[test]
    fn post_quantum_only_narrows_the_default_list_and_keeps_an_ml_dsa_one() {
        let narrowed = post_quantum(&auth(&["https://idp.example.org"])).expect("resolves");
        let algorithms: Vec<_> = narrowed
            .resolved
            .issuers
            .iter()
            .map(|settings| settings.algorithms.clone())
            .collect();
        assert_eq!(
            vec![ferrohealth_smart::jws::algorithm::ML_DSA.to_vec()],
            algorithms
        );
        let mut chosen = auth(&["https://idp.example.org"]);
        if let Some(entry) = chosen.0.issuer.get_mut("idp") {
            entry.algorithms = vec![Algorithm::MlDsa87];
        }
        let kept = post_quantum(&chosen).expect("resolves");
        assert_eq!(
            Some(&vec![Algorithm::MlDsa87]),
            kept.resolved
                .issuers
                .first()
                .map(|settings| &settings.algorithms)
        );
        let off = auth(&["https://idp.example.org"])
            .resolve(
                Profile::Production,
                &Trust::default(),
                &BasicGrants::default(),
                &operator(),
                BASE,
            )
            .expect("resolves");
        assert_eq!(
            Some(&IssuerEntry::default().algorithms),
            off.resolved
                .issuers
                .first()
                .map(|settings| &settings.algorithms)
        );
    }

    #[test]
    fn post_quantum_only_refuses_an_issuer_listing_a_classical_algorithm() {
        let mut classical = auth(&["https://idp.example.org"]);
        if let Some(entry) = classical.0.issuer.get_mut("idp") {
            entry.algorithms = vec![Algorithm::MlDsa65, Algorithm::Es256];
        }
        let error = post_quantum(&classical).expect_err("ES256 under post_quantum_only");
        assert!(
            matches!(
                &error,
                Error::Auth {
                    source: ConfigError::ClassicalAlgorithm { key, .. }
                } if key == "auth.issuer.idp.algorithms"
            ),
            "{error:?}"
        );
    }

    #[test]
    fn an_issuer_the_family_crate_refuses_is_refused() {
        let error = auth(&["http://idp.example.org"])
            .resolve(
                Profile::Production,
                &Trust::default(),
                &BasicGrants::default(),
                &operator(),
                BASE,
            )
            .expect_err("RFC 8414 §2 wants https off loopback");
        assert!(matches!(error, Error::Auth { .. }), "{error:?}");
    }

    #[test]
    fn a_trust_entry_of_an_unknown_issuer_named_twice_or_with_a_bad_client_id_is_refused() {
        let url = "https://idp.example.org";
        for (bad, key) in [
            (trust(&[("other", &[])]), "trust.issuer[0].issuer"),
            (trust(&[(url, &[])]), "trust.issuer[0].issuer"),
            (
                trust(&[("idp", &[]), ("idp", &[])]),
                "trust.issuer[1].issuer",
            ),
            (trust(&[("idp", &["caf\u{e9}"])]), "trust.issuer[0].clients"),
        ] {
            let error = auth(&[url])
                .resolve(
                    Profile::Production,
                    &bad,
                    &BasicGrants::default(),
                    &operator(),
                    BASE,
                )
                .expect_err("refused");
            assert!(
                matches!(&error, Error::Value { key: named, .. } if named == key),
                "{key}: {error:?}"
            );
        }
        assert!(is_client_id("lab source 1"));
        assert!(!is_client_id(""));
        assert!(!is_client_id("tab\there"));
    }

    #[test]
    fn a_product_scope_in_no_extension_form_and_two_equal_scopes_are_refused() {
        let url = "https://idp.example.org";
        let mut bad = auth(&[url]);
        bad.0.product_scope = String::from("steward");
        assert!(matches!(
            bad.0.resolve(&[BASE]),
            Err(ConfigError::ProductScope { .. })
        ));
        assert!(matches!(
            auth(&[url]).resolve(
                Profile::Production,
                &Trust::default(),
                &BasicGrants::default(),
                &operator_as("admin"),
                BASE
            ),
            Err(Error::Value { .. })
        ));
        assert!(matches!(
            auth(&[url]).resolve(
                Profile::Production,
                &Trust::default(),
                &BasicGrants::default(),
                &operator_as(STEWARD_SCOPE),
                BASE
            ),
            Err(Error::Value { .. })
        ));
        let mut uri = auth(&[url]);
        uri.0.product_scope = String::from("https://pix.example.org/scope/steward");
        let resolved = uri
            .resolve(
                Profile::Production,
                &Trust::default(),
                &BasicGrants::default(),
                &operator(),
                BASE,
            )
            .expect("a full URI is an extension scope");
        assert_eq!(
            "https://pix.example.org/scope/steward",
            resolved.scopes.steward
        );
    }

    #[test]
    fn a_basic_user_is_refused_under_production_and_is_no_source_under_development() {
        let mut person = auth(&[]);
        person.0.basic = Some(basic("dev-steward"));
        let steward = grants("dev-steward", &[STEWARD_SCOPE], &[]);
        let error = person
            .resolve(
                Profile::Production,
                &Trust::default(),
                &steward,
                &operator(),
                BASE,
            )
            .expect_err("Basic is a development credential");
        assert!(
            matches!(&error, Error::DevelopmentOnly { key, .. } if key == "auth.basic"),
            "{error:?}"
        );
        let resolved = person
            .resolve(
                Profile::Development,
                &Trust::default(),
                &steward,
                &operator(),
                BASE,
            )
            .expect("development admits a Basic person");
        assert!(
            !resolved.admits("dev-steward"),
            "a Basic user is a person, never a Source"
        );
    }

    #[test]
    fn a_basic_user_granted_a_system_scope_is_refused_naming_the_user() {
        for scopes in [
            &["system/Patient.cud"][..],
            &[STEWARD_SCOPE, "system/Patient.rs"][..],
            &["__ferropix.steward system/Subscription.cruds"][..],
        ] {
            let mut machine = auth(&[]);
            machine.0.basic = Some(basic("east-lab"));
            let error = machine
                .resolve(
                    Profile::Development,
                    &Trust::default(),
                    &grants("east-lab", scopes, &[]),
                    &operator(),
                    BASE,
                )
                .expect_err("a Basic credential is never a machine's");
            assert!(
                matches!(&error, Error::BasicSystemScope { user } if user == "east-lab"),
                "{scopes:?}: {error:?}"
            );
            assert!(error.to_string().contains("east-lab"), "{error}");
            assert!(error.to_string().contains("client credentials"), "{error}");
        }
    }

    #[test]
    fn a_grant_naming_a_user_auth_does_not_list_is_refused_naming_the_user() {
        let url = "https://idp.example.org";
        let mut listed = auth(&[url]);
        listed.0.basic = Some(basic("dev-steward"));
        for section in [listed, auth(&[url])] {
            let error = section
                .resolve(
                    Profile::Development,
                    &Trust::default(),
                    &grants("dev-stewart", &[STEWARD_SCOPE], &[]),
                    &operator(),
                    BASE,
                )
                .expect_err("a misspelt user-id never grants");
            assert!(
                matches!(
                    &error,
                    Error::BasicGrants {
                        source: StoreError::UnknownUser { username },
                    } if username == "dev-stewart"
                ),
                "{error:?}"
            );
        }
    }

    #[test]
    fn a_dpop_or_party_table_or_a_basic_role_the_server_never_applies_is_refused_naming_its_key() {
        let url = "https://idp.example.org";
        let mut dpop = auth(&[url]);
        dpop.0.dpop = Some(DpopSection::default());
        let mut party = auth(&[url]);
        if let Some(entry) = party.0.issuer.get_mut("idp") {
            entry.party = Some(PartySection::default());
        }
        let mut roles = auth(&[url]);
        roles.0.basic = Some(basic("dev-steward"));
        let steward = grants("dev-steward", &[STEWARD_SCOPE], &["steward"]);
        let mut role_claims = auth(&[url, "https://idp.example.org/second"]);
        if let Some(entry) = role_claims.0.issuer.get_mut("idp1") {
            entry.role_claims = Some(vec![String::from("groups")]);
        }
        let none = BasicGrants::default();
        for (section, granted, key) in [
            (dpop, &none, "auth.dpop"),
            (party, &none, "auth.issuer.idp.party"),
            (roles, &steward, "basic_grants.dev-steward.roles"),
            (role_claims, &none, "auth.issuer.idp1.role_claims"),
        ] {
            let error = section
                .resolve(
                    Profile::Production,
                    &Trust::default(),
                    granted,
                    &operator(),
                    BASE,
                )
                .expect_err("a table read and never applied is refused");
            assert!(
                matches!(&error, Error::Value { key: named, .. } if named == key),
                "{key}: {error:?}"
            );
            assert!(error.to_string().contains("never apply"), "{error}");
        }
    }

    #[test]
    fn an_issuer_naming_only_its_url_is_a_smart_issuer() {
        let resolved = auth(&["https://idp.example.org"])
            .resolve(
                Profile::Production,
                &Trust::default(),
                &BasicGrants::default(),
                &operator(),
                BASE,
            )
            .expect("an issuer table needs no kind");
        assert_eq!(1, resolved.resolved.issuers.len());
    }
}
