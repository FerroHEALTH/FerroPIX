// SPDX-FileCopyrightText: Cadasto B.V.
// SPDX-License-Identifier: BUSL-1.1

//! The store's PostgreSQL connection under `sslmode=verify-full`, against a
//! stand-in that answers PostgreSQL's `SSLRequest`
//! (<https://www.postgresql.org/docs/current/protocol-flow.html#PROTOCOL-FLOW-SSL>)
//! and presents a chain whose every key is ML-DSA-65 (RFC 9881): sqlx
//! verifies the chain to the root `sslrootcert` names and sends its startup
//! message over TLS 1.3, agreeing on X25519MLKEM768 (RFC 10024), and sends
//! none when another ML-DSA-65 root is named.
//!
//! Every certificate is synthetic, generated when the case runs and never
//! committed. No specification governs the stand-in: our own design.

use std::sync::Arc;
use std::time::Duration;

use ferropix_server::config::Config;
use ferropix_server::store::Store;
use ferropix_testkit::tls::{Keys, Pki};
use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};
use tokio::task::JoinHandle;
use tokio_rustls::TlsAcceptor;
use tokio_rustls::rustls::crypto::{SupportedKxGroup, aws_lc_rs};
use tokio_rustls::rustls::pki_types::pem::PemObject as _;
use tokio_rustls::rustls::pki_types::{CertificateDer, PrivateKeyDer};
use tokio_rustls::rustls::{NamedGroup, ProtocolVersion, ServerConfig};

use crate::auth::AUDIENCE;
use crate::support::Secrets;

/// The `SSLRequest` message: length 8, request code 80877103.
const SSL_REQUEST: [u8; 8] = [0, 0, 0, 8, 0x04, 0xd2, 0x16, 0x2f];

/// What the stand-in saw once its handshake completed: the group and the
/// version agreed on.
type Seen = Option<(Option<NamedGroup>, Option<ProtocolVersion>)>;

/// Starts a stand-in for one connection presenting the server certificate
/// of `pki`; it answers `SSLRequest` with `S`, and returns what it saw once
/// the client's startup message arrived over TLS, or `None` when the
/// handshake failed.
async fn stand_in(pki: &Pki) -> (u16, JoinHandle<Seen>) {
    let config = ServerConfig::builder_with_provider(Arc::new(aws_lc_rs::default_provider()))
        .with_safe_default_protocol_versions()
        .expect("the versions")
        .with_no_client_auth()
        .with_single_cert(
            vec![
                CertificateDer::from_pem_slice(pki.server_certificate().as_bytes())
                    .expect("the certificate"),
            ],
            PrivateKeyDer::from_pem_slice(pki.server_key().as_bytes()).expect("the key"),
        )
        .expect("the stand-in's configuration");
    let acceptor = TlsAcceptor::from(Arc::new(config));
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
        .await
        .expect("a loopback port");
    let port = listener.local_addr().expect("an address").port();
    let served = tokio::spawn(async move {
        let (mut tcp, _) = listener.accept().await.expect("the store connects");
        let mut request = [0_u8; 8];
        tcp.read_exact(&mut request)
            .await
            .expect("the first message");
        assert_eq!(SSL_REQUEST, request, "the store asks for TLS first");
        tcp.write_all(b"S").await.expect("the answer is written");
        let Ok(mut tls) = acceptor.accept(tcp).await else {
            return None;
        };
        let connection = tls.get_ref().1;
        let seen = (
            connection
                .negotiated_key_exchange_group()
                .map(SupportedKxGroup::name),
            connection.protocol_version(),
        );
        let mut startup = [0_u8; 8];
        tls.read_exact(&mut startup).await.ok().map(|_| seen)
    });
    (port, served)
}

/// Connects the store to the stand-in on `port`, trusting `root` under
/// `sslmode=verify-full`, and returns what the stand-in saw.
async fn connect(port: u16, root: &str, served: JoinHandle<Seen>) -> Seen {
    let secrets = Secrets::new();
    let directory = tempfile::tempdir().expect("a temporary directory");
    let root_file = directory.path().join("root.pem");
    std::fs::write(&root_file, root).expect("the root is written");
    std::fs::write(
        &secrets.url,
        format!(
            "postgres://ferropix:synthetic@127.0.0.1:{port}/pix?sslmode=verify-full&sslrootcert={}\n",
            root_file.display()
        ),
    )
    .expect("the URL is written");
    let text = format!(
        "public_base_url = \"http://localhost:8080\"\n\n[auth.issuer.idp]\n\
         issuer = \"https://idp.example.org\"\naudience = [\"{AUDIENCE}\"]\n"
    );
    let settings = Config::from_sources(Some(&text), &secrets.environment())
        .expect("the configuration reads")
        .resolve()
        .expect("the configuration resolves");
    let connecting = tokio::spawn(async move { Store::connect(&settings.db).await.is_ok() });
    let seen = tokio::time::timeout(Duration::from_secs(20), served)
        .await
        .expect("the stand-in finishes")
        .expect("the stand-in's task");
    connecting.abort();
    seen
}

// NOTE: RFC 9881 and draft-ietf-tls-mldsa-06 (IANA TLS SignatureScheme 0x0905); every key is
// ML-DSA-65, so a startup message over TLS shows sqlx verified an ML-DSA chain to sslrootcert.
#[tokio::test(flavor = "multi_thread")]
async fn the_store_verifies_an_ml_dsa_chain_to_its_sslrootcert_and_refuses_another_root() {
    let pki = Pki::generate(Keys::MlDsa65).expect("the ML-DSA material");
    let other = Pki::generate(Keys::MlDsa65).expect("another ML-DSA authority");
    let (port, served) = stand_in(&pki).await;
    assert_eq!(
        Some((
            Some(NamedGroup::X25519MLKEM768),
            Some(ProtocolVersion::TLSv1_3)
        )),
        connect(port, pki.authority(), served).await
    );
    let (port, served) = stand_in(&pki).await;
    assert_eq!(None, connect(port, other.authority(), served).await);
}
