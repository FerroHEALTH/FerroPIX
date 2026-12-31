// SPDX-FileCopyrightText: Cadasto B.V.
// SPDX-License-Identifier: BUSL-1.1

//! The `serve` run path: the store, the outbox senders, the MLLP listener
//! and the HTTP server started from one [`Settings`], and the bounded drain
//! when the process is asked to stop.

use crate::config::settings::Settings;
use crate::feed::erase::journal::{Journal, JournalError};
use crate::feed::erase::standing;
use crate::{
    METER, audit, auth, config, feed, fhir, hl7v2, http, operator, outbox, store, usage_report,
    xcpd,
};
use ferrohealth_health::lifecycle::Lifecycle;
use ferrohealth_health::registry::Registry;
use ferrohealth_server::health::Health;
use ferrohealth_server::section::ServerSection;
use ferrohealth_telemetry::request_log::RequestLog;
use ferrohealth_telemetry::section::TelemetrySection;
use ferrohealth_telemetry::telemetry::Telemetry;
use std::sync::Arc;
use std::time::Instant;
use tokio::net::TcpListener;

/// Why `serve` could not run.
#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum ServeError {
    /// The store could not be started.
    #[error("the store could not be started")]
    Store(#[source] store::StoreError),
    /// The store and the journal of erasures do not hold the same acts.
    #[error("the store is not served")]
    Erasures(#[source] JournalError),
    /// The resource server could not start.
    #[error("the resource server could not start")]
    Auth(#[source] auth::SmartError),
    /// The audit spool or the FHIR Feed could not start.
    #[error("the audit trail could not start")]
    Audit(#[source] audit::OpenError),
    /// The XCPD Responding Gateway's HTTP client could not be built.
    #[error("the XCPD Responding Gateway could not start")]
    Xcpd(#[source] xcpd::GatewayError),
    /// The client that delivers ITI-93 to subscribers could not be built.
    #[error("the ITI-93 sender's HTTP client could not be built")]
    Pmir(#[source] reqwest::Error),
    /// A route-table row has no handler.
    #[error("the routes could not be built")]
    Routes(#[source] fhir::Unserved),
    /// The listener could not be bound.
    #[error("the listener could not be bound")]
    Io(#[source] std::io::Error),
    /// The listener's TLS could not be set up, or serving failed.
    #[error("the listener could not serve")]
    Serve(#[source] ferrohealth_server::serve::ServeError),
}

/// Starts the store, reads the authorization servers, binds the listener
/// `settings` names and serves until the process is asked to stop.
///
/// The store passes the boot gate, applies the pending migrations unless
/// `[db] migrate = false`, checks the sealing key and applies the domain
/// seed before anything else starts; the Sources the guard admits are the
/// domains the store then holds. Once the listener is bound, the usage report
/// logs its boot line and, unless it is off, sends its start report and then
/// one a day in the background, reading the window the request log fills.
///
/// # Errors
/// Returns [`ServeError::Store`] when the store refuses to start,
/// [`ServeError::Erasures`] when it was restored and not erased again, at the start or
/// under the running server,
/// [`ServeError::Auth`] when an authorization server breaks a rule,
/// [`ServeError::Audit`] when the audit spool or its repository cannot
/// start, [`ServeError::Xcpd`] when the XCPD gateway's client cannot be
/// built, [`ServeError::Pmir`] when the ITI-93 sender's cannot,
/// [`ServeError::Io`] when the listener cannot be bound, and
/// [`ServeError::Serve`] when its TLS cannot be set up or serving fails.
pub async fn serve_settings(
    settings: Settings,
    telemetry: Arc<Telemetry>,
) -> Result<(), ServeError> {
    let started = Instant::now();
    let wake = store::outbox::Wake::default();
    let (store, journal) = start_store(&settings, &wake).await?;
    let domains = store::seed::stored(&store)
        .await
        .map_err(ServeError::Store)?;
    let services = services(&settings);
    let backend = backend(&store, &settings);
    let Settings {
        profile,
        server,
        public_base_url,
        auth,
        pixm,
        pdqm,
        pmir,
        hl7v2,
        xcpd,
        outbox: retention,
        operator,
        audit,
        matching,
        usage_report: report_settings,
        telemetry: telemetry_section,
        ..
    } = settings;
    let facts = usage_report::Facts::new(profile, services, domains.len());
    let (smart, reading) = resource_server(auth, &domains).await?;
    let mounts = fhir::Mounts::of(profile, (&pixm, &pdqm), &pmir, &operator);
    let audit = audit_trail(&audit, &public_base_url, &store)?;
    let draining = audit.drain();
    let (listening, lifecycle) = (hl7v2::Listening::default(), Lifecycle::default());
    let health = registry(&store, &audit, &smart, hl7v2.as_ref().map(|_| &listening));
    let at = fhir::Address {
        base: server.base_path.as_str(),
        public_base_url: &public_base_url,
    };
    let guarded = fhir::routes(at, mounts, &smart, &health, &lifecycle, &audit, &backend)
        .map_err(ServeError::Routes)?;
    let (guarded, mut channels) = with_xcpd(guarded, xcpd, &store, &matching, at, &audit, &wake)?;
    channels.pmir = pmir_channel(&pmir)?;
    channels.ends = Some(outbox::Ends {
        audit: audit.clone(),
        registry: public_base_url.clone(),
    });
    channels.hl7v2 = mllp_channel(hl7v2.as_ref(), &audit);
    let window = Arc::new(usage_report::window(server.base_path.as_str()));
    let listener = bind(&server).await?;
    let reporting = usage_report::start(
        &report_settings,
        usage_report::Pix {
            facts,
            health: health.clone(),
            lifecycle: lifecycle.clone(),
        },
        Arc::clone(&window),
        started,
        ci_run(),
    )
    .await;
    let (signal, stopped) = stop_signal(lifecycle.clone(), store.clone(), journal);
    let sender = outbox::start(store.clone(), channels, retention, wake, stopped.clone());
    let mllp = match &hl7v2 {
        Some(settings) => Some(
            start_mllp(
                settings,
                hl7v2::Face::new(
                    &store,
                    &matching,
                    pdqm.deprecated,
                    &public_base_url,
                    &audit,
                    settings,
                )
                .with_usage(Arc::clone(&window)),
                server.shutdown_timeout.get(),
                listening,
                stopped_by(stopped.clone()),
            )
            .await?,
        ),
        None => None,
    };
    let log = request_log(&telemetry_section, &telemetry, window, &backend);
    let health = Health::new(health, lifecycle.clone());
    let watching = Some(feed::waiting::watch::start(&telemetry, store.clone()));
    let app = http::router(&server, health, Some(guarded), log, Some(telemetry));
    let served = serve_http(listener, app, &server, lifecycle, stopped).await;
    let restored = why_stopped(signal).await;
    wound_down(
        mllp,
        sender,
        server.shutdown_timeout.get(),
        [draining, reporting, reading, watching],
    )
    .await;
    store.close().await;
    restored.map_or(served, |why| Err(ServeError::Erasures(why)))
}

/// Starts the resource server `auth` names over `domains`, with the task that
/// reads the authorization servers that did not answer.
///
/// # Errors
/// Returns [`ServeError::Auth`] when an authorization server breaks a rule.
async fn resource_server(
    auth: config::section::auth::AuthSettings,
    domains: &[config::section::domain::DomainSeed],
) -> Result<(Arc<auth::Smart>, Option<tokio::task::JoinHandle<()>>), ServeError> {
    let smart = auth::Smart::discover(auth, domains)
        .await
        .map_err(ServeError::Auth)?;
    let reading = smart.read_late();
    Ok((Arc::new(smart), reading))
}

/// Serves `app` on `listener` as `server` configures it, over TLS when
/// `[server.tls]` is set, until `stopped` is raised, then drains within
/// `server.drain_delay` and `server.shutdown_timeout`.
///
/// # Errors
/// Returns [`ServeError::Serve`] when the TLS files cannot be read or the
/// listener fails.
async fn serve_http(
    listener: TcpListener,
    app: axum::Router,
    server: &ServerSection,
    lifecycle: Lifecycle,
    stopped: tokio::sync::watch::Receiver<bool>,
) -> Result<(), ServeError> {
    ferrohealth_server::serve::run(listener, app, server, lifecycle, stopped_by(stopped))
        .await
        .map(|_drained| ())
        .map_err(ServeError::Serve)
}

/// Returns the request log of the HTTP listener: the query values `section`
/// allows, the duration histogram of `telemetry`, and the usage report's
/// `window` and the request rate of `backend` fed with every finished
/// request.
fn request_log(
    section: &TelemetrySection,
    telemetry: &Telemetry,
    window: Arc<ferrohealth_usage_report::window::Window>,
    backend: &fhir::Backend,
) -> RequestLog {
    RequestLog::new(&section.logged_query_parameters)
        .with_metrics(&telemetry.meter(METER))
        .with_recorder(window)
        .with_recorder(Arc::<http::rate::RequestRate>::clone(
            &backend.configured.rate,
        ))
}

/// Waits for the MLLP listener's drain and the outbox sender's message in
/// flight, then stops the background tasks `tasks`.
async fn wound_down(
    mllp: Option<tokio::task::JoinHandle<()>>,
    sender: tokio::task::JoinHandle<()>,
    drain: std::time::Duration,
    tasks: [Option<tokio::task::JoinHandle<()>>; 4],
) {
    if let Some(mllp) = mllp {
        drained(mllp).await;
    }
    sent(sender, drain).await;
    for task in tasks.into_iter().flatten() {
        task.abort();
    }
}

/// Returns `guarded` with the XCPD Responding Gateway's route when `[xcpd]`
/// is on, and the outbox channels that deliver its answers.
fn with_xcpd(
    guarded: axum::Router,
    settings: Option<config::section::xcpd::XcpdSettings>,
    store: &store::Store,
    matching: &config::section::matching::Matching,
    at: fhir::Address<'_>,
    audit: &audit::Audit,
    wake: &store::outbox::Wake,
) -> Result<(axum::Router, outbox::Channels), ServeError> {
    let Some(settings) = settings else {
        return Ok((guarded, outbox::Channels::default()));
    };
    let gateway = xcpd::Gateway::new(
        store,
        matching,
        settings,
        at.public_base_url,
        audit,
        wake.clone(),
    )
    .map_err(ServeError::Xcpd)?;
    let channels = outbox::Channels {
        xcpd: Some(gateway.channel()),
        pmir: None,
        hl7v2: None,
        ends: None,
    };
    Ok((guarded.merge(xcpd::routes(gateway)), channels))
}

/// Starts the store `settings` name for `serve` and seeds it.
///
/// The pseudonymisation domains are seeded, the store announces changes when
/// `[pmir]` is on, waking `wake`, and the undone merges that still hold their
/// number are completed. Before any of it the store is held against the journal of
/// erasures, which is returned when the site keeps one.
///
/// # Errors
/// Returns [`ServeError::Store`] when the store refuses to start or seed, and
/// [`ServeError::Erasures`] when it may not be served beside its journal.
async fn start_store(
    settings: &Settings,
    wake: &store::outbox::Wake,
) -> Result<(store::Store, Option<Journal>), ServeError> {
    let store = store::Store::start(&settings.db, &settings.domains, store::Job::Serve)
        .await
        .map_err(ServeError::Store)?;
    let journal = settings
        .erasure
        .as_ref()
        .map(Journal::open)
        .transpose()
        .map_err(ServeError::Erasures)?;
    let newest = standing::admitted(&store, journal.as_ref())
        .await
        .map_err(ServeError::Erasures)?;
    if let Some(newest) = newest {
        tracing::info!(
            line = newest.number,
            written = %newest.at,
            "the newest line of the journal of erasures; hold it against the newest erasure of the audit repository"
        );
    } else {
        tracing::info!(
            "the store keeps no journal of erasures, so nobody can tell whether a restore brought an erased patient back"
        );
    }
    store::pseudonym::seed(&store, &settings.pseudonym_domains)
        .await
        .map_err(ServeError::Store)?;
    if settings.pmir.enabled {
        store::subscriber::warn_left_out(&store, None)
            .await
            .map_err(ServeError::Store)?;
    }
    let mut store = announcing(store, settings, wake);
    if let Some(journal) = &journal {
        store = store.with_journal(journal.clone());
    }
    feed::undone::complete(&store)
        .await
        .map_err(ServeError::Store)?;
    Ok((store, journal))
}

/// Returns `store` telling subscribers and HL7 v2 consumers of every change,
/// as `settings` names them, waking `wake`.
pub(crate) fn announcing(
    store: store::Store,
    settings: &Settings,
    wake: &store::outbox::Wake,
) -> store::Store {
    with_consumers(with_feed(store, settings, wake), settings, wake)
}

/// Returns `store` notifying every cross-reference change as an ITI-10
/// message to each consumer it concerns, when `[[hl7v2.consumers]]` names
/// one (ITI TF-2 §3.10.4.1.1).
fn with_consumers(
    store: store::Store,
    settings: &Settings,
    wake: &store::outbox::Wake,
) -> store::Store {
    let Some(hl7v2) = settings.hl7v2.as_ref().filter(|h| !h.consumers.is_empty()) else {
        return store;
    };
    store.with_consumers(store::outbox::Notifying {
        manager: hl7v2.manager.clone(),
        consumers: hl7v2.consumers.clone().into(),
        authorities: config::section::hl7v2::authority::Authorities::new(&hl7v2.namespaces),
        notification: hl7v2.notification,
        wake: wake.clone(),
    })
}

/// The outbox channel of the ITI-10 notifications when `[[hl7v2.consumers]]`
/// names one: the consumers, the `[hl7v2.notification]` retry waits, the
/// listener's frame limit for an acknowledgment, and the audit trail.
fn mllp_channel(
    hl7v2: Option<&config::section::hl7v2::Hl7v2Settings>,
    audit: &audit::Audit,
) -> Option<outbox::MllpChannel> {
    let hl7v2 = hl7v2.filter(|h| !h.consumers.is_empty())?;
    Some(outbox::MllpChannel {
        consumers: hl7v2.consumers.clone().into(),
        authorities: config::section::hl7v2::authority::Authorities::new(&hl7v2.namespaces),
        frame_limit: hl7v2.frame_limit,
        backoff: outbox::Backoff {
            initial: hl7v2.notification.initial_backoff.get(),
            max: hl7v2.notification.max_backoff.get(),
        },
        audit: audit.clone(),
    })
}

/// Returns `store` announcing every change to a person as an ITI-93 message
/// when `[pmir]` is on (PMIR 1.6.0 §2:3.93.4.1.1).
fn with_feed(store: store::Store, settings: &Settings, wake: &store::outbox::Wake) -> store::Store {
    if !settings.pmir.enabled {
        return store;
    }
    let public = &settings.public_base_url;
    let master = public.as_str().trim_end_matches('/').to_owned();
    let registry = url::Url::parse(&format!("{master}/fhir")).unwrap_or_else(|_| public.clone());
    store.with_feed(store::subscription::FeedSettings {
        registry,
        master,
        max_attempts: settings.pmir.max_attempts,
        wake: wake.clone(),
    })
}

/// The outbox channel of the ITI-93 messages to subscribers when `[pmir]`
/// is on: each `[[pmir.feed.consumers]]` client, a client that follows no
/// redirect for an endpoint under no Consumer's prefix, and the
/// `[pmir.feed]` retry waits.
///
/// # Errors
/// Returns [`ServeError::Pmir`] when the client cannot be built.
fn pmir_channel(
    pmir: &config::section::profiles::PmirSettings,
) -> Result<Option<outbox::PmirChannel>, ServeError> {
    if !pmir.enabled {
        return Ok(None);
    }
    Ok(Some(outbox::PmirChannel {
        client: feed_client()?,
        consumers: pmir.consumers.clone().into(),
        backoff: outbox::Backoff {
            initial: pmir.initial_backoff,
            max: pmir.max_backoff,
        },
    }))
}

/// Returns the client of an endpoint under no Consumer's prefix.
///
/// # Errors
/// Returns [`ServeError::Pmir`] when it cannot be built.
fn feed_client() -> Result<reqwest::Client, ServeError> {
    // NOTE: no specification governs this: our own design; a subscriber's redirect would steer the server's posts, as D33 refuses for XCPD.
    reqwest::Client::builder()
        .redirect(reqwest::redirect::Policy::none())
        .timeout(std::time::Duration::from_secs(30))
        .build()
        .map_err(ServeError::Pmir)
}

/// Waits for the outbox sender to finish the message in flight, at most
/// `drain`; a message it never reached stays in the outbox for the next start.
async fn sent(sender: tokio::task::JoinHandle<()>, drain: std::time::Duration) {
    match tokio::time::timeout(drain, sender).await {
        Ok(Ok(())) => {}
        Ok(Err(error)) => tracing::error!(%error, "the outbox sender's task failed"),
        Err(_) => tracing::warn!(
            drain_ms = drain.as_millis(),
            "the outbox sender did not finish within the drain; its message falls due again after its lease"
        ),
    }
}

/// Returns what the FHIR routes and the operator API read from `settings`:
/// the store, the matching settings, the deprecated PDQm search parameters,
/// where each setting came from with the HL7 v2 senders, the listeners'
/// ports and a new HTTP request rate, and whether the `[dev]` table is set.
fn backend(store: &store::Store, settings: &Settings) -> fhir::Backend {
    fhir::Backend {
        store: store.clone(),
        matching: settings.matching.clone(),
        deprecated: settings.pdqm.deprecated,
        configured: operator::Configured {
            provenance: settings.provenance.clone(),
            running: settings.running.clone(),
            senders: settings
                .hl7v2
                .as_ref()
                .map_or_default(|h| h.senders.clone()),
            http_port: settings.server.listen.port(),
            mllp_port: settings.hl7v2.as_ref().map(|h| h.listen.port()),
            rate: Arc::default(),
            started_at: jiff::Timestamp::now(),
        },
        development: settings.dev.is_some(),
    }
}

/// Opens the audit trail `settings` names, keeping the writes' records in
/// the audit outbox of `store`.
fn audit_trail(
    settings: &config::section::audit::AuditSettings,
    public_base_url: &url::Url,
    store: &store::Store,
) -> Result<audit::Audit, ServeError> {
    audit::Audit::open(settings, public_base_url)
        .and_then(|audit| audit.with_store(store))
        .map_err(ServeError::Audit)
}

/// Returns the readiness registry: the database, the audit spool's
/// headroom, the audit outbox's quarantine, the outbox sender's backlog, the
/// recipients that are behind, the authorization servers and, when the HL7 v2
/// face runs, its listener.
fn registry(
    store: &store::Store,
    audit: &audit::Audit,
    smart: &Arc<auth::Smart>,
    listening: Option<&hl7v2::Listening>,
) -> Registry {
    let health = Registry::default()
        .and(Arc::new(store::indicator::Database::new(store.clone())))
        .and(Arc::new(audit::Headroom(audit.clone())))
        .and(Arc::new(audit::Quarantine(audit.clone())))
        .and(Arc::new(outbox::Backlog::new(store.clone())))
        .and(Arc::new(outbox::Behind::new(store.clone())))
        .and(Arc::new(auth::late::AuthorizationServers(Arc::clone(
            smart,
        ))));
    match listening {
        Some(listening) => health.and(Arc::new(listening.clone())),
        None => health,
    }
}

/// Binds the HTTP listener `server` names and logs the serving line.
///
/// # Errors
/// Returns [`ServeError::Io`] when the listener cannot be bound.
async fn bind(server: &ServerSection) -> Result<TcpListener, ServeError> {
    let listener = TcpListener::bind(server.listen)
        .await
        .map_err(ServeError::Io)?;
    tracing::info!(
        listen = %listener.local_addr().map_err(ServeError::Io)?,
        base_path = server.base_path.as_str(),
        version = env!("CARGO_PKG_VERSION"),
        "ferropix serving"
    );
    Ok(listener)
}

/// Returns the services `settings` switch on, as the usage report names
/// them.
fn services(settings: &Settings) -> Vec<usage_report::Service> {
    [
        (settings.hl7v2.is_some(), usage_report::Service::Hl7v2),
        (settings.operator.enabled, usage_report::Service::Operator),
        (settings.pdqm.enabled, usage_report::Service::Pdqm),
        (settings.pixm.enabled, usage_report::Service::Pixm),
        (settings.pmir.enabled, usage_report::Service::Pmir),
    ]
    .into_iter()
    .filter_map(|(on, service)| on.then_some(service))
    .collect()
}

/// Waits in a task of its own for `SIGTERM`, `SIGINT` or a restore of `store` under the
/// running server, which `journal` tells, and returns the task and the flag it raises,
/// which every listener drains on.
///
/// `lifecycle` turns to draining first, so readiness answers `503` while the requests in
/// flight finish. The task ends with why the store may not be served any longer.
fn stop_signal(
    lifecycle: Lifecycle,
    store: store::Store,
    journal: Option<Journal>,
) -> (
    tokio::task::JoinHandle<Option<JournalError>>,
    tokio::sync::watch::Receiver<bool>,
) {
    let (stop, stopped) = tokio::sync::watch::channel(false);
    let restored = async move {
        match journal {
            Some(journal) => standing::watch(store, journal).await,
            None => std::future::pending().await,
        }
    };
    let signal = tokio::spawn(async move {
        let why = tokio::select! {
            () = ferrohealth_server::serve::shutdown_signal() => None,
            why = restored => Some(why),
        };
        lifecycle.drain();
        let _sent = stop.send(true);
        why
    });
    (signal, stopped)
}

/// Ends the task of [`stop_signal`] and returns why the store may not be served, when
/// that is what stopped the server.
async fn why_stopped(
    signal: tokio::task::JoinHandle<Option<JournalError>>,
) -> Option<JournalError> {
    if !signal.is_finished() {
        signal.abort();
    }
    // An aborted task was stopped by no restore.
    signal.await.unwrap_or(None)
}

/// Completes once `stopped` is raised.
async fn stopped_by(mut stopped: tokio::sync::watch::Receiver<bool>) {
    let _changed = stopped.wait_for(|stop| *stop).await;
}

/// Waits for the MLLP listener's task to finish its drain, logging how it
/// ended.
async fn drained(mllp: tokio::task::JoinHandle<()>) {
    if let Err(error) = mllp.await {
        tracing::error!(%error, "the MLLP listener's task failed");
    }
}

/// Binds the MLLP listener `settings` names and serves `face` on it in a
/// task of its own until `shutdown` completes, draining within `drain`.
///
/// # Errors
/// Returns [`ServeError::Io`] when the listener cannot be bound.
async fn start_mllp<F>(
    settings: &config::section::hl7v2::Hl7v2Settings,
    face: hl7v2::Face,
    drain: std::time::Duration,
    listening: hl7v2::Listening,
    shutdown: F,
) -> Result<tokio::task::JoinHandle<()>, ServeError>
where
    F: Future<Output = ()> + Send + 'static,
{
    let socket = TcpListener::bind(settings.listen)
        .await
        .map_err(ServeError::Io)?;
    tracing::info!(
        listen = %socket.local_addr().map_err(ServeError::Io)?,
        "the MLLP listener is accepting"
    );
    Ok(tokio::spawn(hl7v2::serve_until(
        socket,
        Arc::new(face),
        hl7v2::Listener::of(settings, drain),
        listening,
        shutdown,
    )))
}

/// Returns the CI provider the usage report names a test run by, from the
/// provider's own variables.
#[expect(
    clippy::disallowed_methods,
    reason = "a CI provider's variables name the run, and are no configuration of FerroPIX"
)]
fn ci_run() -> Option<&'static str> {
    ferrohealth_usage_report::section::ci_of(|name| std::env::var(name).ok())
}

#[cfg(test)]
mod tests {
    use ferropix_testkit::tls::{FAMILY_OFFER, KxPeer};
    use tokio_rustls::rustls::NamedGroup;
    use tokio_rustls::rustls::crypto::aws_lc_rs::kx_group;

    use super::feed_client;

    /// The ITI-93 channel's client, which the certificate of `peer` does not
    /// satisfy, after one call to `peer`; returns the group it agreed on.
    async fn agreed_by_the_feed_client(peer: &KxPeer) -> Option<NamedGroup> {
        // NOTE: ferrohealth-server `run::Run`; the server's run path installs the family
        // provider as the process default before the feed client is built.
        drop(rustls::crypto::CryptoProvider::install_default(
            std::sync::Arc::unwrap_or_clone(ferrohealth_server::tls::provider()),
        ));
        let client = feed_client().expect("the client builds");
        let answer = client
            .get(format!("https://{}/", peer.address()))
            .send()
            .await;
        assert!(
            answer.is_err(),
            "the peer's certificate is trusted by no root"
        );
        peer.agreed(0).expect("the connection is recorded")
    }

    #[tokio::test]
    async fn the_feed_client_prefers_x25519mlkem768() {
        let peer = KxPeer::start(vec![kx_group::X25519, kx_group::X25519MLKEM768])
            .expect("the peer starts");
        assert_eq!(
            Some(NamedGroup::X25519MLKEM768),
            agreed_by_the_feed_client(&peer).await
        );
        assert_eq!(Ok(FAMILY_OFFER.to_vec()), peer.offered(0));
    }

    #[tokio::test]
    async fn the_feed_client_agrees_on_x25519_with_a_classical_only_peer() {
        let peer = KxPeer::start(vec![kx_group::X25519]).expect("the peer starts");
        assert_eq!(
            Some(NamedGroup::X25519),
            agreed_by_the_feed_client(&peer).await
        );
    }
}
