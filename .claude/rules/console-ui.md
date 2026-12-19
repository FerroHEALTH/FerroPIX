---
paths: ["app/ferropix-console/**"]
---

<!-- SPDX-FileCopyrightText: Cadasto B.V. -->
<!-- SPDX-License-Identifier: BUSL-1.1 -->

# Console rules (`app/ferropix-console`)

The console is a Laravel for Rust app (`laravel-rust`, the app's library is
named `app`) whose pages are React components that Inertia hands their
props, drawn with `@ferrohealth/ui`, the family's React library on shadcn
(FerroHEALTH/FerroUI). `docs/architecture.md` section 12 is the design; the
pins are in the console's stack table of `docs/VERSIONS.md`. No
specification governs the rendering stack: the owner's decision of
2026-12-18 for every FerroHEALTH console.

The framework, the family's choices and their traps are the playbook,
`.claude/rules/console-laravel.md`; the components are FerroUI's
`docs/api.md`. Both come with FerroUI's agent kit, beside the Laravel for
Rust skills and the `ui-implementer` and `ui-reviewer` agents
(`AGENTS.md`). This file keeps what is particular to FerroPIX.

## 1. The library leads the UI

- **The shell, the common pages and every generic block are
  `@ferrohealth/ui`'s**: `AppShell` (sidebar, top bar, ⌘K, the `?`
  legend, the account menu), the sign-in, signed-out and expired pages,
  Forbidden, Not found and Unavailable, Preferences, Help, the audit
  trail, the settings sections, `DataTable`, `PageHeader`, `ConfirmDialog`,
  `MaskedIdentifier` and the rest of FerroUI's `docs/api.md`. The console
  writes its own pages and the parts only FerroPIX has (the pair compare,
  the match explanation), composed from the library's primitives.
- **A gap is an issue on FerroHEALTH/FerroUI**, named on the FerroPIX issue
  that waits on it: never a local copy, a wrapper, a stylesheet override or
  a second component. Until the release lands, the page uses what exists.
- **`@ferrohealth/ui` is pinned exactly** at the version of
  `docs/VERSIONS.md`, as every console dependency is (playbook section 2;
  `.claude/hooks/console_pins_guard.sh --all` holds it in CI).

## 2. The shape

- **A route is a controller that renders an Inertia page**
  (`src/routes.rs`, `src/http/handlers/`): it reads what the page needs
  from the FerroPIX server through `crate::pix` with the steward's own
  token, then renders the page component under `resources/js/pages/` with
  typed props. The props are view models of `crate::views` or the operator
  API's own types, never a `serde_json::Value`.
- **Every word is a message** of `resources/js/lang/<locale>.ts`, English
  and Dutch, typed by the English catalog and read through
  `useConsoleMessages()`; the library's own words come from its
  `I18nProvider`. The locale is a session value set by `PUT /language`.
- **Pages render in the browser.** There is no server-side rendering and no
  Node runtime in the image: the release ships the Vite bundle under
  `public/build/` and the root view `resources/views/app.html` beside the
  binary (`docker/console/Dockerfile`).
- **A form is an Inertia form** that posts to the console and is answered
  with a `303` back to its page, the outcome as a flash notice and a
  refusal as validation errors. A destructive act goes through
  `ConfirmDialog`; merge and unmerge are sheets on the patient page.

## 3. Privacy guarantees, each held by a test

- **No token in any answer**: the access token, the refresh token, a code
  and a verifier stay in the server-side session (`ferrohealth-session`).
  `tests/it/privacy.rs` walks every answer of a sign-in.
- **`Cache-Control: no-store` and `Referrer-Policy: no-referrer` on every
  answer**, the global `privacy_headers` middleware (RFC 9111 §5.2.2.5),
  and Inertia history encryption on every page, cleared on the sign-in
  pages.
- **No identifier in an address.** A search, a reveal and a lookup post
  their values; only the person id FerroPIX mints and filter values that
  identify no one (a state, a grade, a page) go in a path or a query string
  (`docs/architecture.md` §12.1). An identifier is a domain and a value,
  never a BSN by default, and every synthetic example fails its scheme's
  check.
- **A reveal is a JSON fetch held only in React state**: the plain value
  never enters an Inertia prop, the history state or an address, and the
  library's `MaskedIdentifier` hides it after its countdown.
- **No clinical value or identifier in a log line**: a refusal from the
  server is logged by its status and kind only.
- **A nonce-based Content-Security-Policy** (`strict-dynamic`), report-only
  in debug.

## 4. The server boundary

- **The console is a client of the FerroPIX server's operator API and
  nothing else.** `crate::pix` is the one place it calls the server. A page
  that needs what the server does not serve gets an operator API issue on
  the server first.
- **A page never draws data the server did not send.** A refusal is the
  library's Forbidden or Unavailable page, or the block's inline error
  state, with the request id.

## 5. Tests and screens

- **Rust:** `cargo nextest run -p ferropix-console` drives the app
  in-process (`laravel::testing`) against the testkit's OpenID Provider and
  a `wiremock` FerroPIX server: sign-in, the guards, the privacy
  guarantees and each page's props, refusals included.
- **Browser:** the CI job `console` runs `npm run check`, the type check,
  the build and `npm audit`, then Playwright (`tests/e2e/`) against
  `cargo run --example screens`, which serves invented data. Each page is
  captured on desktop and phone and checked with axe at WCAG 2.2 AA; the
  `console-screens` artifact holds the captures.
- **Every page is checked on its CI screenshots against the approved
  canvas** before its pull request merges, and improved where it differs.
- Locally: `npm ci`, `npm run check`, `npm run types:check` and
  `npm run build` in `app/ferropix-console`. The browser run is CI's.
