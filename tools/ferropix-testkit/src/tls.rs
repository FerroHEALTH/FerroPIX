// SPDX-FileCopyrightText: Cadasto B.V.
// SPDX-License-Identifier: BUSL-1.1

//! A TLS 1.3 peer that records the key exchange group each client agrees on.
//!
//! It offers only the groups a suite names. It records the groups each
//! client's `ClientHello` offered and the group the two agreed on (RFC 10024,
//! RFC 8446 §4.2.7). A rustls server from 0.23.49 on picks the group by its
//! own rank, a post-quantum group first, then P-384, then X25519 and P-256,
//! whatever order the client gives, so a suite shows a client's preference
//! by what it offered.
//! [`KxPeer`] listens on a loopback port with a certificate for `localhost`
//! generated when it starts, answers each completed handshake `204`, and
//! records the group after the server's first flight, so a client that then
//! refuses the certificate still shows the group it agreed on.
//!
//! [`Pki`] is a certificate authority with a server and a client certificate
//! it signs, every key ECDSA P-256 or ML-DSA-65 (RFC 9881) as [`Keys`] names,
//! and [`KxPeer::serving`] serves it, requiring the client certificate when
//! asked, so a handshake over ML-DSA material signs and verifies with ML-DSA
//! alone
//! (draft-ietf-tls-mldsa-06, the IANA TLS signature scheme 0x0905). Every key is
//! generated in memory when the case runs and is never committed.

use std::io::{Read as _, Write as _};
use std::net::{SocketAddr, TcpListener, TcpStream};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

use rcgen::{
    BasicConstraints, CertificateParams, CertifiedIssuer, DnType, ExtendedKeyUsagePurpose, IsCa,
    KeyPair, SignatureAlgorithm,
};
use tokio_rustls::rustls::crypto::{CryptoProvider, SupportedKxGroup, aws_lc_rs};
use tokio_rustls::rustls::pki_types::pem::PemObject as _;
use tokio_rustls::rustls::pki_types::{CertificateDer, PrivateKeyDer, PrivatePkcs8KeyDer};
use tokio_rustls::rustls::server::WebPkiClientVerifier;
use tokio_rustls::rustls::server::{Accepted, Acceptor};
use tokio_rustls::rustls::{NamedGroup, RootCertStore, ServerConfig};

/// The groups a client over the family provider (`ferrohealth-server`'s
/// `tls::provider`) offers, in its order: the hybrid X25519MLKEM768 first,
/// then X25519 ahead of P-384.
pub const FAMILY_OFFER: [NamedGroup; 4] = [
    NamedGroup::X25519MLKEM768,
    NamedGroup::X25519,
    NamedGroup::secp256r1,
    NamedGroup::secp384r1,
];

/// How long [`KxPeer::agreed`] waits for a connection to be recorded.
const RECORD_WAIT: Duration = Duration::from_secs(10);

/// Why the peer could not start.
#[derive(Debug, thiserror::Error)]
pub enum PeerError {
    /// The certificate could not be generated.
    #[error("the peer's certificate could not be generated")]
    Certificate(#[from] rcgen::Error),
    /// rustls refused the configuration.
    #[error("rustls refused the peer's configuration")]
    Config(#[from] tokio_rustls::rustls::Error),
    /// The loopback port could not be bound.
    #[error("the peer could not bind a loopback port")]
    Io(#[from] std::io::Error),
    /// A PEM of the material could not be read back.
    #[error("a PEM of the peer's material could not be read back")]
    Pem(#[from] tokio_rustls::rustls::pki_types::pem::Error),
    /// The client certificate verifier could not be built.
    #[error("the peer's client certificate verifier could not be built")]
    Verifier(#[from] tokio_rustls::rustls::server::VerifierBuilderError),
}

/// The algorithm of every key of a [`Pki`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Keys {
    /// ECDSA P-256 with SHA-256.
    EcdsaP256,
    /// ML-DSA-65 (RFC 9881), so a handshake over the material signs and
    /// verifies with ML-DSA alone.
    MlDsa65,
}

impl Keys {
    /// The `rcgen` algorithm of the keys.
    fn algorithm(self) -> &'static SignatureAlgorithm {
        match self {
            Self::EcdsaP256 => &rcgen::PKCS_ECDSA_P256_SHA256,
            Self::MlDsa65 => &rcgen::PKCS_ML_DSA_65,
        }
    }
}

/// A certificate authority, the server certificate it signs for
/// `localhost` and `127.0.0.1`, and the client certificate it signs, as
/// PEM, every key of one algorithm.
pub struct Pki {
    /// The authority's certificate.
    authority: String,
    /// The server certificate and its key.
    server: (String, String),
    /// The client certificate and its key.
    client: (String, String),
}

impl std::fmt::Debug for Pki {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Pki").finish_non_exhaustive()
    }
}

impl Pki {
    /// Generates the authority and the two certificates it signs, every key
    /// of the algorithm `keys` names.
    ///
    /// # Errors
    /// Returns the [`rcgen::Error`] of a certificate that cannot be made.
    pub fn generate(keys: Keys) -> Result<Self, rcgen::Error> {
        let algorithm = keys.algorithm();
        let mut params = CertificateParams::new(Vec::<String>::new())?;
        params.is_ca = IsCa::Ca(BasicConstraints::Unconstrained);
        params
            .distinguished_name
            .push(DnType::CommonName, "Synthetic authority");
        let authority = CertifiedIssuer::self_signed(params, KeyPair::generate_for(algorithm)?)?;
        let leaf = |names: Vec<String>, purpose: ExtendedKeyUsagePurpose, name: &str| {
            let mut params = CertificateParams::new(names)?;
            params.extended_key_usages = vec![purpose];
            params.distinguished_name.push(DnType::CommonName, name);
            let key = KeyPair::generate_for(algorithm)?;
            let certificate = params.signed_by(&key, &authority)?;
            Ok::<_, rcgen::Error>((certificate.pem(), key.serialize_pem()))
        };
        Ok(Self {
            server: leaf(
                vec![String::from("localhost"), String::from("127.0.0.1")],
                ExtendedKeyUsagePurpose::ServerAuth,
                "Synthetic server",
            )?,
            client: leaf(
                Vec::new(),
                ExtendedKeyUsagePurpose::ClientAuth,
                "Synthetic client",
            )?,
            authority: authority.pem(),
        })
    }

    /// The authority's certificate, PEM.
    #[must_use]
    pub fn authority(&self) -> &str {
        &self.authority
    }

    /// The server certificate, PEM.
    #[must_use]
    pub fn server_certificate(&self) -> &str {
        &self.server.0
    }

    /// The server certificate's key, PKCS #8 PEM.
    #[must_use]
    pub fn server_key(&self) -> &str {
        &self.server.1
    }

    /// The client certificate, PEM.
    #[must_use]
    pub fn client_certificate(&self) -> &str {
        &self.client.0
    }

    /// The client certificate's key, PKCS #8 PEM.
    #[must_use]
    pub fn client_key(&self) -> &str {
        &self.client.1
    }

    /// The client certificate followed by its key, the one-file identity
    /// of a `client_identity_file`.
    #[must_use]
    pub fn client_identity(&self) -> String {
        format!("{}{}", self.client.0, self.client.1)
    }
}

/// Whether a [`KxPeer::serving`] peer asks the client for a certificate.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ClientAuth {
    /// No client certificate is asked.
    None,
    /// A client certificate the [`Pki`] authority signed is required.
    Required,
}

/// What a peer recorded of one connection.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Connection {
    /// The groups of the `ClientHello`'s `supported_groups` extension, in the
    /// client's order of preference, empty when no `ClientHello` was read.
    pub offered: Vec<NamedGroup>,
    /// The key exchange group agreed on, `None` when there was none.
    pub group: Option<NamedGroup>,
    /// Whether the handshake completed and the request was answered `204`.
    pub answered: bool,
}

/// A TLS 1.3 peer on a loopback port that offers only the groups it was
/// started with.
#[derive(Debug)]
pub struct KxPeer {
    address: SocketAddr,
    certificate: String,
    seen: Arc<Mutex<Vec<Connection>>>,
}

impl KxPeer {
    /// Starts a peer that offers `groups`, in that order of preference.
    ///
    /// # Errors
    /// Returns [`PeerError`] when the certificate, the configuration or the
    /// port cannot be made.
    pub fn start(groups: Vec<&'static dyn SupportedKxGroup>) -> Result<Self, PeerError> {
        let key = KeyPair::generate()?;
        let certificate =
            CertificateParams::new(vec![String::from("localhost")])?.self_signed(&key)?;
        let provider = CryptoProvider {
            kx_groups: groups,
            ..aws_lc_rs::default_provider()
        };
        let config = ServerConfig::builder_with_provider(Arc::new(provider))
            .with_protocol_versions(&[&tokio_rustls::rustls::version::TLS13])?
            .with_no_client_auth()
            .with_single_cert(
                vec![CertificateDer::from(certificate.der().to_vec())],
                PrivateKeyDer::Pkcs8(PrivatePkcs8KeyDer::from(key.serialize_der())),
            )?;
        Self::listen(config, certificate.pem())
    }

    /// Starts a peer that offers `groups` and presents the server
    /// certificate of `pki`, asking a client certificate its authority
    /// signed as `client_auth` says.
    ///
    /// # Errors
    /// Returns [`PeerError`] when the material, the configuration or the
    /// port cannot be used.
    pub fn serving(
        pki: &Pki,
        groups: Vec<&'static dyn SupportedKxGroup>,
        client_auth: ClientAuth,
    ) -> Result<Self, PeerError> {
        let provider = Arc::new(CryptoProvider {
            kx_groups: groups,
            ..aws_lc_rs::default_provider()
        });
        let builder = ServerConfig::builder_with_provider(Arc::clone(&provider))
            .with_protocol_versions(&[&tokio_rustls::rustls::version::TLS13])?;
        let builder = match client_auth {
            ClientAuth::None => builder.with_no_client_auth(),
            ClientAuth::Required => {
                let mut roots = RootCertStore::empty();
                roots.add(CertificateDer::from_pem_slice(pki.authority().as_bytes())?)?;
                builder.with_client_cert_verifier(
                    WebPkiClientVerifier::builder_with_provider(Arc::new(roots), provider)
                        .build()?,
                )
            }
        };
        let config = builder.with_single_cert(
            vec![CertificateDer::from_pem_slice(
                pki.server_certificate().as_bytes(),
            )?],
            PrivateKeyDer::from_pem_slice(pki.server_key().as_bytes())?,
        )?;
        Self::listen(config, pki.authority().to_owned())
    }

    /// Serves `config` on a loopback port, recording each connection's
    /// group; `certificate` is the PEM a client trusts.
    fn listen(config: ServerConfig, certificate: String) -> Result<Self, PeerError> {
        let config = Arc::new(config);
        let listener = TcpListener::bind("127.0.0.1:0")?;
        let address = listener.local_addr()?;
        let seen = Arc::new(Mutex::new(Vec::new()));
        let record = Arc::clone(&seen);
        std::thread::spawn(move || {
            for stream in listener.incoming() {
                let Ok(stream) = stream else { continue };
                let connection = serve(Arc::clone(&config), stream);
                record
                    .lock()
                    .unwrap_or_else(PoisonError::into_inner)
                    .push(connection);
            }
        });
        Ok(Self {
            address,
            certificate,
            seen,
        })
    }

    /// The peer's address.
    #[must_use]
    pub const fn address(&self) -> SocketAddr {
        self.address
    }

    /// The certificate a client trusts, PEM: the peer's own for
    /// [`KxPeer::start`], the authority of its [`Pki`] for
    /// [`KxPeer::serving`].
    #[must_use]
    pub fn certificate(&self) -> &str {
        &self.certificate
    }

    /// The group of the `index`th connection, `None` when it agreed on
    /// none, waiting until that connection is recorded.
    ///
    /// # Errors
    /// Returns the number of connections recorded when the `index`th was not
    /// recorded in time.
    pub fn agreed(&self, index: usize) -> Result<Option<NamedGroup>, usize> {
        self.connection(index).map(|connection| connection.group)
    }

    /// The groups the `index`th connection's `ClientHello` offered, in the
    /// client's order of preference, waiting until that connection is
    /// recorded.
    ///
    /// # Errors
    /// Returns the number of connections recorded when the `index`th was not
    /// recorded in time.
    pub fn offered(&self, index: usize) -> Result<Vec<NamedGroup>, usize> {
        self.connection(index).map(|connection| connection.offered)
    }

    /// What the peer recorded of the `index`th connection, waiting until it
    /// is recorded.
    ///
    /// # Errors
    /// Returns the number of connections recorded when the `index`th was not
    /// recorded in time.
    pub fn connection(&self, index: usize) -> Result<Connection, usize> {
        let deadline = Instant::now() + RECORD_WAIT;
        loop {
            let seen = self
                .seen
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .clone();
            if let Some(connection) = seen.get(index) {
                return Ok(connection.clone());
            }
            if Instant::now() >= deadline {
                return Err(seen.len());
            }
            std::thread::sleep(Duration::from_millis(20));
        }
    }
}

/// Drives one connection and returns what it recorded; a client that
/// refuses the certificate after the key exchange still yields its group.
fn serve(config: Arc<ServerConfig>, mut stream: TcpStream) -> Connection {
    let mut seen = Connection {
        offered: Vec::new(),
        group: None,
        answered: false,
    };
    let timeout = Some(RECORD_WAIT);
    if stream.set_read_timeout(timeout).is_err() || stream.set_write_timeout(timeout).is_err() {
        return seen;
    }
    let Some(accepted) = client_hello(&mut stream) else {
        return seen;
    };
    seen.offered = accepted
        .client_hello()
        .named_groups()
        .map_or_default(<[_]>::to_vec);
    let mut connection = match accepted.into_connection(config) {
        Ok(connection) => connection,
        Err((_error, mut alert)) => {
            let _sent = alert.write_all(&mut stream);
            return seen;
        }
    };
    let mut handshake = Ok((0, 0));
    while connection.is_handshaking() && handshake.is_ok() {
        handshake = connection.complete_io(&mut stream);
    }
    seen.group = connection
        .negotiated_key_exchange_group()
        .map(SupportedKxGroup::name);
    if handshake.is_ok() {
        let mut tls = tokio_rustls::rustls::Stream::new(&mut connection, &mut stream);
        let mut request = [0_u8; 4096];
        if tls.read(&mut request).is_ok() {
            let answered = tls
                .write_all(b"HTTP/1.1 204 No Content\r\nconnection: close\r\n\r\n")
                .and_then(|()| tls.flush());
            if answered.is_ok() {
                seen.answered = true;
                tls.conn.send_close_notify();
                let _closed = tls.conn.complete_io(tls.sock);
            }
        }
    }
    seen
}

/// Reads the connection's `ClientHello`, `None` when the stream ends or
/// carries no valid one before it does.
fn client_hello(stream: &mut TcpStream) -> Option<Accepted> {
    let mut acceptor = Acceptor::default();
    loop {
        match acceptor.read_tls(stream) {
            Ok(0) | Err(_) => return None,
            Ok(_) => {}
        }
        match acceptor.accept() {
            Ok(Some(accepted)) => return Some(accepted),
            Ok(None) => {}
            Err((_error, mut alert)) => {
                let _sent = alert.write_all(stream);
                return None;
            }
        }
    }
}
