// SPDX-FileCopyrightText: Cadasto B.V.
// SPDX-License-Identifier: BUSL-1.1

//! The key exchange of the console's client of the FerroPIX server: it
//! prefers X25519MLKEM768 (RFC 10024) and agrees on X25519 with a peer
//! that lacks it. The peer's certificate is trusted by no root, so each call
//! ends after the key exchange.
//!
//! The listener `[server.tls]` configures: it agrees on X25519MLKEM768 with
//! a client that offers it and on X25519 with one that does not, presents an
//! ML-DSA-65 certificate (RFC 9881) and verifies an ML-DSA-65 client
//! certificate in TLS 1.3, and answers the `healthcheck` probe over TLS.
//! Every certificate is synthetic, generated when the case runs.

use std::collections::BTreeMap;
use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use ferropix_console::config::Config;
use ferropix_console::config::settings::{PixSettings, Settings};
use ferropix_console::pix::{AccessToken, Pix};
use ferropix_console::server::{ConsoleState, HEALTH, router};
use ferropix_testkit::tls::{Keys, KxPeer, Pki};
use secrecy::SecretString;
use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};
use tokio_rustls::TlsConnector;
use tokio_rustls::rustls::crypto::aws_lc_rs::kx_group;
use tokio_rustls::rustls::crypto::{CryptoProvider, SupportedKxGroup, aws_lc_rs};
use tokio_rustls::rustls::pki_types::pem::PemObject as _;
use tokio_rustls::rustls::pki_types::{CertificateDer, PrivateKeyDer, ServerName};
use tokio_rustls::rustls::{ClientConfig, NamedGroup, ProtocolVersion, RootCertStore};
use url::Url;

/// The group the console's client agreed on with `peer` in one probe.
async fn agreed_by_the_console(peer: &KxPeer) -> Option<NamedGroup> {
    let pix = Pix::new(&PixSettings {
        base: Url::parse(&format!("https://{}/", peer.address())).expect("a base"),
        timeout: Duration::from_secs(10),
        admin_scope: String::from("system/*.cruds"),
    })
    .expect("the client builds");
    let probe = pix
        .probe(&AccessToken::new(SecretString::from("synthetic-token")))
        .await;
    assert!(
        !probe.is_up(),
        "the peer's certificate is trusted by no root"
    );
    peer.agreed(0).expect("the connection is recorded")
}

#[tokio::test]
async fn the_console_client_prefers_x25519mlkem768() {
    let peer =
        KxPeer::start(vec![kx_group::X25519, kx_group::X25519MLKEM768]).expect("the peer starts");
    assert_eq!(
        Some(NamedGroup::X25519MLKEM768),
        agreed_by_the_console(&peer).await
    );
}

#[tokio::test]
async fn the_console_client_agrees_on_x25519_with_a_classical_only_peer() {
    let peer = KxPeer::start(vec![kx_group::X25519]).expect("the peer starts");
    assert_eq!(Some(NamedGroup::X25519), agreed_by_the_console(&peer).await);
}

/// A binary with no argument of its own, for the run path case.
#[derive(Debug, clap::Parser)]
struct Cli {}

// NOTE: rustls `server/hs.rs`; the peer takes the first group of the client's list it supports,
// so a client over rustls 0.23.48's default order would agree on P-384 here.
#[test]
fn the_console_client_over_the_run_path_defaults_falls_back_to_x25519() {
    let peer = KxPeer::start(vec![
        kx_group::SECP384R1,
        kx_group::X25519,
        kx_group::SECP256R1,
    ])
    .expect("the peer starts");
    let code = ferrohealth_server::run::Run::new("ferropix-console").run(
        ["ferropix-console"],
        |_: Cli| async {
            assert_eq!(Some(NamedGroup::X25519), agreed_by_the_console(&peer).await);
            Ok(std::process::ExitCode::SUCCESS)
        },
    );
    assert_eq!(std::process::ExitCode::SUCCESS, code);
}

/// The settings of a console on a loopback port whose `[server.tls]`
/// serves the server certificate of `pki`, written under `directory`, with
/// `client_auth = "required"` against the authority of `pki` when `mutual`.
fn tls_settings(pki: &Pki, directory: &Path, mutual: bool) -> Settings {
    let file = |name: &str, pem: &str| {
        let path = directory.join(name);
        std::fs::write(&path, pem).expect("the PEM is written");
        path.display().to_string()
    };
    let clients = if mutual {
        format!(
            "client_auth = \"required\"\nclient_ca_file = \"{}\"\n",
            file("clients.pem", pki.authority())
        )
    } else {
        String::new()
    };
    let text = format!(
        "[server]\nlisten = \"127.0.0.1:0\"\n\n[server.tls]\ncertificate_file = \"{}\"\n\
         key_file = \"{}\"\n{clients}\n[pix]\nbase_url = \"http://127.0.0.1:9/\"\n",
        file("console.pem", pki.server_certificate()),
        file("console.key", pki.server_key()),
    );
    Config::from_sources(Some(&text), &BTreeMap::new())
        .expect("the configuration reads")
        .resolve()
        .expect("the configuration resolves")
}

/// Serves the console `settings` describe on a loopback port; returns the
/// settings with the bound port as `listen`.
async fn start(mut settings: Settings) -> Settings {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
        .await
        .expect("a loopback port");
    settings.listen = listener.local_addr().expect("an address");
    let state = ConsoleState::new(settings.clone())
        .await
        .expect("the state builds");
    let lifecycle = state.lifecycle().clone();
    tokio::spawn(ferropix_console::server::serve(
        listener,
        router(state),
        settings.tls.clone(),
        lifecycle,
        std::future::pending(),
    ));
    settings
}

/// What one `GET` of the health route over TLS saw: the group and the
/// protocol version agreed on, and the answer, empty when it was refused.
struct Seen {
    group: Option<NamedGroup>,
    version: Option<ProtocolVersion>,
    answer: String,
}

/// Sends one `GET` of the health route to the console at `settings`,
/// offering `groups`, trusting the authority of `pki` and presenting its
/// client certificate when `present` holds.
async fn get_over_tls(
    settings: &Settings,
    pki: &Pki,
    groups: Vec<&'static dyn SupportedKxGroup>,
    present: bool,
) -> Seen {
    let mut roots = RootCertStore::empty();
    roots
        .add(CertificateDer::from_pem_slice(pki.authority().as_bytes()).expect("the authority"))
        .expect("a root");
    let provider = CryptoProvider {
        kx_groups: groups,
        ..aws_lc_rs::default_provider()
    };
    let builder = ClientConfig::builder_with_provider(Arc::new(provider))
        .with_safe_default_protocol_versions()
        .expect("the versions")
        .with_root_certificates(roots);
    let config = if present {
        builder
            .with_client_auth_cert(
                vec![
                    CertificateDer::from_pem_slice(pki.client_certificate().as_bytes())
                        .expect("the client certificate"),
                ],
                PrivateKeyDer::from_pem_slice(pki.client_key().as_bytes()).expect("the key"),
            )
            .expect("the client identity")
    } else {
        builder.with_no_client_auth()
    };
    let tcp = tokio::net::TcpStream::connect(settings.listen)
        .await
        .expect("the listener accepts");
    let name = ServerName::try_from("localhost").expect("a server name");
    let Ok(mut tls) = TlsConnector::from(Arc::new(config))
        .connect(name, tcp)
        .await
    else {
        return Seen {
            group: None,
            version: None,
            answer: String::new(),
        };
    };
    let connection = tls.get_ref().1;
    let group = connection
        .negotiated_key_exchange_group()
        .map(SupportedKxGroup::name);
    let version = connection.protocol_version();
    let mut answer = Vec::new();
    let request = format!("GET {HEALTH} HTTP/1.1\r\nhost: localhost\r\nconnection: close\r\n\r\n");
    if tls.write_all(request.as_bytes()).await.is_ok() {
        // A refused client certificate surfaces as an alert on this read, which ends the answer.
        let _read = tls.read_to_end(&mut answer).await;
    }
    Seen {
        group,
        version,
        answer: String::from_utf8_lossy(&answer).into_owned(),
    }
}

// NOTE: RFC 10024; the listener offers X25519MLKEM768 first, so a client that offers it agrees
// on it, and a client that offers X25519 alone is still served.
#[tokio::test(flavor = "multi_thread")]
async fn the_listener_agrees_on_x25519mlkem768_and_still_serves_a_classical_client() {
    let pki = Pki::generate(Keys::EcdsaP256).expect("the material");
    let directory = tempfile::tempdir().expect("a temporary directory");
    let settings = start(tls_settings(&pki, directory.path(), false)).await;
    for (groups, agreed) in [
        (
            vec![kx_group::X25519MLKEM768, kx_group::X25519],
            NamedGroup::X25519MLKEM768,
        ),
        (vec![kx_group::X25519], NamedGroup::X25519),
    ] {
        let seen = get_over_tls(&settings, &pki, groups, false).await;
        assert_eq!(Some(agreed), seen.group);
        assert_eq!(Some(ProtocolVersion::TLSv1_3), seen.version);
        assert!(seen.answer.starts_with("HTTP/1.1 200"), "{}", seen.answer);
    }
}

// NOTE: RFC 9881 and draft-ietf-tls-mldsa-06 (IANA TLS SignatureScheme 0x0905); every key is
// ML-DSA-65, so the listener's and the client's CertificateVerify can only be ML-DSA in TLS 1.3.
#[tokio::test(flavor = "multi_thread")]
async fn the_listener_presents_an_ml_dsa_certificate_and_verifies_an_ml_dsa_client() {
    let pki = Pki::generate(Keys::MlDsa65).expect("the ML-DSA material");
    let directory = tempfile::tempdir().expect("a temporary directory");
    let settings = start(tls_settings(&pki, directory.path(), true)).await;
    let groups = || vec![kx_group::X25519MLKEM768, kx_group::X25519];
    let seen = get_over_tls(&settings, &pki, groups(), true).await;
    assert_eq!(Some(ProtocolVersion::TLSv1_3), seen.version);
    assert!(seen.answer.starts_with("HTTP/1.1 200"), "{}", seen.answer);
    let refused = get_over_tls(&settings, &pki, groups(), false).await;
    assert!(
        !refused.answer.starts_with("HTTP/1.1 200"),
        "a client without a certificate is served: {}",
        refused.answer
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn the_healthcheck_probes_a_tls_listener_over_tls() {
    let pki = Pki::generate(Keys::EcdsaP256).expect("the material");
    let directory = tempfile::tempdir().expect("a temporary directory");
    let settings = start(tls_settings(&pki, directory.path(), false)).await;
    let outcome = ferropix_console::command::probe(&settings).await;
    assert_eq!(0, outcome.exit_code(), "{outcome}");
}
