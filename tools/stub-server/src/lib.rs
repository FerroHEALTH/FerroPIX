// SPDX-FileCopyrightText: Cadasto B.V.
// SPDX-License-Identifier: BUSL-1.1

//! A `wiremock` server that is dropped outside the test's runtime.
//!
//! Dropping a [`wiremock::MockServer`] verifies its mocks through
//! `futures::executor::block_on`, which takes a `tokio` lock. Inside a
//! `tokio` task whose cooperative budget is spent, that lock answers
//! `Pending` and leaves its wake-up to the runtime the drop is blocking, so
//! the thread parks for good
//! (<https://docs.rs/tokio/latest/tokio/task/coop/index.html>). A test that
//! makes many in-process calls before it drops a stub reaches that state.
//! [`MockServer`] drops it on a thread of its own, which has no budget to
//! spend. No specification governs this: our own design.
#![doc(test(attr(deny(warnings))))]
#![expect(
    clippy::disallowed_types,
    reason = "this crate is the one place that holds wiremock's own server"
)]

use std::ops::Deref;

/// A `wiremock` server whose drop runs on a thread outside any runtime.
///
/// It dereferences to the [`wiremock::MockServer`] it holds, so a mock mounts
/// on `&server` as on that one.
#[derive(Debug)]
pub struct MockServer {
    /// The server, until the drop hands it to its own thread.
    inner: Option<wiremock::MockServer>,
}

impl MockServer {
    /// Starts a server on a free loopback port, from `wiremock`'s pool.
    pub async fn start() -> Self {
        Self {
            inner: Some(wiremock::MockServer::start().await),
        }
    }
}

impl Deref for MockServer {
    type Target = wiremock::MockServer;

    #[expect(
        clippy::expect_used,
        reason = "only the drop takes the server, and nothing reads it after"
    )]
    fn deref(&self) -> &wiremock::MockServer {
        self.inner
            .as_ref()
            .expect("the server should be held until the drop")
    }
}

impl Drop for MockServer {
    /// Drops the server on a thread of its own and re-raises a panic its
    /// verification raised, unless this thread is already panicking.
    fn drop(&mut self) {
        let Some(inner) = self.inner.take() else {
            return;
        };
        if let Err(panic) = std::thread::spawn(move || drop(inner)).join()
            && !std::thread::panicking()
        {
            std::panic::resume_unwind(panic);
        }
    }
}

#[cfg(test)]
mod tests {
    use wiremock::matchers::method;
    use wiremock::{Mock, ResponseTemplate};

    use super::MockServer;

    #[tokio::test]
    async fn a_drop_with_no_budget_left_returns() {
        let server = MockServer::start().await;
        while tokio::task::coop::has_budget_remaining() {
            tokio::task::coop::consume_budget().await;
        }
        drop(server);
    }

    // The shape that hung before: a long run of calls that never yield to
    // the runtime, then a drop on the runtime thread.
    #[tokio::test]
    async fn a_drop_after_the_budget_is_spent_returns() {
        for _ in 0..64 {
            let server = MockServer::start().await;
            Mock::given(method("GET"))
                .respond_with(ResponseTemplate::new(200))
                .mount(&server)
                .await;
            drop(server);
        }
    }

    #[tokio::test]
    #[should_panic(expected = "Verifications failed")]
    async fn a_failed_verification_still_fails_the_test() {
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .respond_with(ResponseTemplate::new(200))
            .expect(1)
            .mount(&server)
            .await;
        drop(server);
    }
}
