<!-- SPDX-FileCopyrightText: Cadasto B.V. -->
<!-- SPDX-License-Identifier: BUSL-1.1 -->

# ferropix-console

The operator console. The console discipline is `.claude/rules/console-ui.md`,
which loads for every file here and leads with FerroUI; this file is what is
particular to the app.

- **`main.rs` never grows.** It runs `healthcheck`, `config check` or
  `console::boot`; the tests drive `console::configure` through
  `testing::configure`, `Config::from_sources` and `Pix`.
- **`crate::pix` owns every call to the FerroPIX server**, and a page draws
  only what a call brought back; a refusal goes through
  `http::handlers::refused`.
- **Every configuration default lives inline in its struct's `Default`
  impl**, with container-level `#[serde(default, deny_unknown_fields)]`. A
  refusal names the key, never the value.
- **A page is a route in `routes.rs`, a handler under `src/http/handlers/`
  and a component under `resources/js/pages/`**, with its words in every
  catalog of `resources/js/lang/`, its Rust tests in `tests/it/` and its
  screen in `tests/e2e/screens.spec.ts`, served by `examples/screens.rs`.
- **No identifier in a route**: a route parameter is the person id FerroPIX
  mints or a short name, checked before the server is asked.
