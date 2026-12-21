<!-- SPDX-FileCopyrightText: Cadasto B.V. -->
<!-- SPDX-License-Identifier: BUSL-1.1 -->

# Post-quantum inventory

This page lists every cryptographic use in FerroPIX, its crates and its
release workflows, the algorithm each uses, and whether it resists a
cryptographically relevant quantum computer. The machine-readable copy is
`conformance/post-quantum.tsv`: after its `#` comment lines, one row per
use with five tab-separated columns: `use`, `algorithm`, `safe` (`yes` or `no`), `pq_standard` (the
standard that defines the post-quantum form, or `no standard yet`) and
`location`. Every change that adds, removes or changes a cryptographic use
updates the file in the same pull request, and
`scripts/checks/post-quantum.sh --update` rewrites the table below and the
README badge from it. CI fails when the table, the badge or a location
named in the file disagrees with the tree.

## The sources

- **NIST IR 8547 (final):** ECDSA, EdDSA and RSA signatures (§4.1.1) and
  ECDH, DH and RSA key establishment (§4.1.2) are deprecated after 2030 and
  disallowed after 2035. Symmetric primitives with at least 128 bits of
  classical security, AES-128 and up, SHA-256 and HMAC-SHA-256 among them,
  stay (§4.1.3). FIPS 203, 204 and 205 define ML-KEM, ML-DSA and SLH-DSA.
- **The EU coordinated implementation roadmap (NIS Cooperation Group,
  v1.1):** a use case is high-risk when its confidentiality must hold for
  10 years or more, which a patient's identity needs, and high-risk use
  cases complete the transition by 31.12.2030 (§4.2). After 2030 they use
  no quantum-vulnerable public-key mechanism stand-alone, and standardised
  hybrid solutions are recommended (§4.1).
- **RFC 10024:** the TLS 1.3 hybrid group X25519MLKEM768 (codepoint
  0x11EC), within the hybrid design of RFC 9954.
- **RFC 9964:** ML-DSA for JOSE and COSE. **RFC 9881:** ML-DSA in X.509.

A row is `safe` when every key it depends on is established or verified by
a post-quantum or hybrid mechanism, or when it is a symmetric primitive at
128 bits or more. A row whose post-quantum form has no standard yet counts
as not safe and stays out of the badge, which counts the safe rows of the
rows a post-quantum standard covers; the `no standard yet` rows of the table
below are the rest.

## What FerroPIX does

The server listener, with its `[server.tls]` set, comes from
`ferrohealth-server`, whose provider offers X25519MLKEM768 first in the TLS
1.3 key exchange, then X25519, P-256 and P-384 for a peer that lacks the
hybrid group. The server starts through its `run::Run`, which installs that
provider as the rustls process default before the job runs
(`ferrohealth-server` 0.16.5), and the console's boot installs the same
provider, so every other rustls user in FerroPIX offers the same order from
the process default: the clients FerroPIX builds
itself (the ITI-93 feed, the XCPD delivery and the console's client of the
server), the family clients built through `ferrohealth-smart`, and the
PostgreSQL connection of `sqlx`. rustls's own default order puts P-384
before X25519, and no manifest enables the `prefer-post-quantum` feature,
which rustls 0.23.48 retired. The console speaks plain HTTP behind an
ingress that terminates TLS.

The server picks the group. A rustls server from 0.23.49 on picks by
`NamedGroup::rank`, whatever order the client lists: a post-quantum group
first, then P-384, P-521 and X448, then X25519 and P-256, in TLS 1.2 as in
TLS 1.3. So the server listener agrees on X25519MLKEM768 with every client
that offers it, and each client FerroPIX builds agrees on X25519MLKEM768
with every peer that supports it. With a peer that lacks the hybrid, the
classical group is the peer's choice: P-384 from a rustls peer that
supports it, which is no weaker than X25519. Tests show each client
FerroPIX builds itself offering X25519MLKEM768, X25519, P-256 and P-384 in
that order, recorded from its ClientHello, and agreeing on X25519MLKEM768
with a peer that offers it beside X25519 and on X25519 with a peer that
offers only that. The console's client, over the provider its boot
installs, agrees on P-384 with a classical peer that offers P-384.

The key exchange protects what a session carries against an attacker who
records it now and decrypts it later, the risk the roadmap gives first
place. The certificate signatures that authenticate a peer are the
algorithm of the operator's certificates. RFC 9881 (October 2025, Proposed
Standard) defines ML-DSA keys and signatures in X.509 certificates. The TLS
1.3 signature schemes for ML-DSA are defined by draft-ietf-tls-mldsa-06,
which waits in the RFC Editor queue, and IANA's TLS SignatureScheme
registry has assigned their code points: `mldsa44` 0x0904, `mldsa65` 0x0905
and `mldsa87` 0x0906
(<https://www.iana.org/assignments/tls-parameters/tls-signaturescheme.csv>,
read 2026-12-05). rustls 0.23.46 with the `aws-lc-rs` provider verifies
the three schemes and signs with a PKCS #8 ML-DSA key, and every TLS
configuration FerroPIX runs uses that provider: `ferrohealth-server`'s for
the listener and the clients built from a `[*.tls]` table, and reqwest's
for the ITI-93 feed.

Tests hold the certificate rows with material in which every key is
ML-DSA-65, so a handshake that completes signed and verified with ML-DSA:

- The server listener a `[server.tls]` table configures
  with `client_auth = "required"` present an ML-DSA-65 certificate, verify
  an ML-DSA-65 client certificate in TLS 1.3, and refuse a client that
  presents none.
- The XCPD delivery client verifies an ML-DSA-65 chain to its
  `trust_roots_without_revocation_file` and presents an ML-DSA-65 client
  identity.
- The store's PostgreSQL connection under `sslmode=verify-full` verifies an
  ML-DSA-65 chain to the root its `sslrootcert` names, agreeing on
  X25519MLKEM768 in TLS 1.3, and refuses a chain to another root. Under
  `sslmode=prefer`, sqlx's default, or `require`, sqlx verifies no
  certificate at all, so the production profile refuses those modes, and
  `verify-ca`, for a host on the network unless `[db]
  unverified_transport` is set, and the start then warns.

A chain to a platform root counts safe on the release targets, Linux on
x86_64 and aarch64 (`.github/workflows/release.yml`). There
rustls-platform-verifier 0.7.1 verifies with webpki over the same provider
(`src/verification/others.rs`) and reads its roots from `SSL_CERT_FILE`
when it is set (rustls-native-certs 0.8.5, `load_native_certs`). A Linux
test runs the XCPD delivery client with no trust roots of its own in a
child process whose `SSL_CERT_FILE` names the root of an ML-DSA-65 chain:
the delivery succeeds, and a second child whose `SSL_CERT_FILE` names
another ML-DSA-65 root is refused. macOS is no release target, and its
verifier refuses ML-DSA (FerroHEALTH/FerroSYS#470); Windows is no release
target either, and no test shows its verifier taking ML-DSA.

## JOSE signatures

`ferrohealth-smart` 0.35.0 signs and verifies every JWS in its `jws` module,
ML-DSA-44, ML-DSA-65 and ML-DSA-87 (RFC 9964, `AKP` keys) among the
algorithms. What it accepts on a verification is the list it is given:

- **Access tokens:** an issuer's `algorithms` defaults to RS256, RS384,
  PS256, PS384, ES256 and ES384. An ML-DSA parameter set is accepted where
  the list names it. FerroPIX checks no DPoP proof: it refuses an
  `[auth.dpop]` table.
- **The console's sign-in ID Token:** `[oidc] algorithms` names the
  algorithms an ID Token may carry, the three ML-DSA parameter sets among
  them; unset, the relying party's own list stands.
- **Client assertions:** a key signs with the algorithm of its kind, an
  ML-DSA key (RFC 9881 §6) with its parameter set and an RSA key with RS384.
- **Nuts presentations:** Nuts RFC021 §4.2 requires a JWT under the
  Verifiable Credentials Data Model 1.1 §6.3.1, which requires an `alg` and
  names none; the Authorization Server lists the algorithms it takes in its
  `vp_formats`. A holder with an ML-DSA key signs its presentation with the
  key's parameter set, and a holder with a P-256 or P-384 key signs ES256 or
  ES384.

`[auth] post_quantum_only = true` in the server's configuration narrows
every JWT issuer's `algorithms` left at its default to the three ML-DSA
parameter sets, and stops the start when a list names another algorithm.
The console's `[oidc] algorithms` naming only the ML-DSA parameter sets
accepts an ID Token signed with ML-DSA alone. Both are off by default, for
the issuers that still sign classically.

The badge counts the JOSE rows in that configuration: both settings on and
ML-DSA keys for the client assertions and the Nuts holder. A deployment
that leaves the settings off, or keeps classical keys, uses the classical
algorithms the rows name, and those rows are then not post-quantum safe for
it.

## The inventory

| Use | Algorithm | Safe | Post-quantum standard | Location |
|---|---|---|---|---|
| TLS 1.3 key exchange of the server listener with its [server.tls] set | X25519MLKEM768 with a client that offers it; with one that does not, the classical group rustls 0.23.49 ranks highest of those both sides support: P-384, then X25519 or P-256 | yes | RFC 10024 | `ferrohealth-server tls, app/ferropix-server/src/serve.rs` |
| TLS 1.3 key exchange of the clients FerroPIX builds: the ITI-93 feed, the XCPD delivery and the console's client of the server | X25519MLKEM768 offered first (the process default run::Run and the console's boot install), then X25519, P-256 and P-384; a peer without the hybrid chooses among those, a rustls 0.23.49 server by its rank, P-384 first | yes | RFC 10024 | `app/ferropix-server/src/serve.rs (pmir_channel), app/ferropix-server/src/xcpd/mod.rs (delivery_client), app/ferropix-console/src/console.rs (boot), app/ferropix-console/src/pix.rs` |
| TLS 1.3 key exchange of the family clients: the audit repository, the terminology server, the PMIR Consumers, the OpenID Provider, the OTLP export, the FerroPULSE usage report (TLS 1.3 alone since ferrohealth-usage-report 0.8.0) and the CRL and OCSP sources of the revocation check (since ferrohealth-server 0.16.2, pinned at 0.16.5) | X25519MLKEM768 offered first (the process default run::Run installs), then X25519, P-256 and P-384; a peer without the hybrid chooses among those, a rustls 0.23.49 server by its rank, P-384 first | yes | RFC 10024 | `ferrohealth-server tls_client, ferrohealth-server revocation, ferrohealth-smart client, ferrohealth-usage-report reporter, app/ferropix-server/src/config/section/audit.rs, app/ferropix-server/src/config/section/profiles.rs` |
| TLS 1.3 key exchange of the PostgreSQL connection | X25519MLKEM768 offered first (the process default run::Run installs) | yes | RFC 10024 | `app/ferropix-server/Cargo.toml (sqlx tls-rustls-aws-lc-rs), app/ferropix-server/tests/it/postgres_tls.rs` |
| TLS certificate verification of the PostgreSQL server under sslmode=verify-full, a chain to the root of sslrootcert | ML-DSA-44, ML-DSA-65 or ML-DSA-87 chains in TLS 1.3, or ECDSA, RSA or Ed25519, verified by webpki over sqlx's aws-lc-rs provider; under sslmode=prefer (sqlx's default) or require sqlx verifies no certificate, so profile = production refuses those modes and verify-ca for a host on the network unless [db] unverified_transport is set | yes | RFC 9881; draft-ietf-tls-mldsa-06 (IANA TLS SignatureScheme 0x0904 to 0x0906) | `app/ferropix-server/Cargo.toml (sqlx tls-rustls-aws-lc-rs), app/ferropix-server/src/store/mod.rs (options), app/ferropix-server/src/config/section/db.rs (transport), app/ferropix-server/tests/it/postgres_tls.rs` |
| TLS 1.2 key exchange where min_version lowers the minimum, on a listener, an outbound table or [usage_report] | ECDHE over X25519, P-256 or P-384, a listener choosing by the rustls 0.23.49 rank, P-384 first | no | no standard yet | `ferrohealth-server tls (protocol_versions), ferrohealth-usage-report section (min_version)` |
| TLS server and client certificate authentication | ML-DSA-44, ML-DSA-65 or ML-DSA-87 in TLS 1.3, or ECDSA, RSA or Ed25519, as the operator's certificates hold | yes | RFC 9881; draft-ietf-tls-mldsa-06 (IANA TLS SignatureScheme 0x0904 to 0x0906) | `ferrohealth-server tls, ferrohealth-server tls_client, app/ferropix-server/tests/it/post_quantum.rs, app/ferropix-server/src/xcpd/mod.rs (delivery_client)` |
| Outbound TLS certificate verification, a chain to a root of trust_roots_file or trust_roots_without_revocation_file | ML-DSA-44, ML-DSA-65 or ML-DSA-87 chains in TLS 1.3, or ECDSA, RSA or Ed25519, verified by webpki over the provider's algorithms on every operating system, the first file with a revocation check | yes | RFC 9881; draft-ietf-tls-mldsa-06 (IANA TLS SignatureScheme 0x0904 to 0x0906) | `app/ferropix-server/src/xcpd/mod.rs (delivery_client, ferrohealth-server PlatformTls), app/ferropix-server/src/config/section/audit.rs, app/ferropix-server/src/config/section/profiles.rs, app/ferropix-server/src/config/section/terminology.rs (ferrohealth-smart ServerTls over PlatformTls)` |
| Outbound TLS certificate verification, a chain to a platform root | ML-DSA-44, ML-DSA-65 or ML-DSA-87 chains in TLS 1.3 on the release targets, or ECDSA, RSA or Ed25519: on Linux (x86_64 and aarch64 musl, the only release targets) rustls-platform-verifier verifies with webpki over the provider's algorithms, ML-DSA included; macOS (its verifier refuses ML-DSA, FerroHEALTH/FerroSYS#470) and Windows (untested) are not release targets | yes | RFC 9881; draft-ietf-tls-mldsa-06 (IANA TLS SignatureScheme 0x0904 to 0x0906) | `app/ferropix-server/src/xcpd/mod.rs (delivery_client, ferrohealth-server PlatformTls), app/ferropix-server/src/config/section/audit.rs, app/ferropix-server/src/config/section/profiles.rs, app/ferropix-server/src/config/section/terminology.rs (ferrohealth-smart ServerTls over PlatformTls), app/ferropix-server/src/xcpd/mod.rs (platform_root test, Linux), .github/workflows/release.yml` |
| TLS record protection | AES-128-GCM, AES-256-GCM, ChaCha20-Poly1305 | yes | NIST IR 8547 4.1.3 | `ferrohealth-server tls` |
| Access token verification with [auth] post_quantum_only = true (FerroPIX checks no DPoP proof) | ML-DSA-44, ML-DSA-65 or ML-DSA-87 (AKP) alone; off (the default), RS256, RS384, PS256, PS384, ES256 and ES384, and an ML-DSA parameter set where an algorithms list names it | yes | RFC 9964 | `ferrohealth-smart resource, app/ferropix-server/src/config/section/auth.rs, app/ferropix-server/src/auth` |
| Client assertions FerroPIX signs (private_key_jwt) with an ML-DSA key, as the example configures it | ML-DSA-44, ML-DSA-65 or ML-DSA-87, the parameter set of the key (ML-DSA-65 in the example); with a classical key RS384 (RSA) by default, RS256 to PS512, ES256, ES384 or EdDSA | yes | RFC 9964 | `ferrohealth-smart client assertion, app/ferropix-server/src/config/section/audit.rs, app/ferropix-server/tests/it/outbound_ml_dsa.rs` |
| Console sign-in ID token verification with [oidc] algorithms naming ML-DSA alone | ML-DSA-44, ML-DSA-65 or ML-DSA-87 alone; unset, the relying party's list | yes | RFC 9964 | `ferrohealth-smart oidc, ferrohealth-session config, app/ferropix-console/src/config/mod.rs` |
| Identifier sealing at rest | AES-256-GCM, HMAC-SHA-256, HKDF-SHA-256 | yes | NIST IR 8547 4.1.3 | `app/ferropix-server/src/store/seal.rs` |
| Nuts verifiable presentations FerroPIX signs with an ML-DSA holder key | ML-DSA-44, ML-DSA-65 or ML-DSA-87, the parameter set of the key, where the Authorization Server lists it in vp_formats; with an EC key ES256 or ES384 | yes | RFC 9964 | `crates/nl-generic-functions/src/nuts_auth/holder.rs, crates/nl-generic-functions/src/nuts_auth/mod.rs` |
| Basic password hashing | Argon2id | yes | NIST IR 8547 4.1.3 | `ferrohealth-smart basic, app/ferropix-server/src/config/section/auth.rs` |
| crates.io publishing | Trusted Publishing (OIDC token from GitHub, RS256) | no | no standard yet | `.github/workflows/release.yml, .github/workflows/publish-crates.yml` |
| Release provenance and SBOM attestations | Sigstore attestation (ECDSA P-256) | no | no standard yet | `.github/workflows/release-build.yml, .github/workflows/release-image.yml, .github/workflows/release-console.yml, .github/workflows/release-crate.yml` |
