// SPDX-FileCopyrightText: Cadasto B.V.
// SPDX-License-Identifier: BUSL-1.1

//! The key exchange of the console's client of the FerroPIX server, over
//! the provider the console's boot installs: it offers X25519MLKEM768
//! (RFC 10024) first, then X25519 ahead of P-384, and agrees on X25519MLKEM768
//! with a peer that has it; a peer without it picks the classical group. The
//! peer's certificate is trusted by no root, so each call ends after the key
//! exchange. Every certificate is synthetic.

use std::time::Duration;

use app::config::PixSettings;
use app::pix::{AccessToken, Pix, PixError};
use ferrohealth_secret::secret::Secret;
use ferropix_operator_api::overview::Overview;
use ferropix_testkit::tls::{FAMILY_OFFER, KxPeer};
use rustls::NamedGroup;
use rustls::crypto::aws_lc_rs::kx_group;
use url::Url;

/// The group the console's client agreed on with `peer` in one call.
async fn agreed_by_the_console(peer: &KxPeer) -> Option<NamedGroup> {
    app::console::install_tls_provider();
    let pix = Pix::new(&PixSettings {
        base: Url::parse(&format!("https://{}/", peer.address())).expect("a base"),
        timeout: Duration::from_secs(10),
        admin_scope: String::from("__ferropix.admin"),
    })
    .expect("the client builds");
    let answer = pix
        .read::<Overview>(
            &AccessToken::new(Secret::new("synthetic-token")),
            &["operator", "overview"],
            &[],
        )
        .await;
    assert!(
        matches!(answer, Err(PixError::Unreachable { .. })),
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
    assert_eq!(Ok(FAMILY_OFFER.to_vec()), peer.offered(0));
}

#[tokio::test]
async fn the_console_client_agrees_on_x25519_with_a_classical_only_peer() {
    let peer = KxPeer::start(vec![kx_group::X25519]).expect("the peer starts");
    assert_eq!(Some(NamedGroup::X25519), agreed_by_the_console(&peer).await);
}

// NOTE: rustls 0.23.49 `NamedGroup::rank`; the peer picks the group it ranks highest, P-384
// ahead of X25519, so the boot provider's order shows in what the client offered.
#[tokio::test]
async fn the_console_client_over_the_boot_provider_falls_back_to_a_classical_group() {
    let peer = KxPeer::start(vec![
        kx_group::SECP384R1,
        kx_group::X25519,
        kx_group::SECP256R1,
    ])
    .expect("the peer starts");
    assert_eq!(
        Some(NamedGroup::secp384r1),
        agreed_by_the_console(&peer).await
    );
    assert_eq!(Ok(FAMILY_OFFER.to_vec()), peer.offered(0));
}
