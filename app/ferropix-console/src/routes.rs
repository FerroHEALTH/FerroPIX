// SPDX-FileCopyrightText: Cadasto B.V.
// SPDX-License-Identifier: BUSL-1.1

//! The console's routes. A path holds no identifier but the person id and
//! the other ids FerroPIX mints, so no request line, span or log line
//! carries a name, a birth date or an identifier value.

use ferrohealth_session::paths::{CALLBACK, LAUNCH, LOGIN, LOGOUT, SESSION};
use ferrohealth_session::routes::{callback, launch, login, logout, watch};
use http::Method;
use laravel::routing::Router;

use crate::http::handlers::{
    audit, auth, commands, console, domains, errors, language, merges, overview, pairs, persons,
    preferences, pseudonyms, questions, queue, search, sources,
};
use crate::http::middleware::signed_in::signed_in;
use crate::sign_in::{ConsolePages, EXPIRED, SIGN_IN, SIGNED_OUT};

/// The `web` routes: the sign-in, the pages behind a live session, and the
/// fallback that answers every other path with the not-found page.
pub fn web(route: &mut Router) {
    route.get(LOGIN, login::<ConsolePages>);
    route.get(LAUNCH, launch::<ConsolePages>);
    route.get(CALLBACK, callback::<ConsolePages>);
    route.post(LOGOUT, logout::<ConsolePages>);
    route.on(&[Method::GET, Method::POST], SESSION, watch::<ConsolePages>);
    route.get(SIGN_IN, auth::sign_in);
    route.get(SIGNED_OUT, auth::ended);
    route.get(EXPIRED, auth::ended);
    route.put("/language", language::update);
    route.middleware(signed_in).group(|route| {
        route.get("/", overview::show);
        route.get("/queue", queue::index);
        route.get("/pairs/{pair}", pairs::show);
        route.post("/pairs/{pair}/decide", pairs::decide);
        route.get("/questions", questions::index);
        route.get("/questions/{question}", questions::show);
        route.post("/questions/{question}/answer", questions::answer);
        route.post("/questions/{question}/undo", questions::undo);
        route.post("/questions/pseudonyms/{question}/answer", questions::place);
        route.get("/merges", merges::index);
        route.post("/merges", merges::filter);
        route.get("/merges/{merge}", merges::show);
        route.get("/persons", persons::index);
        route.post("/persons", persons::filter);
        route.post("/persons/two-numbers", persons::two_numbers);
        route.post("/persons/shared-numbers", persons::shared_numbers);
        route.get("/persons/{person}", persons::show);
        route.post("/persons/{person}/reveal", persons::reveal);
        route.post("/persons/{person}/separate", persons::separate);
        route.post("/persons/{person}/merge/preview", merges::preview);
        route.post("/persons/{person}/merge", merges::merge);
        route.post("/persons/{person}/undo/preview", merges::undo_preview);
        route.post("/persons/{person}/undo", merges::undo);
        route.get("/search", search::show);
        route.post("/search/demographics", search::demographics);
        route.post("/search/identifier", search::identifier);
        route.get("/sources", sources::index);
        route.get("/sources/{source}", sources::show);
        route.get("/domains", domains::index);
        route.post("/domains", domains::store);
        route.get("/domains/new", domains::create);
        route.get("/domains/{domain}", domains::show);
        route.post("/domains/{domain}", domains::update);
        route.get("/domains/{domain}/edit", domains::edit);
        route.get("/pseudonym-domains", pseudonyms::index);
        route.post("/pseudonym-domains", pseudonyms::store);
        route.get("/pseudonym-domains/{domain}", pseudonyms::show);
        route.post("/pseudonym-domains/{domain}", pseudonyms::update);
        route.post("/pseudonyms/resolve", pseudonyms::resolve);
        route.get("/audit", audit::index);
        route.post("/audit", audit::filter);
        route.post("/audit/export", audit::export);
        route.get("/matching", console::matching);
        route.get("/settings", console::settings);
        route.get("/help", console::help);
        route.get("/preferences", preferences::show);
        route.put("/preferences", preferences::update);
        route.post("/commands/persons", commands::persons);
    });
    route.fallback(errors::not_found);
}
