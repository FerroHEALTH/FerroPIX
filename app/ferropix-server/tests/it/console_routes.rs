// SPDX-FileCopyrightText: Cadasto B.V.
// SPDX-License-Identifier: BUSL-1.1

//! The routes the console's stub servers may answer, held to the table this
//! server mounts. No specification governs this: our own test design.

use ferropix_server::auth::table::ROUTES;
use ferropix_testkit::served;

#[test]
fn every_route_the_console_may_ask_for_is_a_row_of_the_route_table() {
    for asked in served::routes() {
        assert!(
            ROUTES
                .iter()
                .any(|row| row.method.as_str() == asked.method && row.path == asked.path),
            "the server mounts no {} {}",
            asked.method,
            asked.path
        );
    }
}
