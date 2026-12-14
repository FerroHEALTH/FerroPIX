// SPDX-FileCopyrightText: Cadasto B.V.
// SPDX-License-Identifier: BUSL-1.1

//! The pages as a browser receives them, written out for a capture.
//!
//! Behind `FERROPIX_CAPTURES`, a directory, every page is drawn signed in
//! as the synthetic steward against a FerroPIX server that does not answer,
//! in the light and the dark theme, and written there with the stylesheet,
//! the theme and the marks beside it, so a headless browser draws each one
//! at 1440 and 390 px to set it beside its mockup in FerroUI's
//! `design/consoles/ferropix/`. Without the variable the test writes
//! nothing. No specification governs the captures: our own design.

use std::error::Error;
use std::path::PathBuf;

use crate::support::{get, get_with, send, steward};

/// The pages captured, each with the name its files take.
const PAGES: [(&str, &str); 16] = [
    ("dashboard", "/"),
    ("queue", "/queue"),
    ("pair", "/queue/0192a1b2-c3d4-7e5f-8a9b-0c1d2e3f4a5b"),
    ("search", "/search"),
    ("search-demographics", "/search/demographics?searched"),
    ("patient", "/patients/0192a1b2-c3d4-7e5f-8a9b-0c1d2e3f4a5b"),
    ("sources", "/sources"),
    ("domains", "/domains"),
    ("pseudonym-domains", "/pseudonym-domains"),
    ("configuration", "/configuration"),
    ("audit", "/audit"),
    ("about", "/about"),
    ("preferences", "/preferences"),
    ("preferences-language", "/preferences/language"),
    ("not-found", "/patients/123456789"),
    ("sign-in", "/sign-in"),
];

/// The files a captured page links, each written beside it under its own
/// path: FerroUI's stylesheet, theme and loader at the pinned release, and
/// the marks.
fn files() -> Vec<String> {
    let assets = ferrohealth_ui::serve::Assets::of(ferrohealth_ui::style::Brand::Pix);
    vec![
        assets.stylesheet(),
        assets.theme(),
        assets.loader(),
        String::from("/favicon.svg"),
        String::from("/ferropix-icon.svg"),
        String::from("/ferropix-icon-dark.svg"),
    ]
}

#[tokio::test]
#[expect(
    clippy::disallowed_methods,
    reason = "a test-run switch is an environment variable of the test runner, which is no configuration"
)]
async fn every_page_is_written_out_for_a_capture_when_asked() -> Result<(), Box<dyn Error>> {
    let Some(folder) = std::env::var_os("FERROPIX_CAPTURES").map(PathBuf::from) else {
        return Ok(());
    };
    std::fs::create_dir_all(&folder)?;
    let (_provider, _state, service, session) = steward("http://127.0.0.1:9/").await?;
    let files = files();
    for file in &files {
        let (_, body) = send(&service, get(file)?).await?;
        let path = folder.join(file.trim_start_matches('/'));
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        std::fs::write(path, body)?;
    }
    for theme in ["light", "dark"] {
        let cookie = format!("{session}; ferropix_console_theme={theme}");
        for (name, route) in PAGES {
            let (_, page) = send(&service, get_with(route, &cookie)?).await?;
            let page = files.iter().fold(page, |page, file| {
                page.replace(
                    &format!("\"{file}\""),
                    &format!("\"{}\"", file.trim_start_matches('/')),
                )
            });
            std::fs::write(folder.join(format!("{name}-{theme}.html")), page)?;
        }
    }
    Ok(())
}
