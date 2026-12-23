// SPDX-FileCopyrightText: Cadasto B.V.
// SPDX-License-Identifier: BUSL-1.1

//! The statements the server sends, counted on the wire (#1025).
//!
//! `pg_stat_statements` counts a prepared utility statement only when it is
//! parsed, so a `SET` the server sends again over the extended protocol
//! reaches PostgreSQL and is not counted. The relay sits between the store's
//! connections and PostgreSQL, forwards every byte unchanged, and counts each
//! simple `Query` and each `Execute` a frontend sends, each a round trip,
//! and beside them the statements a `Query` holds after its first (PostgreSQL
//! documentation, Frontend/Backend Protocol, Message Formats). It runs on a thread of its own, so its
//! work is not counted among a request's allocations. No specification
//! governs a request's cost: our own design.

use std::net::SocketAddr;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::watch;

/// The `SSLRequest` code, after which the frontend sends its startup again.
const SSL_REQUEST: u32 = 80_877_103;

/// The `GSSENCRequest` code, after which the frontend sends its startup
/// again.
const GSSENC_REQUEST: u32 = 80_877_104;

/// What a frontend sent through a relay.
#[derive(Debug, Default)]
struct Counts {
    /// The `Query` and `Execute` messages, each a round trip.
    messages: AtomicU64,
    /// The statements a `Query` holds after its first, by the semicolons
    /// between them.
    further: AtomicU64,
}

/// A handle on the count of the statements sent through a relay.
#[derive(Debug, Clone)]
pub(crate) struct Sent(Arc<Counts>);

impl Sent {
    /// The messages that carry statements sent so far, each a round trip.
    pub(crate) fn count(&self) -> u64 {
        self.0.messages.load(Ordering::SeqCst)
    }

    /// The statements sent so far, each one of a message counted.
    pub(crate) fn statements(&self) -> u64 {
        self.count() + self.0.further.load(Ordering::SeqCst)
    }
}

/// The relay and the statements it has seen.
#[derive(Debug)]
pub(crate) struct Wire {
    address: SocketAddr,
    sent: Arc<Counts>,
    // Dropping the sender stops the relay's thread.
    _stop: watch::Sender<()>,
}

impl Wire {
    /// Starts a relay on a free local port to PostgreSQL at `upstream`.
    pub(crate) fn start(upstream: SocketAddr) -> Self {
        let listener =
            std::net::TcpListener::bind("127.0.0.1:0").expect("the relay binds a local port");
        listener
            .set_nonblocking(true)
            .expect("the relay's socket does not block");
        let address = listener.local_addr().expect("the relay has an address");
        let sent = Arc::new(Counts::default());
        let (stop, stopped) = watch::channel(());
        let counter = Arc::clone(&sent);
        std::thread::spawn(move || {
            let runtime = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
                .expect("the relay's runtime builds");
            runtime.block_on(relay(listener, upstream, counter, stopped));
        });
        Self {
            address,
            sent,
            _stop: stop,
        }
    }

    /// The count of the statements sent through the relay.
    pub(crate) fn sent(&self) -> Sent {
        Sent(Arc::clone(&self.sent))
    }

    /// Returns `url` with its host and port the relay's.
    pub(crate) fn url(&self, url: &str) -> String {
        let mut url = url::Url::parse(url).expect("the database URL parses");
        url.set_host(Some(&self.address.ip().to_string()))
            .expect("the URL takes the relay's host");
        url.set_port(Some(self.address.port()))
            .expect("the URL takes the relay's port");
        url.into()
    }
}

/// Accepts connections on `listener` and relays each to `upstream` until
/// `stopped` closes.
async fn relay(
    listener: std::net::TcpListener,
    upstream: SocketAddr,
    sent: Arc<Counts>,
    mut stopped: watch::Receiver<()>,
) {
    let listener = TcpListener::from_std(listener).expect("the relay listens");
    loop {
        tokio::select! {
            accepted = listener.accept() => {
                let Ok((client, _)) = accepted else { continue };
                let sent = Arc::clone(&sent);
                tokio::spawn(async move {
                    let Ok(server) = TcpStream::connect(upstream).await else { return };
                    connection(client, server, sent).await;
                });
            }
            _ = stopped.changed() => return,
        }
    }
}

/// Relays one connection, counting the statements `client` sends.
async fn connection(client: TcpStream, server: TcpStream, sent: Arc<Counts>) {
    let (mut from_client, mut to_client) = client.into_split();
    let (mut from_server, mut to_server) = server.into_split();
    let answers = tokio::spawn(async move {
        let _copied = tokio::io::copy(&mut from_server, &mut to_client).await;
    });
    let mut frames = Frames::default();
    let mut buffer = vec![0_u8; 16 * 1024];
    loop {
        let read = match from_client.read(&mut buffer).await {
            Ok(0) | Err(_) => break,
            Ok(read) => read,
        };
        let bytes = buffer.get(..read).expect("the read fits its buffer");
        let (messages, further) = frames.feed(bytes);
        sent.further.fetch_add(further, Ordering::SeqCst);
        sent.messages.fetch_add(messages, Ordering::SeqCst);
        if to_server.write_all(bytes).await.is_err() {
            break;
        }
    }
    let _shut = to_server.shutdown().await;
    answers.abort();
}

/// The frontend's message stream, split into messages as it arrives.
#[derive(Debug, Default)]
struct Frames {
    /// Whether the startup message has passed, after which every message
    /// opens with its type byte.
    started: bool,
    /// The header read so far.
    header: Vec<u8>,
    /// The body bytes of the current message still to pass.
    skip: usize,
    /// Whether the current message is a simple `Query`.
    query: bool,
}

impl Frames {
    /// Reads `bytes` and returns the `Query` and `Execute` messages that
    /// begin in them, and the semicolons in the bodies of the `Query`
    /// messages.
    fn feed(&mut self, mut bytes: &[u8]) -> (u64, u64) {
        let (mut statements, mut further) = (0, 0);
        while !bytes.is_empty() {
            if self.skip > 0 {
                let passed = self.skip.min(bytes.len());
                self.skip -= passed;
                if self.query {
                    let body = bytes.get(..passed).unwrap_or_default();
                    let marks = body.iter().filter(|byte| **byte == b';').count();
                    further += u64::try_from(marks).expect("a count fits");
                }
                bytes = bytes.get(passed..).unwrap_or_default();
                continue;
            }
            let wanted: usize = if self.started { 5 } else { 8 };
            let taken = wanted.saturating_sub(self.header.len()).min(bytes.len());
            let (head, rest) = bytes.split_at(taken);
            self.header.extend_from_slice(head);
            bytes = rest;
            if self.header.len() < wanted {
                break;
            }
            statements += self.message();
            self.header.clear();
        }
        (statements, further)
    }

    /// Reads the complete header, sets the body to pass, and returns 1 when
    /// the message is a statement.
    fn message(&mut self) -> u64 {
        let word = |at: usize| {
            let bytes: [u8; 4] = self
                .header
                .get(at..at + 4)
                .and_then(|bytes| bytes.try_into().ok())
                .expect("the header holds the word");
            u32::from_be_bytes(bytes)
        };
        let length = |at: usize| usize::try_from(word(at)).expect("a length fits usize");
        if self.started {
            let kind = self.header.first().copied();
            // The length counts itself, not the type byte.
            self.skip = length(1).saturating_sub(4);
            self.query = kind == Some(b'Q');
            u64::from(matches!(kind, Some(b'Q' | b'E')))
        } else {
            let code = word(4);
            // The length counts itself and the code.
            self.skip = length(0).saturating_sub(8);
            self.started = code != SSL_REQUEST && code != GSSENC_REQUEST;
            0
        }
    }
}

#[test]
fn the_relay_counts_each_query_and_execute_across_reads() {
    let mut startup = Vec::new();
    startup.extend_from_slice(&12_u32.to_be_bytes());
    startup.extend_from_slice(&196_608_u32.to_be_bytes());
    startup.extend_from_slice(b"ab\0\0");
    let message = |kind: u8, body: &[u8]| {
        let mut bytes = vec![kind];
        let length = u32::try_from(body.len() + 4).expect("a short body");
        bytes.extend_from_slice(&length.to_be_bytes());
        bytes.extend_from_slice(body);
        bytes
    };
    let mut stream = startup;
    stream.extend(message(b'Q', b"BEGIN; SELECT 1; SELECT 2\0"));
    stream.extend(message(b'P', b"\0SELECT ';'\0\0\0"));
    stream.extend(message(b'B', b"\0\0\0\0\0\0\0\0"));
    stream.extend(message(b'E', b"\0\0\0\0\0"));
    stream.extend(message(b'S', b""));
    stream.extend(message(b'B', b"\0\0\0\0\0\0\0\0"));
    stream.extend(message(b'E', b"\0\0\0\0\0"));
    stream.extend(message(b'S', b""));
    stream.extend(message(b'Q', b"COMMIT\0"));
    for chunk in [1, 3, 7, stream.len()] {
        let mut frames = Frames::default();
        let counted = stream
            .chunks(chunk)
            .fold((0, 0), |(messages, further), bytes| {
                let (more, after) = frames.feed(bytes);
                (messages + more, further + after)
            });
        assert_eq!(counted, (4, 2), "in reads of {chunk} bytes");
    }
}
