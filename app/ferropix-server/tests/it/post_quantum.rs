// SPDX-FileCopyrightText: Cadasto B.V.
// SPDX-License-Identifier: BUSL-1.1

//! Access tokens signed with ML-DSA-65 (RFC 9964 §5) through the guard,
//! under the issuer's default algorithms and under `[auth]
//! post_quantum_only`, and the listener `[server.tls]` configures presenting
//! an ML-DSA-65 certificate and verifying an ML-DSA-65 client certificate in
//! TLS 1.3 (RFC 9881). Every certificate is synthetic, generated when the
//! case runs and never committed.

use std::sync::Arc;

use axum::Router;
use axum::routing::get;
use ferrohealth_health::lifecycle::Lifecycle;
use ferropix_server::config::Config;
use ferropix_testkit::tls::{Keys, Pki};
use http::StatusCode;
use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};
use tokio_rustls::TlsConnector;
use tokio_rustls::rustls::pki_types::pem::PemObject as _;
use tokio_rustls::rustls::pki_types::{CertificateDer, PrivateKeyDer, ServerName};
use tokio_rustls::rustls::{ClientConfig, ProtocolVersion, RootCertStore};

use crate::auth::{
    AUDIENCE, EVERY_SCOPE, Issuer, application, bearer, guarded, handled, send, settings_with,
    uri_of,
};
use crate::support::Secrets;

/// The ML-DSA-65 key of the post-quantum cases (RFC 9964 §5), from a fixed
/// seed.
pub(crate) fn ml_dsa_key() -> ferrohealth_smart::jws::key::SigningKey {
    let algorithm = ferrohealth_smart::jws::algorithm::Algorithm::MlDsa65;
    let private = ferrohealth_smart::jws::key::PrivateKey::from_ml_dsa_seed(algorithm, &[3; 32])
        .expect("a 32-octet seed");
    ferrohealth_smart::jws::key::SigningKey::new(private, algorithm)
        .expect("an ML-DSA-65 key signs ML-DSA-65")
}

/// The claims of the test issuer's access token (RFC 9068 §2.2).
#[derive(serde::Deserialize, serde::Serialize)]
struct Claims {
    /// The issuer.
    iss: String,
    /// The audience.
    aud: String,
    /// The subject.
    sub: String,
    /// The client.
    client_id: String,
    /// The issue time.
    iat: i64,
    /// The expiry.
    exp: i64,
    /// The token's id.
    jti: String,
    /// The granted scope.
    scope: String,
}

/// The claims of the ES256 `token`, signed again with the ML-DSA-65 key as
/// `ml`.
fn ml_dsa_token(token: &str) -> String {
    let payload = token.split('.').nth(1).expect("a JWS");
    let claims: Claims = serde_json::from_slice(
        &base64::Engine::decode(&base64::engine::general_purpose::URL_SAFE_NO_PAD, payload)
            .expect("base64url"),
    )
    .expect("the claims");
    let mut header = ferrohealth_smart::jws::compact::Header::new(
        ferrohealth_smart::jws::algorithm::Algorithm::MlDsa65,
    );
    header.kid = Some(String::from("ml"));
    header.typ = Some(String::from("at+jwt"));
    ferrohealth_smart::jws::compact::encode(&header, &claims, &ml_dsa_key())
        .expect("the token signs")
}

// RFC 9964 §5: under `[auth] post_quantum_only` an issuer's default list is
// the ML-DSA parameter sets, so an ML-DSA-65 token is admitted and an ES256
// one refused; off, the default list is classical.
#[tokio::test]
async fn auth_post_quantum_only_admits_an_ml_dsa_token_and_refuses_an_es256_one() {
    let issuer = Issuer::start_with_ml_dsa().await;
    let secrets = Secrets::new();
    let route = guarded()
        .find(|route| route.interaction != "operator-dependencies")
        .expect("a guarded route");
    for on in [false, true] {
        let extra = if on {
            "[auth]\npost_quantum_only = true\n"
        } else {
            ""
        };
        let (app, _, _spool) = application(settings_with(&issuer, &secrets, extra)).await;
        let classical = issuer.token("east-lab", EVERY_SCOPE);
        let quantum = ml_dsa_token(&classical);
        let es256 = send(
            &app,
            route.method.clone(),
            &uri_of(route),
            Some(&bearer(&classical)),
        )
        .await;
        let ml_dsa = send(
            &app,
            route.method.clone(),
            &uri_of(route),
            Some(&bearer(&quantum)),
        )
        .await;
        if on {
            assert_eq!(
                StatusCode::UNAUTHORIZED,
                es256.status,
                "ES256 under the switch"
            );
            assert!(
                handled(ml_dsa.status),
                "ML-DSA-65 under the switch: {}",
                ml_dsa.status
            );
        } else {
            assert!(handled(es256.status), "ES256 by default: {}", es256.status);
            assert_eq!(
                StatusCode::UNAUTHORIZED,
                ml_dsa.status,
                "ML-DSA-65 by default"
            );
        }
    }
}

/// Serves `/` on a loopback port behind the `[server.tls]` of the
/// configuration, its certificate and its client authority taken from
/// `pki`, with `client_auth = "required"`; returns the port and the stop.
async fn mutual_listener(
    pki: &Pki,
    directory: &std::path::Path,
) -> (u16, tokio::sync::oneshot::Sender<()>) {
    let file = |name: &str, pem: &str| {
        let path = directory.join(name);
        std::fs::write(&path, pem).expect("the PEM is written");
        path.display().to_string()
    };
    let text = format!(
        "public_base_url = \"https://localhost:8443\"\n\n[server]\nlisten = \"127.0.0.1:0\"\n\n\
         [server.tls]\ncertificate_file = \"{}\"\nkey_file = \"{}\"\n\
         client_auth = \"required\"\nclient_ca_file = \"{}\"\n\n\
         [auth.issuer.idp]\nissuer = \"https://idp.example.org\"\naudience = [\"{AUDIENCE}\"]\n",
        file("server.pem", pki.server_certificate()),
        file("server.key", pki.server_key()),
        file("clients.pem", pki.authority()),
    );
    let settings = Config::from_sources(Some(&text), &Secrets::new().environment())
        .expect("the configuration reads")
        .resolve()
        .expect("the configuration resolves");
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
        .await
        .expect("a loopback port");
    let port = listener.local_addr().expect("an address").port();
    let (stop, stopped) = tokio::sync::oneshot::channel::<()>();
    tokio::spawn(async move {
        ferrohealth_server::serve::run(
            listener,
            Router::new().route("/", get(|| async { "ok" })),
            &settings.server,
            Lifecycle::default(),
            async move { stopped.await.unwrap_or(()) },
        )
        .await
    });
    (port, stop)
}

/// Sends one `GET /` to `port` over TLS, trusting the authority of `pki`
/// and presenting its client certificate when `present` holds; returns the
/// protocol version and what the listener answered, empty when it refused.
async fn get_over_tls(pki: &Pki, port: u16, present: bool) -> (Option<ProtocolVersion>, String) {
    let mut roots = RootCertStore::empty();
    roots
        .add(CertificateDer::from_pem_slice(pki.authority().as_bytes()).expect("the authority"))
        .expect("a root");
    // The process may hold more than one rustls provider, so the case names its own.
    let builder = ClientConfig::builder_with_provider(Arc::new(
        tokio_rustls::rustls::crypto::aws_lc_rs::default_provider(),
    ))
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
    let tcp = tokio::net::TcpStream::connect(("127.0.0.1", port))
        .await
        .expect("the listener accepts");
    let name = ServerName::try_from("localhost").expect("a server name");
    let Ok(mut tls) = TlsConnector::from(Arc::new(config))
        .connect(name, tcp)
        .await
    else {
        return (None, String::new());
    };
    let version = tls.get_ref().1.protocol_version();
    let mut answer = Vec::new();
    let written = tls
        .write_all(b"GET / HTTP/1.1\r\nhost: localhost\r\nconnection: close\r\n\r\n")
        .await;
    if written.is_ok() {
        // A refused client certificate surfaces as an alert on this read, which ends the answer.
        let _read = tls.read_to_end(&mut answer).await;
    }
    (version, String::from_utf8_lossy(&answer).into_owned())
}

// NOTE: RFC 9881 and draft-ietf-tls-mldsa-06 (IANA TLS SignatureScheme 0x0905); every key is
// ML-DSA-65, so the listener's and the client's CertificateVerify can only be ML-DSA in TLS 1.3.
#[tokio::test(flavor = "multi_thread")]
async fn the_listener_presents_an_ml_dsa_certificate_and_verifies_an_ml_dsa_client() {
    let pki = Pki::generate(Keys::MlDsa65).expect("the ML-DSA material");
    let directory = tempfile::tempdir().expect("a temporary directory");
    let (port, stop) = mutual_listener(&pki, directory.path()).await;
    let (version, answer) = get_over_tls(&pki, port, true).await;
    assert_eq!(Some(ProtocolVersion::TLSv1_3), version);
    assert!(answer.starts_with("HTTP/1.1 200"), "{answer}");
    let (_, refused) = get_over_tls(&pki, port, false).await;
    assert!(
        !refused.starts_with("HTTP/1.1 200"),
        "a client without a certificate is served: {refused}"
    );
    stop.send(()).expect("the listener still runs");
}
