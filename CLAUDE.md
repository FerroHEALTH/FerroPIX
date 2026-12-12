<!-- SPDX-FileCopyrightText: Cadasto B.V. -->
<!-- SPDX-License-Identifier: BUSL-1.1 -->

# CLAUDE.md

**FerroPIX** is the FerroHEALTH family's Master Patient Index over IHE PIX,
PIXm, PDQ, PDQm and PMIR, with the HL7 v2 identity feed and queries (ITI-8,
ITI-9, ITI-21), in pure Rust, and the one product that owns identity and
the IHE profiles; the other products reach it only over
those protocols (`.claude/memory/family-architecture.md`). It holds the patient identity
cross-reference and mints the pseudonymous identifiers the clinical domain
uses, so identifying data stays outside the clinical record. FerroEHR
resolves `ehr_id` through it (PIXm `$ihe-pix` ITI-83 and PDQm ITI-78), and
FerroFED's identity binding points at it.

FerroPIX in prose, `ferropix` in identifiers.

## Scope (owner, 2026-10-20)

- FerroPIX owns and publishes two crates named for the specifications they
  implement: `ihe-iti` (the IHE identity profiles PIXm, PDQm, PMIR, mCSD,
  XCPD and IUA, a feature each, with the server sides added as features) and
  `nl-generic-functions` (the Dutch Generic Functions: BSN and the BSNk
  pseudonyms, NVI localization, Mitz and Nuts). FerroFED pins both by exact
  version. FerroPIX's own server glue lives under `app/` as `ferropix-*` with
  `publish = false`.
- Two version lines, as FerroBRIDGE has: the product version is the
  workspace version and the release tag; each published crate keeps its own
  version line, bumped by the change that alters it
  (`.claude/rules/crates-publishing.md`).
- It serves FHIR and HL7 v2 together, on FerroBRIDGE's v2 parsing
  (`hl7v2-types` and its MLLP codec and parser), never a second parser.
- The ATNA and BALP audit senders live in FerroHEALTH/FerroAUDIT as the crate
  `ihe-atna`; FerroPIX audits the Manager side through it.
  `oauth-server-metadata` is retired; authentication and the SMART scopes
  come from `ferrohealth-smart`, and the policy decision belongs to
  `ferrohealth-authz`, both FerroSMART's, never a local copy.
- **The server and the console (owner, 2026-10-21):** FerroPIX is a
  standalone server with its cross-reference in PostgreSQL, and it ships
  two OCI images, the server (`ghcr.io/ferrohealth/ferropix`) and the
  operator console (`ghcr.io/ferrohealth/ferropix-console`), the fifth
  FerroUI console beside FerroBRIDGE, FerroEHR, FerroFED and FerroTERM.
  Both images are released at SLSA Build Level 3 through reusable release
  workflows, as FerroFED's are. A component FerroUI lacks is filed and
  built in FerroUI, never drawn by hand here. An identifier lookup uses
  `POST`, so a BSN never sits in a URL (#52).

The console, `app/ferropix-console`, is built on `ferrohealth-ui`
(pinned exactly at the version the FerroUI row of `docs/VERSIONS.md`
names), and FerroUI leads its UI: the FerroUI repository holds the
components, the design (`design/`, the only design source, with this
console's pages under `design/consoles/ferropix/`) and the component rules,
and its consumer guide `docs/consoles.md`, read at the tag of the pin, says
how a console uses them. The server draws every page whole as one document,
with FerroUI's small script modules adding behaviour on top and every page
working without them; there is no Leptos and no WebAssembly (FerroUI 0.6,
FerroHEALTH/FerroUI#510). `.claude/rules/console-ui.md` points at them
and keeps only what is particular to this console: its routes, its session
and server boundary, its client of the FerroPIX server, its configuration
and headers, its journeys, its captures and its words.

## The design is recorded in `docs/architecture.md`

Read it first. It is the design of record from the pass of 2026-10-21: the
server's process and configuration, the PostgreSQL store with its history
and its transaction boundaries, the matching in three tiers with the steward
in the middle, the FHIR face (PIXm, PDQm, PMIR) and the HL7 v2 face,
pseudonyms, authorization and audit, the two images and the release, the CI
lanes, and the console: its information architecture, every screen with its
states and screenshots, and the FerroUI component inventory with the gaps
filed on FerroUI. Every decision names its ground or says "no specification
governs this: our own design"; keep that labelling in code and docs.

The build order is the milestones:

- **v0.0.1, the repository setup:** this working discipline, the tracker
  helpers and guards, CI and the release lane, the workspace skeleton, the
  GitHub settings. No code moves.
- **v0.0.2, the move from FerroFED** (FerroHEALTH/FerroFED#367): `ihe-iti`
  without the `atna` and `balp` features, and `nl-generic-functions`, each
  copied with its history and its corpora re-vendored by FerroFED's scripts
  at FerroFED's pins, published from here above FerroFED's versions
  (`ihe-iti` 0.0.39 or later, `nl-generic-functions` 0.0.25 or later).
- **v0.0.3, the server on PostgreSQL with PIXm and PDQm:** the server
  under `app/ferropix-server`, its configuration tree, the cross-reference
  store and its migrations (identifier domains, one Source per domain, the
  source records with their history, persons and links), the deterministic
  match and the scorer, the PIXm Manager (ITI-83 by GET and POST with
  several `targetSystem`, ITI-104, #52), the PDQm Supplier (ITI-78,
  ITI-119), authorization through `ferrohealth-smart`, Manager-side BALP
  auditing through `ihe-atna`, the health family and the request log, the
  server image pinned by digest with the compose quickstart, the SLSA Build
  Level 3 release lanes, and the CI lanes FerroFED has and FerroPIX lacked
  (`docs/architecture.md` §14).
- **v0.0.4, HL7 v2 and the console:** the ITI TF-2 texts vendored, the
  MLLP listener with ITI-8, ITI-9 and ITI-21 on FerroBRIDGE's parser, the
  operator console's screens filled from the operator API (dashboard,
  search, the patient record, domains, the audit trail), its image and
  release lane, and the Helm chart. The console itself, `app/ferropix-console`
  on FerroUI 0.3.6, landed in v0.0.3 with the family rollout
  (FerroHEALTH/FerroUI#161, #119), each page drawing its refused state until
  the server serves it.
- **v0.0.5, PMIR, review and pseudonyms:** the PMIR Registry (ITI-93,
  ITI-94) with the feed sender, the review queue with the compare and
  decide screen, merge and unmerge with their previews, pseudonym minting
  (a UUID per pseudonymisation domain, for FerroEHR's `subject_namespaces`),
  and ITI-10.

## Repo map

- `Cargo.toml`, `rust-toolchain.toml`, `deny.toml`, `clippy.toml`,
  `rustfmt.toml`: the workspace with the family lint set; `.config/nextest.toml`
  the test time limits.
- `crates/ihe-iti`: the IHE identity profiles (PIXm, PDQm, PMIR, mCSD, XCPD,
  each client built from `ferrohealth-smart`'s `OutboundClient`), a feature
  each, with each profile's own audit record on the `ihe-atna` audit trail
  behind `balp` (the FHIR profiles) and `atna` (the ITI-55 message of
  `xcpd`); moved from FerroFED with its history (FerroHEALTH/FerroFED#367). The user an exchange names is
  `ihe_atna::user`.
- `crates/nl-generic-functions`: the Dutch Generic Functions (NVI, Mitz,
  LRZa, Nuts authentication and the shared identifiers), a feature each,
  moved from FerroFED with its history; the Nuts grant holds its
  authorization server to RFC 8414 on `ferrohealth-smart`'s metadata module,
  and Mitz reads its SOAP 1.2 envelope through `ihe-iti`'s `soap` feature
  (ITI TF-2 Appendix V), the one owner of that envelope.
  Its Nuts tests run against the test devices under `tests/it/testkit/`.
- `app/ferropix-server`: the server (#58), its own binary `ferropix`,
  `publish = false`: the subcommands `serve`, `config check`, `healthcheck`
  and `db migrate`, the configuration tree of `docs/architecture.md` §3
  (`src/config/`, one module per section read by `ferrohealth-config`, with
  the `ferrohealth-secret` types, `FERROPIX__` overrides, `--set` and the
  production and development profiles), the console, the request log, the
  span export and `/metrics` of `ferrohealth-telemetry` with the request id
  of `ferrohealth-server`, the routes inside `ferrohealth-server`'s stack
  with its bounded drain, probe and shared subcommands, `[server]` being its
  `ServerSection` (`src/http/`, every stack refusal an `OperationOutcome`
  on the FHIR face and the XCPD gateway and an RFC 9457 problem elsewhere,
  the problem types defined once in `src/problem.rs`),
  the authorization over
  `ferrohealth-smart` with its one permission table and the Source rule
  (`src/auth/`), the FHIR face and the operator API routes behind it
  (`src/fhir/`), the BALP audit trail over `ihe-atna` with its spool for the reads and the audit outbox the writes insert their records into in their own transaction,
  its reservation layer and the record of each transaction
  (`src/audit/`), the readiness indicators over `ferrohealth-health`, the usage report to FerroPULSE over
  `ferrohealth-usage-report` with FerroPIX's status and route groups
  (`src/usage_report.rs`, the schema under
  `tests/fixtures/ferropulse/`), and `quickstart.toml`.
- `app/ferropix-operator-api`: the health and operator documents as serde
  types (#64), which the server writes and the console reads, `publish =
  false`.
- `app/ferropix-console`: the operator console (#119), its own binary
  `ferropix-console`, `publish = false`: every page an axum handler draws
  whole on the server with `ferrohealth-ui` in its FerroPIX brand, FerroUI's
  stylesheet and script modules served from its own router, the OIDC
  sign-in and the server-side session, the `FERROPIX_CONSOLE__`
  configuration with `_file` secrets, the browser security headers and the
  same-origin check of `ferrohealth-server`'s `console`, the client of
  the FerroPIX server (`src/pix.rs`), every page of the design with its
  refused state, and the boundary test (`tests/it/boundary.rs`).
- `tools/ferropix-testkit`: the test support, `publish = false`, taken as a
  path-only dev-dependency (#65): PostgreSQL 19 (18 under `FERROPIX_E2E_POSTGRES=18`) and the stub OpenID
  Provider behind `FERROPIX_E2E` (CI's `e2e` job sets it), each image
  pinned by digest in `docs/VERSIONS.md` and held to its row by the suite;
  the synthetic BSN range with its eleven-proof, the synthetic domains and
  names; the `Patient`, `Parameters` and `Bundle` fixtures of each
  transaction under `fixtures/fhir/`; the guard that refuses a fixture
  holding a value outside the synthetic set; `oidc`, the test OpenID
  Provider the console's suites sign in at; and the console's browser
  journeys behind `FERROPIX_JOURNEYS` (`tests/it/journeys/`, CI's
  `journeys` job), over the Chrome for Testing release `docs/VERSIONS.md`
  pins.
- `tools/forwarders`: the forwarder ratchet's detector, `publish = false`
  (#403): it parses the hand-written Rust with `syn` and lists every
  function whose whole body forwards to one other call, for
  `scripts/checks/forwarders.sh`.
- `docs/architecture.md`: the design of record (the server, the store,
  the matching, the three faces, the images and the release, the console).
- `docs/VERSIONS.md`: the pin matrix, held by `scripts/checks/versions.sh`.
  `docs/specs/` holds the vendored corpora the identity crates read, each
  with a `PROVENANCE.md`, fetched by `scripts/vendor/*.sh` (with the shared
  `scripts/vendor/lib/`) at FerroFED's pins; a text whose licence keeps it
  out of the tree is fetched into the ignored `.vendor-cache/`.
- `scripts/gh/`: the tracker helpers (`fields.sh`, `rel.sh`, `labels.sh`,
  `watch-prs.sh`, `changelog-merge.sh`, and `project.sh`, a stub: there is no
  roadmap board). `scripts/checks/`: the guards (comment style, versions and
  licence headers, `TODO` pointers, the crate version, the changelog, three
  ratchets that fail a rise, pass a fall and only tighten (#392):
  `file-length.sh`, the 1000-line cap with its allow-list,
  `duplication.sh`, jscpd over the hand-written Rust held to
  `duplication.count`, and `forwarders.sh`, the forwarders
  `tools/forwarders` finds held to `forwarders.count` (#403); `ihe-citations.sh`, every IHE
  section the tree cites held to the vendored text, and the documentation
  guards `site-links.sh`, `docs-claims.sh`, `book-guard.sh` and
  `writing-style.sh`, `pin-freshness.sh`, every unwatched pin against
  its newest upstream release, `image-registry.sh`, no image the testkit,
  CI, the kind lane or the quickstart pulls on Docker Hub, each from the
  GHCR mirror `scripts/mirror/images.sh` fills (#1058), and `conformance.sh`, the corpus tests of
  `ihe-iti` over the vendored IG examples held to the pass lists under
  `conformance/`, which render the README's shields.io badges, #162), and
  `fast.sh`, the default local gate: rustfmt, clippy, nextest and the
  doctests over the packages a change reaches, and the fuzz crate when it
  builds on one (#630), and `bash-compat.sh`, every shell program held to
  the bash 3.2 macOS ships (#634).
  `scripts/release/`: the
  milestone check and close and the crates.io publish. Every helper, guard
  and release script has a `--self-test`, and CI runs them all; a vendor
  script is proven by re-running it against its pin.
- `fuzz/`: the cargo-fuzz targets (#79), its own workspace and lockfile on
  the nightly `docs/VERSIONS.md` pins: the ITI-83 query and `Parameters`,
  the ITI-104 feed, the ITI-78 search and the ITI-119 match readers of
  `ihe-iti` and the format parsers they share, each asserting that a
  refusal quotes nothing from the request and that what it read survives a
  writer. `scripts/fuzz/seeds.sh` writes the seeds under `fuzz/seeds/` from
  the vendored PIXm and PDQm examples.
- `website/`: the public site at <https://ferropix.eu/>, the landing page
  (`landing/`) at the root and the mdBook (`book/`) under `/docs/`, with the
  "Plum & Iron" recolour of mdBook's `light` and `navy` themes.
  `scripts/site/`: `assemble.sh` builds the site as Pages serves it (the
  book from a staged copy with the favicon, its version markers rendered
  from the manifests, a hashed CSP per page by `book-csp.sh`), and `toolchain.sh` reads the documentation
  toolchain from `docs/VERSIONS.md`. `.github/workflows/docs.yml` builds it
  on every pull request and deploys it from `main`; the guards that keep
  the book in step with the code run in CI's `conclusion`
  (`.claude/rules/docs-website.md`).
- `assets/brand/`: the mark, the favicon set and the "Plum & Iron" tokens.
- `docker/Dockerfile`: the server image (#75), one stage on distroless
  static pinned by digest, copying the musl binary and the state tree the
  release lane stages under `dist/` (`scripts/release/stage-dist.sh`); it
  compiles nothing. `docker/console/Dockerfile`: the console image (#99),
  the same base, copying the binary staged under `dist/console/`. `compose.yaml`: the quickstart, the published image
  beside PostgreSQL (its role made by `docker/postgres/`) and the
  development issuer whose network namespace the server joins, with file
  secrets and the hardening set, and the console under the `console`
  profile.
- `.github/`: CI with the single required `conclusion` check,
  `pr-guards.yml` (re-runs the changelog, crate-version and book guards in
  the head commit's CI run when their label changes), CodeQL, Scorecard, `sonar.yml` (SonarQube Cloud
  with the coverage of the offline and `FERROPIX_E2E` suites, advisory),
  `pin-freshness.yml` (weekly, files an issue for each pin behind its
  newest upstream release), `ratchet-tighten.yml` (daily, opens one pull
  request that lowers the ratchet counts on `main`, or pushes its branch
  for a maintainer to open when Actions may not), `fuzz.yml` (weekly and on a pull request that
  touches a target's inputs, uploads a crash input, advisory), the weekly published-image
  scan (`image-scan.yml`), `mirror-images.yml` (copies each Docker Hub
  image under `docker/mirror/` to the GHCR mirror by digest, #1058),
  Dependabot, the Docs workflow, the release lane
  (`release.yml` calling the reusable `release-build.yml`,
  `release-image.yml`, `release-console.yml`, `release-crate.yml` and
  `scan-and-tag.yml`, SLSA
  Build Level 3, with the per-release vulnerability record,
  `docs/release.md`) and `publish-crates.yml` through Trusted Publishing,
  the templates.
- `.claude/`: the working discipline (rules, agents, skills, hooks, memory).

## Issue workflow (the loop)

The tracker is GitHub Issues; the open issue list is the worklist
(`.claude/rules/issue-workflow.md`). Type, priority and effort are GitHub's
native issue type and the organisation's `Priority` and `Effort` fields, set
with `scripts/gh/fields.sh`; every issue is filed with `scripts/gh/fields.sh
new`. A Task carries exactly one work-kind label. Read an issue with `gh
issue view <n> --json title,body,comments`, never `--comments`. Milestones
are releases, stepping by 0.0.x. Native sub-issue and dependency edges are
set only with `scripts/gh/rel.sh` (`.claude/rules/issue-relationships.md`).
There is no roadmap board (`.claude/rules/project-board.md`). A PR declares
`Closes #N`, one keyword per issue, and is armed with `gh pr merge <n>
--auto`. New work found en route is filed and fixed before the next unit
starts.

## Model orchestration (workflows and subagents)

**When the session runs on Fable 5 (effort `high`), Fable is the orchestrator,
not the implementer.** Fable plans, coordinates, reviews, and does the taste-
and intelligence-heavy work itself; it fans implementation out to subagents
via the `Agent` tool (`model: 'opus'`, the newest Opus; the
`.claude/agents/*` definitions with `model: opus` pick it up), never a
`Workflow`, whose agents cannot be messaged (owner 2026-11-01). Every
subagent runs on Opus, research and review included; never pass `fable` to
`Agent` (owner 2026-10-30). The main loop does not auto-delegate, so this section is
the standing instruction that it should.

| model     | cost | intelligence | taste |
|-----------|------|--------------|-------|
| fable-5   | 2    | 9            | 9     |
| opus-5    | 4    | 8            | 8     |

Only these two models are used. Sonnet and Haiku are not used in this
project; never pass them to `Agent` or `Workflow`.

- **Orchestrator (Fable 5, high):** owns the issue loop, the design
  decisions, spec-conformance judgement, and the hard bespoke logic (the
  linking and merge rules, the pseudonym model, the transaction semantics).
- **Delegate to Opus 5 subagents:** bulk implementation on a clear spec,
  file-heavy investigation and codebase analysis. Up to 10 implementation
  workers at once across the family (owner cap since 2026-11-03). Prefer one worker with the full spec over splitting a
  coherent task. Tell workers not to spawn their own subagents, to write
  scratch files only under their own scratchpad subfolder, and never to wait
  with a self-matching `pgrep -f`.
- **Reviews:** spec questions go to `spec-researcher`; bounded
  implementation to `implementer`. Both are handed the governing spec
  sections in the prompt.

Discipline is unchanged for subagents: they obey the hard rules below.

## IMPORTANT hard rules

- **Family rules carried in `.claude/memory/` (index `MEMORY.md`).** A removal
  aid (a named refusal of a removed or renamed config key, flag, env variable,
  route or format) lives exactly one release and the next release deletes it
  fully; no legacy support is ever kept (owner hard rule 2026-11-09,
  `no-compat-shims.md`). Build the proper solution even when it breaks an API
  and moves the minor version (owner 2026-11-08, `no-half-solutions.md`). A
  production value map goes only through the terminology server, never an
  embedded copy (owner 2026-11-09, `terminology-via-server.md`). Where the
  EHDS Regulation conflicts with an openEHR or other standard's text, the
  Regulation wins, and EHDS work is never reverted to pass a conformance row
  (owner 2026-11-09, `ehds-above-openehr.md`).
- **The specification text is the oracle**: the IHE ITI Technical Framework
  (Volumes 1 and 2), the IHE PIXm, PDQm and PMIR implementation guides, HL7
  FHIR R4, and the HL7 v2 PIX and PDQ transactions where in scope, as
  vendored under `docs/specs/`. Read the governing section before
  implementing or reviewing, and cite it in every `// NOTE:`; never resolve a
  question from memory or from another implementation. Where none governs a
  decision, say so: "no specification governs this: our own design"
  (`.claude/rules/spec-adherence.md`).
- **No identifying data leaks**: no demographics, identifier, pseudonym
  mapping, token or password in a log line, a `Debug` rendering or an error
  message. No patient data in a fixture, ever.
- **Never send the user's email address to any service**, a `User-Agent`
  header included.
- **Never hand-edit a `// @generated` file**, here or in a dependency
  (`.claude/rules/codegen.md`).
- **Comments follow RFC 505 and RFC 1574 with hard budgets**: line comments
  only, `// TODO(#NNNN):` naming its issue, `// NOTE:` as a citation and one
  sentence (`.claude/rules/comments.md`, enforced by
  `scripts/checks/comment-style.sh`).
- **Prose follows `.claude/rules/writing-style.md`**: no em dashes, no "not
  X but Y", no decorative triads, no filler buzzwords.
- **Branches use conventional types** (`feat/`, `fix/`, `chore/`, `docs/`,
  `refactor/`, `perf/`, `test/`, `ci/`, `build/`, `release/`) as
  `<type>/<kebab-case-slug>`, in a worktree under `.claude/worktrees/`. Every
  commit is signed; `main` takes changes only through pull requests and the
  merge queue. Never force-push `main`.
- **NEVER add AI or Claude attribution** to a commit, PR, issue, comment, or
  code comment: no `Co-Authored-By`, no "Generated with", no emoji footer,
  ever. A `PreToolUse` hook blocks a commit or PR command carrying one.
- **Keep the changelog.** `CHANGELOG.md` follows Keep a Changelog 1.1.0:
  every change with user-visible effect adds one fragment,
  `changelog.d/<issue>-<kebab-slug>.<section>.md`, in the same PR and never
  edits `[Unreleased]`; the release cut assembles the fragments
  (`changelog.d/README.md`, `.claude/rules/changelog.md`,
  `scripts/checks/changelog-guard.sh`).
- **Keep the book current.** A change a user of FerroPIX sees (a published
  crate's behaviour or features, the server, a deployment file) updates the
  matching page under `website/book/src` in the same PR
  (`scripts/checks/book-guard.sh`, the `no-book` label for a change that
  alters nothing the book says). The book says what is built and what is
  planned, links the tracker for the planned, and never types a version
  that moves (`.claude/rules/docs-website.md`).
- **Never weaken, skip, or delete a test** to make a build pass
  (`.claude/rules/testing.md`).
- **Record progress on the tracker and commit before ending a session.**
- **Remove a worktree, and run `cargo clean` in it, once its PR merges.**

## Licence

The project's own code and text are under the **Business Source License 1.1**
(`LICENSE`, `NOTICE`), Licensor Cadasto B.V. (info@cadasto.com), Change
License Apache 2.0 four years after each version, with one exception: the
published crates `ihe-iti` and `nl-generic-functions` are under **MIT OR
Apache-2.0** from 0.42.1 on (owner decision 2026-12-12; versions before it
stay BUSL-1.1 as published). Each of the two crates sets
`license = "MIT OR Apache-2.0"` and packages its own `LICENSE-MIT` and
`LICENSE-APACHE`. Every first-party file carries
`SPDX-FileCopyrightText: Cadasto B.V.` and
`SPDX-License-Identifier: MIT OR Apache-2.0` under the two crate
directories or `SPDX-License-Identifier: BUSL-1.1` everywhere else, held by
`scripts/checks/versions.sh`. A contribution is licensed under the licence
of the tree it lands in, with the relicensing grant to the Licensor
(CONTRIBUTING.md § Licensing of contributions), accepted by opening the
pull request. Vendored
specifications keep their upstream terms, recorded in a `PROVENANCE.md`
beside each tree.

## Working discipline (`.claude/`)

- Rules: `writing-style`, `rust-style`, `reliability`, `comments`, `testing`,
  `spec-adherence`, `vendored-inputs`, `codegen`, `ci-cd`,
  `ai-code-review`, `crates-publishing`, `issue-workflow`, `issue-relationships`,
  `project-board`, `docs-website` (path-scoped to the site), `console-ui`
  (path-scoped to the console, leading with FerroUI).
- Agents: `spec-researcher`, `implementer` (both on Opus 5).
- Skills: `/spec-lookup`, `/next-task`, `/phase-done`, `/phase-status`.
- Hooks: `no_attribution_guard.sh`, `block_dangerous.sh` (with
  `--self-test`), `rust_fmt_clippy.sh`, `docs_style.sh` (the writing-style
  guard over an edited page of the published prose),
  `session_start_issues.sh`.
- Memory: `.claude/memory/MEMORY.md` is the index; every learning is a
  tracked file there.

## Sibling projects

All under FerroHEALTH, read-only prior art from here: read their code, rules
and history freely, and change them only in their own checkout, branch and
pull request under their own `CLAUDE.md`.

- **FerroFED** (`../FerroFED`): the federation gateway, where `ihe-iti` and
  `nl-generic-functions` were built first; it consumes them from here.
- **FerroEHR** (`../FerroEHR`): the openEHR CDR, which resolves `ehr_id`
  through FerroPIX.
- **FerroBRIDGE** (`../FerroBRIDGE`): the openEHR, FHIR and OMOP bridge, home
  of `fhir-types`, `hl7v2-types` and the MLLP codec and parser FerroPIX
  reuses.
- **FerroTERM** (`../FerroTERM`): the FHIR terminology server.
- **FerroSMART** (`../FerroSMART`): the SMART App Launch 2.x authorization
  server, a product again since 2026-11-17, and the shared authentication and
  authorization crates, `ferrohealth-smart` (OAuth 2.0, SMART, the
  authenticated subject) and `ferrohealth-authz` (the policy decision).
- **FerroAUDIT**: the shared audit crates, `ihe-atna` (the whole audit
  trail, ATNA and BALP) and `ehds-logging` (the EHDS access record).
- **FerroUI** (`../FerroUI`): the shared console component library,
  `ferrohealth-ui`, which the operator console draws with, pinned exactly
  and moved in lockstep with the other consoles; a component it lacks is
  filed and built there (`.claude/memory/ferroui-lockstep.md`).

## References

- IHE ITI Technical Framework: <https://profiles.ihe.net/ITI/TF/index.html>
- IHE PIXm: <https://profiles.ihe.net/ITI/PIXm/>
- IHE PDQm: <https://profiles.ihe.net/ITI/PDQm/>
- IHE PMIR: <https://profiles.ihe.net/ITI/PMIR/>
- HL7 FHIR R4: <https://hl7.org/fhir/R4/>
- The tracker: `gh issue list --state open`.
