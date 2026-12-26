---
paths:
  - ".github/**"
  - "scripts/**"
---

<!-- SPDX-FileCopyrightText: Cadasto B.V. -->
<!-- SPDX-License-Identifier: BUSL-1.1 -->

# CI/CD and supply-chain discipline

No specification governs this: our own design, grounded in the OWASP GitHub
Actions Security Cheat Sheet, SLSA v1.0, OpenSSF Scorecard, and Sigstore.

## What runs

- `.github/workflows/ci.yml`: the gate on every pull request, merge-group run
  and push to `main`. The workflow tier (zizmor, actionlint, shellcheck, the
  self-test of every helper and guard, the comment-style guard, the pin and
  licence guard `versions.sh`, the file-length guard, the duplication
  ratchet, the `TODO(#N)` guard,
  the released-changelog guard, and on pull requests the changelog guard
  and the crate-version guard, and hadolint
over every Dockerfile; the linters run as the steps of one `lint` job and
the guards as the steps of one `guards` job, each step under `!cancelled()`
so every check reports, because each job waits for a shared runner of its
own, #553) and the Rust
  tier once the workspace has a member (`cargo fmt --all --check`; `cargo
  clippy --workspace --all-targets --locked -- -D warnings` with and without
  `--all-features`; `cargo nextest run --workspace --locked` with and
  without `--all-features`, plus `cargo test --doc`; `cargo doc` with
  `RUSTDOCFLAGS=-D warnings`; `cargo deny check`; the publish dry run of
  every listed crate; `dependency-review-action` on pull requests; the
`quickstart` job, which builds the server for the musl target, builds the
image from the staged tree and runs `docker compose up --wait` to
readiness with the usage report off, and builds the console image from a
placeholder tree). The
  `manifest` job reads the root manifest under the pinned toolchain even
  while the workspace is empty. The `conclusion` job is the single required
  status check on `main`.

## Each lane runs when the change reaches its inputs

The `detect` job asks `scripts/checks/affected.sh` what a change reaches
(#1174), and each Rust lane runs when its inputs are reached and is skipped
at job level otherwise; `conclusion` reads a skipped lane as a pass and a
failed or cancelled one as a failure. The script reads the workspace graph
from `cargo metadata --no-deps`, never a hand list:

- A path under a member's directory reaches that member's code. Code reaches
  the code of its normal and build dependants, transitively, and the tests
  of their dev-dependants.
- Documentation (the book, the docs other than the vendored specifications
  and the pin matrix, the changelog and its fragments, the agent rules, the
  root Markdown) reaches the tests of each member whose Rust source names
  the file or a directory above it, and the conformance or quickstart lane
  when one of that lane's scripts names it.
- A changed row of `docs/VERSIONS.md` reaches the member whose file the row
  names, the file that holds the pin; any other change of the matrix reaches
  everything.
- A script directly under `scripts/checks` that only the lint and guards
  jobs name reaches nothing. `.github`, the root manifest, the lockfile, the
  toolchain, any other script and any path the script does not know reach
  everything, and so do a push to `main` and a dispatch.

The performance gate is decided apart, in the same script (#1311): the
members of the server's release build without their tests, the root manifest,
the lockfile and the toolchain, every file the server's sources or the gate's
own files name, the rows of the pin matrix the gate reads, and the `detect`
and `perf` jobs of `ci.yml`. It passes over a path only where that path's
reader is known, and counts any other as changed. A push to `main` always
measures. `conclusion` accepts a skipped gate only on that decision, and its
summary gives the reason.

| Lane | Runs when |
|---|---|
| rustfmt, clippy, rustdoc | a member's code is reached; clippy runs over the reached members |
| nextest and the doctests | a member's tests are reached, over those members |
| console, with its screens | the console's code or tests are reached |
| e2e | the server's tests are reached, through code or a container test |
| conformance | the server's code is reached, or the conformance script names a changed file |
| quickstart | the server's or the console's code is reached, or a quickstart script names a changed file |
| the feature matrix, the publish dry run | a member under `crates/` is reached |
| the performance gate | something the server is built or measured from changed |
| cargo-deny, fuzz-lockfile | a Cargo manifest or the lockfile changed |
| dependency-review | a Cargo or npm manifest or lockfile changed |

A merge group is measured from its base, so a group of several pull
requests runs the union of what they reach.
- `.github/workflows/pr-guards.yml`: on a label event of a pull request and
  on the completion of its CI run, re-runs each guard whose escape label
  changed after it ran and whose verdict the labels now move (the changelog,
  crate-version and book guards), so `conclusion` reports again in that run.
  It never waits for CI: a run still in flight is left to its own
  completion (#602). It decides nothing a merge depends on by itself.
- `.github/workflows/codeql.yml`: CodeQL over the `actions` language and Rust,
  on a push to `main`, weekly, and on a pull request that changes a Rust
  source, a Cargo file or `.github/`; never on a merge group. `sonar.yml`
  runs on a push to `main` and weekly only (owner decision, 2026-11-25).
- `.github/workflows/scorecard.yml`: OpenSSF Scorecard, published to the
  OpenSSF API and to code scanning.
- `.github/workflows/sonar.yml`: SonarQube Cloud over the Rust workspace,
  with the lcov report of an instrumented run, and over the shell, YAML and
  JSON, on every pull request and push to `main`. Advisory: `conclusion`
  does not need it, and it skips without the `SONAR_TOKEN` secret
  (`ai-code-review.md`).
- `.github/workflows/pin-freshness.yml`: each Monday and on dispatch,
  `scripts/checks/pin-freshness.sh` reads every pin no Dependabot ecosystem
  watches (the CI tool versions in `ci.yml`, the documentation toolchain,
  the corpus pins and the container images of `docs/VERSIONS.md`) against
  its newest upstream release and opens one issue through
  `scripts/gh/fields.sh new` when one is behind. A pull request that changes
  the lane, `ci.yml` or the pin matrix runs it as a dry run that files
  nothing. A new corpus row needs a reader there, or its vendor script in
  `UNWATCHED_SCRIPTS` with the reason, or the self-test fails. Its `family`
  job (`--family`) reads every `ghcr.io/ferrohealth/*` image of another
  product in `docs/VERSIONS.md` against that product's latest release and
  image index digest, and opens or rewrites one issue per image behind.
- The family mirror: every Docker Hub image the testkit, CI, the kind lane
  and the quickstart pull comes from `ghcr.io/ferrohealth/mirror/<Docker
  Hub path>`, which the FerroHEALTH/mirror repository publishes with each
  image's tag and digest kept (#1058). FerroPIX holds no mirror lane: a new
  image or a bump starts as a source there. The packages are public, so
  the pulls need no login. The `image-registry` guard in `ci.yml` refuses
  a Docker Hub image in the testkit, a workflow, a composite action, a
  compose file or the kind manifests, and a mirror reference not pinned by
  tag and digest or not served by GHCR at that tag and digest.
- `.github/workflows/ratchet-tighten.yml`: daily and on dispatch, from
  `main` only, runs the `--update` of the ratchet guards
  (`scripts/checks/duplication.sh` and `file-length.sh`) and opens, or
  moves, one pull request that holds only the lowered ratchet files, its
  commit made through the Git Data REST API so GitHub signs it. A guard
  fails a rise and passes a fall with a note, so a pull request never
  rewrites a shared baseline. A `RATCHET_TIGHTEN_TOKEN` secret (contents and
  pull-requests write) lets its pull request start CI; without it the body
  says to close and reopen it (#392, FerroHEALTH/FerroEHR#4556).
- `.github/workflows/fuzz.yml`: each Thursday and on dispatch for five
  minutes per target, and for one minute on a pull request that touches
  what a target reads (`ihe-iti`, the root manifest, `fuzz/`, the vendored
  PIXm and PDQm examples), cargo-fuzz runs the targets of `fuzz/` on the
  nightly `docs/VERSIONS.md` pins and uploads the input of a crash or a
  timeout as an artifact. Its `inputs` job holds the generated seeds to the
  vendored examples, the trigger paths to the fuzz crate's path
  dependencies and the matrix to its targets. Advisory: `conclusion` does
  not need it. CI's `fuzz-lockfile` job, which `conclusion` does need,
  holds `fuzz/Cargo.lock` in step with the crates it builds.
- `.github/workflows/release.yml`: dormant until a `v*` tag is pushed. It
  validates the tag against the workspace version, takes the notes from the
  matching `CHANGELOG.md` section, creates the release as a draft, and calls
  four reusable workflows, so the signing identity stays out of reach of
  caller steps (SLSA v1.2 Build Level 3): `release-build.yml` builds the
  musl server binary per architecture with `cargo auditable` and attests the
  tarball and its two SBOMs; `release-image.yml` verifies those tarballs
  against `release-build.yml`, pushes `ghcr.io/ferrohealth/ferropix` for
  both platforms by digest and attests the index and both manifests as OCI
  referrers; `release-console.yml` builds and attests the console's musl
  binary, verifies it and pushes and attests
  `ghcr.io/ferrohealth/ferropix-console` the same way; `release-crate.yml`
  packages, attests and attaches each `.crate`. Its `vulnerability-record` job scans the image and the tarballs
  at every severity and refuses the release while a finding lacks an
  OpenVEX judgement (`scripts/checks/vex-coverage.sh`), and `scan-and-tag.yml`
  gates the digest on fixable HIGH and CRITICAL findings before it applies
  the tags. It publishes the release once every asset is attached, and its
  `crates` leg uploads the crates through Trusted Publishing behind the
  `crates-io` environment (`crates-publishing.md`). `docs/release.md` is the
  lane.
- `.github/workflows/image-scan.yml`: each Monday, Trivy over both published
  images at `latest` with every OpenVEX document applied; a finding files or
  comments on one tracking issue, and an image not yet published is skipped.
  Its `plan` job refuses a tag when no milestone is titled exactly as the tag
  or that milestone still holds an open issue or pull request, naming each
  one, and its last job, `milestone`, closes that milestone once every leg,
  crates included, has succeeded; a failed leg leaves it open and the job log
  names the leg. Both call `scripts/release/milestone.sh`.
- `.github/workflows/publish-crates.yml`: the manual crates.io lane, a dry
  run unless `publish` is set, sharing `scripts/release/publish-crates.sh`
  with the release lane.

## The merge queue proves the merged tree

The merge-group run is light (owner, 2026-11-25): the pull request already
ran the full suite on the same change, and queues of about ten entries fell
out at the 60-minute check timeout when every group ran it again. In a merge
group `ci.yml` runs `lint`, `guards`, `manifest`, `fuzz-lockfile`,
`rustfmt`, `cargo-deny`, the crate-version and chart-version guards,
`clippy` and the lint step of the feature matrix, the console with its
screens, and `nextest` in smoke mode, each when the group reaches its
inputs: every reached test target compiled with every feature in the
dev profile, only the unit tests (`--lib --bins`) run, no integration suite
or doctest. The compile stays in the queue: two pull
requests that each passed alone can break a test binary together, and
clippy runs there for the same reason (owner decision 2026-12-09, #1040,
after two pull requests that each passed clippy put a lint failure on
FerroEHR's `main`). The console runs there because a lane that runs only on
the pull request lets its head enter the queue before that lane passes
(FerroHEALTH/FerroEHR#7938). Conformance, e2e, the quickstart, rustdoc,
the publish dry run and the performance gate are skipped at job level, so
they start no runner, the feature matrix skips its test step, and all run on the pull request and on every
push to `main`; cargo-semver-checks runs on the pull request.
`conclusion` keeps its name and reads a skipped lane as a pass, so it judges
the merge group on the light set and the pull request on the full one. No
gate is weakened: only the event a lane runs on changes. A regression two
pull requests cause only together surfaces on the push to `main`, and its
fix is a follow-up pull request. A new lane that compiles, measures or
starts a container or a browser is skipped in the merge group in the change
that adds it, unless a console change needs it to merge: its format, type
check, unit tests and screens run in the queue.

## Workflow security (every workflow, no exceptions)

- **Every `uses:` is pinned to a full commit SHA** with a trailing `# vX.Y.Z`
  comment; Dependabot (`github-actions`) bumps them.
- **`permissions: {}` at workflow level**, with the minimum granted per job.
- **`persist-credentials: false`** on every `actions/checkout`.
- **No `${{ }}` context interpolation inside `run:`:** pass context through
  `env:`.
- **A publishing lane restores no build cache.**

Run `zizmor --min-severity=low .github/`, `actionlint` and `shellcheck
--severity=style` by hand before pushing a workflow or script change. A
finding is fixed, or carries a `# zizmor: ignore[audit]` or `# shellcheck
disable=SCnnnn` with its reason on the line it names; no `.shellcheckrc`
exists.

## Supply chain

- **A release is assembled as a draft and published last.** The fix for a bad
  cut is a new patch version, never a retag: immutable releases freeze a
  published release, and the `release-tags` ruleset stops a tag being moved
  or deleted.
- **Every tag is signed**, on the merge commit on `main`.
- **Always `--locked`**, and `Cargo.lock` is committed.
- **The crates publish through Trusted Publishing** (OIDC, no long-lived
  token), with a dry run on every pull request.

## Never

- Never unpin a `uses:`, widen a job's permissions without cause, interpolate
  context into `run:`, or restore a cache in a publishing lane.
- Never weaken a gate to go green (`testing.md`); fix the cause.
- **Never add AI or Claude attribution** to any commit, PR, or release text.

## Official documentation (durable citations)

- OWASP GitHub Actions Security Cheat Sheet:
  <https://cheatsheetseries.owasp.org/cheatsheets/GitHub_Actions_Security_Cheat_Sheet.html>
- SLSA v1.0: <https://slsa.dev/spec/v1.0/>
- OpenSSF Scorecard: <https://github.com/ossf/scorecard-action>
- Trusted Publishing on crates.io: <https://crates.io/docs/trusted-publishing>
