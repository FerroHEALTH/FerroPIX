#!/usr/bin/env bash
# SPDX-FileCopyrightText: Cadasto B.V.
# SPDX-License-Identifier: BUSL-1.1
# Every CI tool, corpus and test image pin no ecosystem watches, compared
# with its newest upstream release (no specification governs this: our own
# design, after FerroFED's lane of the same name). Dependabot's
# `github-actions` and `cargo` ecosystems read `uses:` references and the
# manifests; they do not read a version handed to an installer as an input,
# an image named in a `run:` block, a corpus a vendor script fetches, or an
# image the testkit starts from a Rust constant. scripts/checks/versions.sh
# catches drift between two files we control and cannot tell you that
# upstream published a newer release, which is what this reads.
#
#   scripts/checks/pin-freshness.sh
#
# The lint and install pins of .github/workflows/ci.yml (zizmor, shellcheck,
# the actionlint and hadolint images), the documentation toolchain, the
# fuzz lane's cargo-fuzz and the
# release lanes' Trivy, cargo-auditable, cargo-cyclonedx and syft of
# docs/VERSIONS.md are read against the upstream project's newest GitHub
# release (a release tagged under a prefix against the newest release of
# that prefix), and the Chrome
# for Testing release of the browser journeys against the newest Stable one
# its JSON endpoints list. The fuzz lane's nightly toolchain is read against
# the date of the newest nightly the Rust project publishes, and is stale
# once that is more than one six-week release cycle newer than the pin. A
# corpus of docs/VERSIONS.md pinned by commit on a repository with
# no releases is read against the newest commit of the branch it follows, a
# corpus pinned by a release tag against the newest tag of that shape, a FHIR
# package or implementation guide pinned by version against the versions its
# entry on the FHIR package registry lists, a document at an unversioned URL
# against the sha256 of the bytes served there now, an RFC against the RFC
# Editor's record of what obsoletes it, and a dated W3C publication against
# the newest version the W3C API lists, within the lag in days its record
# names (DID Resolution 1.0, a draft W3C republishes almost daily). Every corpus row of docs/VERSIONS.md
# has a reader, or its vendor script is listed in UNWATCHED_SCRIPTS with the
# reason none is needed. Each row of the container image table of
# docs/VERSIONS.md, which the testkit holds its `PinnedImage` constants to,
# and each image row of the release, is read against the newest stable tag
# of its shape in the registry that serves it; an image pinned under a tag
# that names no version (distroless `nonroot`) is read against the digest
# that tag resolves to now. Needs an authenticated `gh`, awk, curl, find, jq,
# sed and shasum.
#
#   scripts/checks/pin-freshness.sh --family
#
# Reads every `ghcr.io/ferrohealth/*` image another FerroHEALTH product
# publishes, pinned by tag and digest in docs/VERSIONS.md, against the
# product's latest stable GitHub release and the digest of the image index
# GHCR serves for it, so a pin never falls behind a product release unseen.
# A release whose image is not published yet is reported PENDING.
#
#   scripts/checks/pin-freshness.sh --self-test
#
# Runs the tag and version comparisons and the readers over fixtures, and
# checks that every corpus row of docs/VERSIONS.md has a reader or a
# recorded reason and that every CI tool pin is found, offline.
#
# Exit 0 when every pin is current, 1 when at least one is behind (each such
# line starts with STALE), 2 when a release could not be read, so a network
# failure never reads as a fresh pin.
set -euo pipefail
cd "$(dirname "$0")/../.."

readonly MATRIX=docs/VERSIONS.md

# The workflow whose `run:` blocks and installer inputs name the CI tool pins.
readonly CI=.github/workflows/ci.yml
readonly REGISTRY_UA=ferropix-pin-check
# The --proto and --proto-redir value that holds every remote call to HTTPS.
readonly HTTPS_ONLY='=https'
# One "tool<TAB>upstream repository" record per line: a CI tool ci.yml pins
# by version, read against the newest GitHub release of its project.
readonly CI_TOOLS="\
zizmor	zizmorcore/zizmor
shellcheck	koalaman/shellcheck
actionlint	rhysd/actionlint
hadolint	hadolint/hadolint"
# The most pages of one tag list the read follows before it gives up.
readonly MAX_TAG_PAGES=200
# The GHCR mirror of the Docker Hub images (#1058).
readonly MIRROR_PREFIX=ghcr.io/ferrohealth/ferropix-mirror/

# The fuzz lane's nightly: its row of docs/VERSIONS.md, the manifest of the
# newest nightly, and the age past which a dated nightly is stale, one Rust
# release cycle of six weeks (The Rust Programming Language, appendix G,
# "How Rust is Made and Nightly Rust").
readonly NIGHTLY_ROW="Nightly toolchain (fuzz lane)"
readonly NIGHTLY_MANIFEST=https://static.rust-lang.org/dist/channel-rust-nightly.toml
readonly NIGHTLY_MAX_DAYS=42

# day_number YYYY-MM-DD: the date as a count of days, so two dates subtract
# to the days between them; nothing for text that is no date. The count is
# that of days_from_civil (https://howardhinnant.github.io/date_algorithms.html).
day_number() {
  local date="$1"
  awk -v date="$date" '
    BEGIN {
      if (date !~ /^[0-9][0-9][0-9][0-9]-[0-9][0-9]-[0-9][0-9]$/) exit
      split(date, part, "-"); y = part[1] + 0; m = part[2] + 0; d = part[3] + 0
      if (m < 1 || m > 12 || d < 1 || d > 31) exit
      if (m <= 2) y -= 1
      era = int(y / 400); yoe = y - era * 400
      doy = int((153 * (m > 2 ? m - 3 : m + 9) + 2) / 5) + d - 1
      doe = yoe * 365 + int(yoe / 4) - int(yoe / 100) + doy
      print era * 146097 + doe
    }'
}

# manifest_date: the `date` of the nightly channel manifest read on stdin.
manifest_date() {
  sed -nE 's/^date = "([0-9]{4}-[0-9]{2}-[0-9]{2})"$/\1/p' | head -n 1
}

# One "matrix label<TAB>upstream repository<TAB>branch" record per line: a
# corpus pinned by commit on a repository that publishes no releases, read
# against the newest commit of the branch the pin follows.
readonly WATCHED_COMMITS="\
Nuts specifications	nuts-foundation/nuts-specification	master
did:web Method Specification	w3c-ccg/did-method-web	main
DIF Presentation Exchange 2.0.0	decentralized-identity/presentation-exchange	main
DIF Claim Format Registry	decentralized-identity/claim-format-registry	main"

# One "matrix label<TAB>upstream repository<TAB>tag prefix<TAB>hold" record
# per line: a corpus pinned by a release tag, read against the newest tag of
# the same shape, the prefix (`-` for none) and a dotted version. The IHE IUA
# supplement and the Dutch Generic Functions IG tag each release and publish
# no GitHub release. A held corpus is pinned at the release another pin binds
# (the hold says which), so a newer release of it is printed and is not a
# stale pin.
readonly WATCHED_TAGS="\
IHE IUA supplement	IHE/ITI.IUA	-	-
Netherlands Generic Functions IG source	nuts-foundation/nl-generic-functions-ig	v	-
mermaid	mermaid-js/mermaid	mermaid@	the book serves the bundle mdbook-mermaid 0.17.1 ships, as every FerroHEALTH book does"

# One "matrix label<TAB>package<TAB>hold" record per line: a FHIR package, or
# the pages of the implementation guide it publishes, pinned by version and
# read against the versions its entry on the FHIR package registry lists. A
# held package is pinned at the version another pinned package depends on
# (the hold says which), so a newer release of it is printed and is not a
# stale pin by itself: the dependent's release moves it.
readonly FHIR_REGISTRY=https://packages.fhir.org
readonly WATCHED_PACKAGES="\
IHE PIXm FHIR package	ihe.iti.pixm	-
IHE PDQm FHIR package	ihe.iti.pdqm	-
IHE mCSD FHIR package	ihe.iti.mcsd	-
IHE PMIR FHIR package	ihe.iti.pmir	-
IHE BALP FHIR package	ihe.iti.balp	-
IHE PIXm narrative pages	ihe.iti.pixm	-
IHE PDQm narrative pages	ihe.iti.pdqm	-
IHE PMIR narrative pages	ihe.iti.pmir	-
IHE mCSD narrative pages	ihe.iti.mcsd	-
IHE BALP narrative pages	ihe.iti.balp	-"

# One "matrix label<TAB>URL" record per line: a document IHE publishes at a
# URL that names no revision, pinned by the sha256 of its bytes. Bytes that
# differ from the pin mean a new revision or an edit of the pinned one.
readonly WATCHED_DOCUMENTS="\
IHE ITI-20 Record Audit Event	https://profiles.ihe.net/ITI/TF/Volume2/ITI-20.html
IHE RESTful ATNA supplement	https://www.ihe.net/uploadedFiles/Documents/ITI/IHE_ITI_Suppl_RESTful-ATNA.pdf"

# Every corpus row labelled `IETF RFC <number>` is read against the RFC
# Editor's record of the RFC: an RFC is never revised in place, so it is
# stale only once a later RFC obsoletes it.
readonly RFC_INDEX=https://www.rfc-editor.org/rfc

# One "matrix label<TAB>W3C shortname<TAB>hold<TAB>lag" record per line: a
# dated W3C publication, read against the newest version of its
# specification the W3C API lists. A lag (`-` for none) is the days a newer
# dated version may be ahead of the pin before the pin is stale. DID
# Resolution 1.0 has one of 90 days: W3C republishes its Candidate
# Recommendation Draft almost daily, and no code reads it beyond the
# vendored text, so a weekly issue for each draft would be noise.
readonly W3C_API=https://api.w3.org/specifications
readonly WATCHED_W3C="\
W3C Verifiable Credentials Data Model 1.1	vc-data-model	the version the pinned Netherlands Generic Functions IG cites	-
W3C Decentralized Identifiers 1.0	did-core	-	-
W3C DID Resolution 1.0	did-resolution	-	90
W3C Bitstring Status List 1.0	vc-bitstring-status-list	-	-
W3C Web Services Addressing 1.0 SOAP Binding	ws-addr-soap	-	-"

# w3c_date URL: the date a dated W3C publication URL ends in, as
# YYYY-MM-DD; nothing for a URL that names no date.
w3c_date() {
  local url="$1"
  sed -nE 's|^https://www\.w3\.org/TR/[0-9]{4}/[A-Za-z]+-.*-([0-9]{4})([0-9]{2})([0-9]{2})/?$|\1-\2-\3|p' <<< "$url"
}

# w3c_verdict PINNED LATEST HOLD LAG: how the pinned publication reads
# against the newest one, `current`, `held`, `lagging <days>` (newer by no
# more than LAG days) or `stale`.
w3c_verdict() {
  local pinned="$1" latest="$2" hold="$3" lag="$4" from to
  if [[ "$pinned" = "$latest" ]]; then
    echo current
  elif [[ "$hold" != "-" ]]; then
    echo held
  elif [[ "$lag" =~ ^[0-9]+$ ]] \
    && from="$(day_number "$(w3c_date "$pinned")")" && [[ -n "$from" ]] \
    && to="$(day_number "$(w3c_date "$latest")")" && [[ -n "$to" ]] \
    && (( to - from <= lag )); then
    echo "lagging $(( to - from ))"
  else
    echo stale
  fi
}

# One "vendor script<TAB>reason" record per line: a script whose corpus rows
# no reader above watches, with the reason none is needed. The self-test
# fails on a corpus row with neither.
readonly UNWATCHED_SCRIPTS="\
mitz.sh	VZVZ publishes no release feed for the Mitz architecture documents
ihe-iti-tf.sh	the IHE ITI-20 Record Audit Event row reads the same ITI Technical Framework revision, and the script fails when an upstream byte of a Volume 1 or Volume 2 page moves
ch.sh	the Swiss pins are the IHE revisions EPDV-EDI Annex 5 names, so a newer IHE release is no refresh of them; the script fails when an upstream byte moves
ihe-xcpd-examples.sh	IHE publishes its implementation material on a Drive folder with no release feed, and the script fails when an upstream byte of an example moves
ferropulse-schemas.sh	FerroPULSE is a private repository of the same Licensor that the workflow token cannot read, and a change to its report contract is made together with the products that send it
myhealtheu-ncp-api.sh	the NCP API package is a continuous-integration build with no release feed, its version is the one #785 names, and the script fails when an upstream byte moves"

# corpus_rows [MATRIX]: one "label<TAB>script" record per row of MATRIX whose
# third cell names a scripts/vendor/ script, which is what makes it a corpus
# row.
corpus_rows() {
  awk -F'|' '
    NF >= 4 {
      label = $2; where = $4
      gsub(/`/, "", label); gsub(/^[ \t]+|[ \t]+$/, "", label)
      if (match(where, /scripts\/vendor\/[a-z0-9-]+\.sh/)) print label "\t" substr(where, RSTART + 15, RLENGTH - 15)
    }' "${1:-$MATRIX}"
}

# unwatched_rows [MATRIX]: the label of every corpus row of MATRIX that no
# reader watches and whose script UNWATCHED_SCRIPTS does not list, one per
# line.
unwatched_rows() {
  local label script watched
  watched="$(printf '%s\n' "$WATCHED_COMMITS" "$WATCHED_TAGS" "$WATCHED_PACKAGES" \
    "$WATCHED_DOCUMENTS" "$WATCHED_W3C" | cut -f1)"
  while IFS=$'\t' read -r label script; do
    [[ -n "$label" ]] || continue
    grep -qxF -- "$label" <<< "$watched" && continue
    [[ "$label" =~ ^IETF\ RFC\ [0-9]+$ ]] && continue
    awk -F'\t' -v s="$script" '$1 == s { found = 1 } END { exit !found }' <<< "$UNWATCHED_SCRIPTS" && continue
    printf '%s\n' "$label"
  done < <(corpus_rows "$@")
}

# matrix_cell_token LABEL KEY [MATRIX]: the token after the word KEY in the
# pin cell of the matrix row whose first cell is LABEL, backticks and
# trailing punctuation removed.
matrix_cell_token() {
  local label="$1" key="$2" matrix="${3:-$MATRIX}"
  awk -F'|' -v want="$label" -v key="$key" '
    NF >= 3 {
      label = $2; value = $3
      gsub(/`/, "", label); gsub(/^[ \t]+|[ \t]+$/, "", label)
      if (label != want) next
      gsub(/`/, "", value)
      n = split(value, word, " ")
      for (i = 1; i < n; i++) if (word[i] == key) { t = word[i + 1]; gsub(/[,.;:]+$/, "", t); print t; exit }
    }' "$matrix"
}

# matrix_first LABEL PATTERN [MATRIX]: the first match of the awk regular
# expression PATTERN in the pin cell of the matrix row whose first cell is
# LABEL, backticks removed.
matrix_first() {
  local label="$1" pattern="$2" matrix="${3:-$MATRIX}"
  awk -F'|' -v want="$label" -v pattern="$pattern" '
    NF >= 3 {
      label = $2; value = $3
      gsub(/`/, "", label); gsub(/^[ \t]+|[ \t]+$/, "", label)
      gsub(/`/, "", value)
      if (label == want && match(value, pattern)) { print substr(value, RSTART, RLENGTH); exit }
    }' "$matrix"
}

# The Chrome for Testing release the console's browser journeys run Chrome
# and chromedriver at, read against the newest Stable release the Chrome for
# Testing JSON endpoints publish.
readonly CHROME_LABEL="Chrome for Testing (Chrome and chromedriver)"
readonly CHROME_FEED=https://googlechromelabs.github.io/chrome-for-testing/last-known-good-versions.json

# chrome_stable: the version of the Stable channel in the
# last-known-good-versions JSON on stdin; fails when it names none.
chrome_stable() {
  jq -er '.channels.Stable.version | select(type == "string" and length > 0)'
}

# chrome_pin [MATRIX]: the four-part version of the Chrome for Testing row.
chrome_pin() {
  matrix_first "$CHROME_LABEL" '[0-9]+\.[0-9]+\.[0-9]+\.[0-9]+' "${1:-$MATRIX}"
}

# One "matrix label<TAB>reason" record per line: an image compared only
# within the major line its tag names, because the consumer needs that line.
# The newest tag of a later line is still printed beside it.
readonly HELD_LINES="\
PostgreSQL test image	the PostgreSQL major version of the store
PostgreSQL 18 test image	the oldest PostgreSQL major version the store runs on
PostgreSQL quickstart image	the PostgreSQL major version of the store"

# One "matrix label<TAB>reason" record per line: an image whose upstream
# publishes a stable and a mainline line side by side, compared only within
# the stable line, the even minor versions (nginx.org, "Mainline and stable").
readonly STABLE_EVEN_MINOR="\
Quickstart audit sink image	nginx's stable line, which the quickstart follows (#1065)"

# even_minor: the tags read on stdin whose minor version is even.
even_minor() {
  awk -F'.' '$2 ~ /^[0-9]+/ && ($2 + 0) % 2 == 0'
}

# matrix_images [MATRIX]: one "label<TAB>repository<TAB>tag" record per row of
# MATRIX whose pin cell is a single `repository:tag@sha256:digest` reference,
# the shape of the container image table. An image of the GHCR mirror
# (scripts/mirror/images.sh) is read as its Docker Hub upstream, which the
# mirror copies tag for tag.
matrix_images() {
  awk -F'|' -v mirror="$MIRROR_PREFIX" '
    NF >= 4 {
      label = $2; value = $3
      gsub(/`/, "", label); gsub(/^[ \t]+|[ \t]+$/, "", label)
      gsub(/`/, "", value); gsub(/^[ \t]+|[ \t]+$/, "", value)
      if (value !~ /^[^ :@]+(:[0-9]+)?(\/[^ :@]+)*:[^ :@]+@sha256:[0-9a-f]{64}$/) next
      ref = value; sub(/@sha256:.*$/, "", ref)
      tag = ref; sub(/^.*:/, "", tag)
      repo = substr(ref, 1, length(ref) - length(tag) - 1)
      if (index(repo, mirror) == 1) repo = substr(repo, length(mirror) + 1)
      print label "\t" repo "\t" tag
    }' "${1:-$MATRIX}"
}

# ci_tools [WORKFLOW]: one "name<TAB>upstream repository<TAB>pinned version"
# record per CI tool pin of WORKFLOW (ci.yml by default): each `tool:
# name@version` input of an installer step, the tag of the actionlint image
# in a `run:` block, and the tag of the hadolint image. The vex job's yq is
# the runner image's, held to a floor by scripts/checks/runner-yq.sh, so no
# release of it is watched here (#545). A pin that is not found prints the
# name with an empty version, which the caller refuses.
ci_tools() {
  local workflow="${1:-$CI}" name repo version
  while IFS=$'\t' read -r name repo; do
    case "$name" in
      actionlint)
        version="$(sed -nE 's/.*rhysd\/actionlint:([0-9][0-9.]*)@sha256:.*/\1/p' "$workflow" | head -n 1)"
        ;;
      hadolint)
        version="$(sed -nE 's/.*hadolint\/hadolint:v([0-9][0-9.]*)@sha256:.*/\1/p' "$workflow" | head -n 1)"
        ;;
      *)
        version="$(sed -nE "s/^[[:space:]]*tool:[[:space:]]*$name@([0-9][0-9.]*)[[:space:]]*\$/\\1/p" "$workflow" | head -n 1)"
        ;;
    esac
    printf '%s\t%s\t%s\n' "$name" "$repo" "$version"
  done <<< "$CI_TOOLS"
}

# registry_auth REPOSITORY: "host<TAB>path<TAB>token" for REPOSITORY, with the
# anonymous pull token the registry's `WWW-Authenticate` challenge names. A
# repository with no registry host is a Docker Hub one, and a bare name is an
# official image.
registry_auth() {
  local repository="$1" host path challenge realm service token
  case "${repository%%/*}" in
    *.* | *:*)
      host="${repository%%/*}"
      path="${repository#*/}"
      ;;
    *)
      host=registry-1.docker.io
      path="$repository"
      [[ "$path" == */* ]] || path="library/$path"
      ;;
  esac
  challenge="$(curl --proto "$HTTPS_ONLY" --silent --show-error --user-agent "$REGISTRY_UA" --output /dev/null \
    --dump-header - "https://$host/v2/" | tr -d '\r' \
    | awk 'tolower($1) == "www-authenticate:" { sub(/^[^:]*:[ \t]*/, ""); print; exit }')" || return 1
  realm="$(sed -nE 's/.*realm="([^"]+)".*/\1/p' <<< "$challenge")"
  service="$(sed -nE 's/.*service="([^"]+)".*/\1/p' <<< "$challenge")"
  [[ -n "$realm" ]] || return 1
  token="$(curl --proto "$HTTPS_ONLY" --fail --silent --show-error --get --user-agent "$REGISTRY_UA" \
    --data-urlencode "service=$service" --data-urlencode "scope=repository:$path:pull" "$realm" \
    | jq --raw-output --exit-status '.token // .access_token')" || return 1
  printf '%s\t%s\t%s\n' "$host" "$path" "$token"
}

# registry_digest REPOSITORY TAG: the digest TAG resolves to now, read from
# the `Docker-Content-Digest` of a `HEAD /v2/<name>/manifests/<tag>` that
# accepts an image index first, the object a multi-platform pin names.
registry_digest() {
  local repository="$1" tag="$2" host path token auth digest
  auth="$(registry_auth "$repository")" || return 1
  IFS=$'\t' read -r host path token <<< "$auth"
  digest="$(curl --proto "$HTTPS_ONLY" --fail --silent --show-error --head --user-agent "$REGISTRY_UA" \
    --header "Authorization: Bearer $token" \
    --header 'Accept: application/vnd.oci.image.index.v1+json, application/vnd.docker.distribution.manifest.list.v2+json, application/vnd.oci.image.manifest.v1+json, application/vnd.docker.distribution.manifest.v2+json' \
    "https://$host/v2/$path/manifests/$tag" | tr -d '\r' \
    | awk 'tolower($1) == "docker-content-digest:" { print $2; exit }')" || return 1
  [[ "$digest" =~ ^sha256:[0-9a-f]{64}$ ]] || return 1
  printf '%s\n' "$digest"
}

# registry_tags REPOSITORY: every tag of the image, one per line, from the
# OCI distribution API (`GET /v2/<name>/tags/list`).
registry_tags() {
  local repository="$1" host path token headers auth
  auth="$(registry_auth "$repository")" || return 1
  IFS=$'\t' read -r host path token <<< "$auth"
  headers="$registry_scratch/headers"
  # A registry may page the list whatever size is asked for (Quay stops at
  # 100), and names the next page in a `Link` header, so every page is read
  # and the list is never cut short. A page that fails fails the read.
  local url="https://$host/v2/$path/tags/list?n=100000" pages=0 next
  : > "$registry_scratch/tags.txt"
  while [[ -n "$url" ]]; do
    pages=$((pages + 1))
    [[ "$pages" -le "$MAX_TAG_PAGES" ]] || return 1
    curl --proto "$HTTPS_ONLY" --fail --silent --show-error --user-agent "$REGISTRY_UA" --dump-header "$headers" \
      --header "Authorization: Bearer $token" "$url" > "$registry_scratch/tags.json" || return 1
    jq --raw-output '.tags // [] | .[]' "$registry_scratch/tags.json" >> "$registry_scratch/tags.txt" \
      || return 1
    next="$(next_page "$headers")"
    case "$next" in
      '') url="" ;;
      https://*) url="$next" ;;
      /*) url="https://$host$next" ;;
      *) return 1 ;;
    esac
  done
  [[ -s "$registry_scratch/tags.txt" ]] || return 1
  cat "$registry_scratch/tags.txt"
}

# next_page HEADERS: the target of the `rel="next"` link in the response
# header file HEADERS (RFC 8288 §3), or nothing on the last page.
next_page() {
  local headers="$1"
  tr -d '\r' < "$headers" | awk '
    tolower($1) == "link:" && /rel="?next"?/ && match($0, /<[^>]+>/) {
      print substr($0, RSTART + 1, RLENGTH - 2); exit
    }'
}

# newest_release PINNED [LINE]: the newest tag read on stdin that is a stable
# release of the pinned tag's shape, within the major LINE when one is given.
# A release is a dotted version with an optional `_build` and the pinned
# suffix verbatim (`-eclipse-temurin-21`, `-jre-noble`), so a pre-release
# (`-rc1`, `beta1`) and a variant (`-alpine`) never match. A floating tag
# (`4.3`, `18`) names a line, not a release, so a release carries at least as
# many components as the pin, up to three: a Temurin respin adds a fourth.
newest_release() {
  local pinned="$1" line="${2:-}"
  awk -v pinned="$pinned" -v line="$line" '
    function shape(tag) {
      if (!match(tag, /^[0-9]+(\.[0-9]+)*(_[0-9]+)?/)) return 0
      version = substr(tag, 1, RLENGTH); suffix = substr(tag, RLENGTH + 1)
      build = ""
      if (index(version, "_") > 0) { build = substr(version, index(version, "_") + 1); version = substr(version, 1, index(version, "_") - 1) }
      parts = split(version, part, ".")
      return 1
    }
    function key(   k, i) {
      k = ""
      for (i = 1; i <= 6; i++) k = k sprintf("%010d", (i <= parts ? part[i] : 0))
      return k sprintf("%010d", (build == "" ? 0 : build))
    }
    BEGIN {
      shape(pinned)
      want_suffix = suffix; want_build = (build != ""); want_parts = (parts < 3 ? parts : 3)
      best = ""; best_key = ""
    }
    shape($0) && suffix == want_suffix && (build != "") == want_build && parts >= want_parts \
      && (line == "" || part[1] == line) {
      k = key()
      if (best == "" || k > best_key) { best = $0; best_key = k }
    }
    END { if (best != "") print best }'
}

# newest_version PINNED: the newest version read on stdin, one per line, in
# the order of semantic versioning: the dotted release compared by number,
# and a pre-release (`1.0.0-ballot`) before the release it precedes. A
# pre-release counts only when the pin is one, so a ballot never reads as a
# newer release of a released pin, and the first release of a ballot pin
# does.
newest_version() {
  local pinned="$1"
  awk -v pinned="$pinned" '
    function key(v,   core, pre, n, p, i, k) {
      core = v; pre = ""
      if (index(v, "-") > 0) { core = substr(v, 1, index(v, "-") - 1); pre = substr(v, index(v, "-") + 1) }
      n = split(core, p, ".")
      k = ""
      for (i = 1; i <= 4; i++) k = k sprintf("%010d", (i <= n ? p[i] : 0))
      return k (pre == "" ? "~" : "-" pre)
    }
    BEGIN { pre_too = (index(pinned, "-") > 0); best = ""; best_key = "" }
    /^[0-9]+(\.[0-9]+)*(-[0-9A-Za-z.-]+)?$/ && (pre_too || index($0, "-") == 0) {
      k = key($0)
      if (best == "" || k > best_key) { best = $0; best_key = k }
    }
    END { if (best != "") print best }'
}

# matrix_package_version LABEL PACKAGE [MATRIX]: the version that follows the
# backticked PACKAGE in the pin cell of the matrix row whose first cell is
# LABEL, past a `version` word. A row that pins two versions names the newer
# first.
matrix_package_version() {
  local label="$1" package="$2" matrix="${3:-$MATRIX}"
  awk -F'|' -v want="$label" -v package="\`$package\`" '
    NF >= 3 {
      label = $2; value = $3
      gsub(/`/, "", label); gsub(/^[ \t]+|[ \t]+$/, "", label)
      if (label != want) next
      n = split(value, word, " ")
      for (i = 1; i < n; i++) {
        if (word[i] != package) continue
        j = i + 1
        if (word[j] == "version" && j < n) j++
        v = word[j]; gsub(/`/, "", v); gsub(/[,;:]+$/, "", v)
        print v; exit
      }
    }' "$matrix"
}

# The images the other FerroHEALTH products publish, one
# "image<TAB>repository<TAB>release tag prefix" record per line: every image
# ships with a release of its repository, tagged the prefix and the version.
readonly FAMILY_IMAGES="\
ferrobridge	FerroBRIDGE	v
ferrobridge-console	FerroBRIDGE	v
ferroehr	FerroEHR	v
ferroehr-postgres	FerroEHR	v
ferroehr-viewer	FerroEHR	v
ferrofed	FerroFED	v
ferrofed-console	FerroFED	v
ferropix	FerroPIX	v
ferropix-console	FerroPIX	v
ferrosmart	FerroSMART	ferrosmart-v
ferroterm	FerroTERM	v
ferroterm-console	FerroTERM	v
ferroterm-sync	FerroTERM	v"
readonly GHCR_INDEX='application/vnd.oci.image.index.v1+json, application/vnd.docker.distribution.manifest.list.v2+json'

# family_pins FILE...: one "image<TAB>tag<TAB>digest<TAB>files<TAB>held reason"
# record per distinct `ghcr.io/ferrohealth/<image>:<tag>@sha256:<digest>`
# reference in FILE, sorted, with the files that carry it joined by ", " and
# the text after a `held:` on a line that carries it, up to a cell boundary.
family_pins() {
  awk '
    {
      line = $0; held = ""
      if (match(line, /held: *[^|]*/)) {
        held = substr(line, RSTART, RLENGTH); sub(/^held: */, "", held); sub(/[ \t]+$/, "", held)
      }
      while (match(line, /ghcr\.io\/ferrohealth\/[a-z0-9-]+:[A-Za-z0-9._-]+@sha256:[0-9a-f]{64}/)) {
        ref = substr(line, RSTART + 20, RLENGTH - 20); line = substr(line, RSTART + RLENGTH)
        name = ref; sub(/:.*$/, "", name)
        tag = ref; sub(/^[^:]*:/, "", tag); sub(/@.*$/, "", tag)
        digest = ref; sub(/^.*@/, "", digest)
        key = name "\t" tag "\t" digest
        if (!(key in files)) { files[key] = FILENAME; keys[++n] = key }
        else if (index(", " files[key] ", ", ", " FILENAME ", ") == 0) { files[key] = files[key] ", " FILENAME }
        if (held != "" && !(key in reason)) reason[key] = held
      }
    }
    END { for (i = 1; i <= n; i++) print keys[i] "\t" files[keys[i]] "\t" reason[keys[i]] }
  ' "$@" | LC_ALL=C sort
}

# family_newest PREFIX: the highest stable version among the release tags on
# stdin that read PREFIX followed by a dotted version, without the prefix.
family_newest() {
  local prefix="$1"
  awk -v prefix="$prefix" '
    index($0, prefix) == 1 {
      version = substr($0, length(prefix) + 1)
      if (version ~ /^[0-9]+(\.[0-9]+)*$/) print version
    }' | sort -V | tail -n 1
}

# family_verdict IMAGE PINNED_TAG PINNED_DIGEST FILES HELD REPO RELEASE_TAG
# VERSION DIGEST: the line one product image pin gets against the latest
# release of REPO, tagged RELEASE_TAG for VERSION, whose image index GHCR
# serves at DIGEST. A pin at the latest version and digest is current; a pin
# behind it is STALE, or HELD when its line records a reason.
family_verdict() {
  local image="$1" pinned_tag="$2" pinned_digest="$3" files="$4" held="$5"
  local repo="$6" release_tag="$7" version="$8" digest="$9"
  local release="https://github.com/FerroHEALTH/$repo/releases/tag/$release_tag"
  if [[ "$pinned_tag" = "$version" && "$pinned_digest" = "$digest" ]]; then
    printf 'current    ghcr.io/ferrohealth/%s %s (%s %s; %s)\n' "$image" "$pinned_tag" "$repo" "$release_tag" "$files"
  elif [[ -n "$held" ]]; then
    printf 'HELD       ghcr.io/ferrohealth/%s: pinned %s in %s, latest release %s %s, held: %s\n' \
      "$image" "$pinned_tag" "$files" "$repo" "$release_tag" "$held"
  elif [[ "$pinned_tag" = "$version" ]]; then
    printf 'STALE      ghcr.io/ferrohealth/%s: pinned %s@%s in %s, but GHCR serves the index of %s at %s now (%s)\n' \
      "$image" "$pinned_tag" "$pinned_digest" "$files" "$version" "$digest" "$release"
  else
    printf 'STALE      ghcr.io/ferrohealth/%s: pinned %s in %s, latest release %s %s (%s) at %s@%s; check the Upgrade notes, Changed and Removed sections of every %s release after %s for configuration the pin moves with (https://github.com/FerroHEALTH/%s/releases)\n' \
      "$image" "$pinned_tag" "$files" "$repo" "$release_tag" "$release" "$version" "$digest" "$repo" "$pinned_tag" "$repo"
  fi
}

# ghcr_digest IMAGE TAG: the digest of the image index GHCR serves for
# ghcr.io/ferrohealth/IMAGE:TAG, read anonymously, or nothing when the tag is
# not published; fails when the registry could not be read.
ghcr_digest() {
  local image="$1" tag="$2" token headers status
  token="$(curl --proto "$HTTPS_ONLY" --proto-redir "$HTTPS_ONLY" --tlsv1.2 --user-agent "$REGISTRY_UA" -fsS \
    "https://ghcr.io/token?scope=repository:ferrohealth/$image:pull" | jq -er .token)" || return 1
  headers="$(curl --proto "$HTTPS_ONLY" --proto-redir "$HTTPS_ONLY" --tlsv1.2 --user-agent "$REGISTRY_UA" -sS -I -H "Authorization: Bearer $token" \
    -H "Accept: $GHCR_INDEX" "https://ghcr.io/v2/ferrohealth/$image/manifests/$tag" | tr -d '\r')" || return 1
  status="$(awk 'NR == 1 { print $2 }' <<< "$headers")"
  case "$status" in
    200) awk 'tolower($1) == "docker-content-digest:" { print $2 }' <<< "$headers" | grep -E '^sha256:[0-9a-f]{64}$' ;;
    404) ;;
    *) return 1 ;;
  esac
}

# family_check FILE...: compares every product image pin of FILE with the
# latest release of the product that publishes it; images of SELF_REPO are
# this repository's own and are skipped. Sets stale and unreadable.
family_check() {
  local pins image tag digest files held record repo prefix tags version newest line
  pins="$(family_pins "$@")"
  while IFS=$'\t' read -r image tag digest files held; do
    [[ -n "$image" ]] || continue
    record="$(awk -F'\t' -v want="$image" '$1 == want { print $2 "\t" $3; exit }' <<< "$FAMILY_IMAGES")"
    repo="${record%%$'\t'*}"
    prefix="${record#*$'\t'}"
    if [[ -z "$repo" ]]; then
      printf 'UNREADABLE ghcr.io/ferrohealth/%s: pinned in %s, but no product of FAMILY_IMAGES publishes it\n' "$image" "$files"
      unreadable=1
      continue
    fi
    [[ "$repo" != "$SELF_REPO" ]] || continue
    if ! tags="$(gh api --paginate "repos/FerroHEALTH/$repo/releases?per_page=100" \
      --jq '.[] | select(.draft == false and .prerelease == false) | .tag_name' 2>&1)"; then
      printf 'UNREADABLE ghcr.io/ferrohealth/%s: could not read the releases of FerroHEALTH/%s (%s)\n' "$image" "$repo" "$tags"
      unreadable=1
      continue
    fi
    version="$(family_newest "$prefix" <<< "$tags")"
    if [[ -z "$version" ]]; then
      printf 'UNREADABLE ghcr.io/ferrohealth/%s: FerroHEALTH/%s has no release tagged %s<version>\n' "$image" "$repo" "$prefix"
      unreadable=1
      continue
    fi
    if ! newest="$(ghcr_digest "$image" "$version")"; then
      printf 'UNREADABLE ghcr.io/ferrohealth/%s: could not read the digest of %s from GHCR\n' "$image" "$version"
      unreadable=1
      continue
    fi
    if [[ -z "$newest" ]]; then
      printf 'PENDING    ghcr.io/ferrohealth/%s: pinned %s in %s, latest release %s %s%s has no published image yet\n' \
        "$image" "$tag" "$files" "$repo" "$prefix" "$version"
      continue
    fi
    line="$(family_verdict "$image" "$tag" "$digest" "$files" "$held" "$repo" "$prefix$version" "$version" "$newest")"
    printf '%s\n' "$line"
    [[ "$line" != STALE* ]] || stale=1
  done <<< "$pins"
}

# The files whose product image pins `--family` reads, and the repository
# whose own images it skips.
readonly FAMILY_SOURCES=("$MATRIX")
readonly SELF_REPO=FerroPIX

# The self-test runs newest_release, matrix_images and ci_tools over fixtures and
# reads nothing from the network, so a broken parser fails CI rather than
# reading every image as current.
self_test() {
  local failed=0 got work
  # expect WANT GOT WHAT: one comparison of the self-test.
  expect() {
    local want="$1" got="$2" what="$3"
    if [[ "$got" != "$want" ]]; then
      printf 'pin-freshness: self-test failed: %s gave "%s", wanted "%s".\n' "$what" "$got" "$want" >&2
      failed=1
    fi
  }
  got="$(printf '%s\n' 4.3.3 4.3 latest sha-4b271bc 4.4.0-rc1 4.3.10 4.3.9 | newest_release 4.3.3)"
  expect 4.3.10 "$got" "a release beside floating, commit and pre-release tags"
  got="$(printf '%s\n' 15.19 18 18.1 18.1-alpine 15.20 18beta1 | newest_release 15.19)"
  expect 18.1 "$got" "a two-component release across lines"
  got="$(printf '%s\n' 15.19 18 18.1 18.1-alpine 15.20 | newest_release 15.19 15)"
  expect 15.20 "$got" "a release held to its line"
  got="$(printf '%s\n' 21.0.12.1_1-jre-noble 21.0.12_7-jre-noble 21.0.13_8-jre-noble 21-jre-noble \
    21.0.13_8-jdk-noble | newest_release 21.0.12.1_1-jre-noble 21)"
  expect 21.0.13_8-jre-noble "$got" "a Temurin respin against the next update"
  got="$(printf '%s\n' 21.0.12.1_1-jre-noble 21.0.12_7-jre-noble | newest_release 21.0.12.1_1-jre-noble)"
  expect 21.0.12.1_1-jre-noble "$got" "a respin against the update it respins"
  got="$(printf '%s\n' 3.9.16-eclipse-temurin-21 3.9-eclipse-temurin-21 4.0.0-rc-4-eclipse-temurin-21 \
    3.9.17-eclipse-temurin-25 | newest_release 3.9.16-eclipse-temurin-21)"
  expect 3.9.16-eclipse-temurin-21 "$got" "a suffix that holds the Java release"
  got="$(printf '%s\n' 1.30.9-alpine 1.31.11-alpine 1.28.0-alpine 1.32.0-alpine | even_minor | newest_release 1.30.9-alpine)"
  expect "1.32.0-alpine" "$got" "the newest tag of an even minor line"
  got="$(printf '%s\n' 1.30.9-alpine 1.31.11-alpine | even_minor | newest_release 1.30.9-alpine)"
  expect "1.30.9-alpine" "$got" "a mainline odd minor is never the newest stable tag"
  got="$(printf '%s\n' latest main | newest_release 2.5.12)"
  expect "" "$got" "a repository with no release of the pinned shape"

  got="$(printf '%s\n' 1.0.0-ballot | newest_version 1.0.0-ballot)"
  expect 1.0.0-ballot "$got" "a ballot that is the only version"
  got="$(printf '%s\n' 1.0.0-ballot 1.0.0 | newest_version 1.0.0-ballot)"
  expect 1.0.0 "$got" "the first release of a ballot"
  got="$(printf '%s\n' 0.1.0 2.0.0-ballot 2.0.0 2.0.1 2.1.0-ballot | newest_version 2.0.1)"
  expect 2.0.1 "$got" "a later ballot of a released pin"
  got="$(printf '%s\n' 1.2.0 1.3.0 1.3.1 1.10.0 | newest_version 1.3.1)"
  expect 1.10.0 "$got" "a version compared by number"
  got="$(printf '%s\n' current 1.0.0-comment-2 | newest_version 1.0.0-ballot)"
  expect 1.0.0-comment-2 "$got" "a registry entry with a non-version key"

  work="$(mktemp -d)"
  # shellcheck disable=SC2016 # the backticks are Markdown, not a command substitution
  printf '%s\n' '| Item | Pin | Repeated in |' '|---|---|---|' \
    '| Hub image | `postgres:18.6@sha256:'"$(printf 'a%.0s' {1..64})"'` | x |' \
    '| Registry image | `ghcr.io/example/a:6.1.3@sha256:'"$(printf 'b%.0s' {1..64})"'` | x |' \
    '| Port image | `registry.example:5000/x/y:1.0@sha256:'"$(printf 'c%.0s' {1..64})"'` | x |' \
    '| Mirror image | `ghcr.io/ferrohealth/ferropix-mirror/hadolint/hadolint:v2.15.1@sha256:'"$(printf 'e%.0s' {1..64})"'` | x |' \
    '| No digest | `example/b:1.2.3` | x |' \
    '| Prose | the image `example/c:1.0@sha256:'"$(printf 'd%.0s' {1..64})"'` and more | x |' > "$work/matrix.md"
  got="$(matrix_images "$work/matrix.md" | tr '\t' ' ' | paste -sd ';' -)"
  rm "$work/matrix.md"
  expect "Hub image postgres 18.6;Registry image ghcr.io/example/a 6.1.3;Port image registry.example:5000/x/y 1.0;Mirror image hadolint/hadolint v2.15.1" \
    "$got" "the image rows of a matrix"
  got="$(matrix_images "$MATRIX" | cut -f1 | paste -sd ';' -)"
  expect "PostgreSQL test image;PostgreSQL 18 test image;Stub OpenID Provider image;distroless static base;PostgreSQL quickstart image;Quickstart issuer image;Quickstart audit sink image;Quickstart terminology server image;jscpd image" \
    "$got" "the image rows of $MATRIX"

  printf '%s\n' '      - uses: taiki-e/install-action@0000 # v2' '        with:' '          tool: zizmor@1.2.3' \
    '          tool: shellcheck@0.9.0' '            rhysd/actionlint:1.7.1@sha256:00 -color' \
    '            ghcr.io/ferrohealth/ferropix-mirror/hadolint/hadolint:v2.3.4@sha256:00 hadolint' > "$work/ci.yml"
  got="$(ci_tools "$work/ci.yml" | cut -f1,3 | tr '\t' ' ' | paste -sd ';' -)"
  expect "zizmor 1.2.3;shellcheck 0.9.0;actionlint 1.7.1;hadolint 2.3.4" "$got" "the tool pins of a workflow"
  printf '%s\n' '          tool: cargo-nextest' > "$work/ci.yml"
  got="$(ci_tools "$work/ci.yml" | cut -f3 | paste -sd ';' -)"
  rm "$work/ci.yml"
  expect ";;;" "$got" "a workflow with no tool pin"
  got="$(ci_tools | awk -F'\t' '$3 == "" { print $1 }' | paste -sd ';' -)"
  expect "" "$got" "the tools of $CI with no pin found"

  # shellcheck disable=SC2016 # the backticks are Markdown, not a command substitution
  printf '%s\n' '| Item | Pin | Repeated in |' '|---|---|---|' \
    '| A package | package `a.b` 1.0.0-ballot, pin-set digest `00` | x |' \
    '| Two | package `c.d` 1.3.1 and 1.3.0, pin-set digest `00` | x |' \
    '| Pages | the IG of package `e.f` 3.1.0 at `host/E/3.1.0/`, pin-set digest `00` | x |' \
    '| Worded | `g.h` version `1.1.4` from `packages.fhir.org` | x |' > "$work/matrix.md"
  got="$(for row in 'A package|a.b' 'Two|c.d' 'Pages|e.f' 'Worded|g.h' 'Two|a.b'; do
    printf '%s;' "$(matrix_package_version "${row%%|*}" "${row#*|}" "$work/matrix.md")"
  done)"
  rm "$work/matrix.md"
  expect "1.0.0-ballot;1.3.1;3.1.0;1.1.4;;" "$got" "the package versions of matrix rows"

  # shellcheck disable=SC2016 # the backticks are Markdown, not a command substitution
  printf '%s\n' '| Item | Pin | Repeated in |' '|---|---|---|' \
    '| Release | `org/spec` tag `Release-1.1.0`, the sources | `scripts/vendor/spec.sh` |' \
    '| Bare | `org/supp` tag `2.5`, the text | `scripts/vendor/supp.sh` |' \
    '| Doc | `https://example.org/a.html` sha256 `'"$(printf 'a%.0s' {1..64})"'` | `scripts/vendor/doc.sh` |' \
    '| Commit | `org/x` commit `'"$(printf 'b%.0s' {1..40})"'` | `scripts/vendor/x.sh` |' \
    '| A tool | 1.2.3 | `.github/workflows/ci.yml` |' > "$work/matrix.md"
  got="$(printf '%s;' "$(matrix_cell_token Release tag "$work/matrix.md")" \
    "$(matrix_cell_token Bare tag "$work/matrix.md")" "$(matrix_cell_token Doc tag "$work/matrix.md")" \
    "$(matrix_first Doc '[0-9a-f]{64}' "$work/matrix.md" | cut -c1-4)" \
    "$(matrix_first Commit '[0-9a-f]{40}' "$work/matrix.md" | cut -c1-4)")"
  expect "Release-1.1.0;2.5;;aaaa;bbbb;" "$got" "the tags, sha256 and commits of matrix rows"
  got="$(corpus_rows "$work/matrix.md" | tr '\t' ' ' | paste -sd ';' -)"
  expect "Release spec.sh;Bare supp.sh;Doc doc.sh;Commit x.sh" "$got" "the corpus rows of a matrix"

  # shellcheck disable=SC2016 # the backticks are Markdown, not a command substitution
  printf '%s\n' '| Item | Pin | Repeated in |' '|---|---|---|' \
    '| Nuts specifications | commit | `scripts/vendor/nuts-rfc.sh` |' \
    '| IETF RFC 9999 | the RFC | `scripts/vendor/ietf-oauth.sh` |' \
    '| A Swiss pin | pin-set digest | `scripts/vendor/ch.sh` |' \
    '| An unread corpus | commit | `scripts/vendor/new.sh` |' > "$work/matrix.md"
  got="$(unwatched_rows "$work/matrix.md" | paste -sd ';' -)"
  expect "An unread corpus" "$got" "a corpus row with no reader and no recorded reason"
  rm "$work/matrix.md"
  printf 'HTTP/2 200\r\nLink: </v2/a/b/tags/list?n=100&last=1.0>; rel="next"\r\n\r\n' > "$work/headers"
  expect "/v2/a/b/tags/list?n=100&last=1.0" "$(next_page "$work/headers")" "the next page a registry links"
  printf 'HTTP/2 200\r\ncontent-type: application/json\r\n\r\n' > "$work/headers"
  expect "" "$(next_page "$work/headers")" "the last page"
  rm "$work/headers"
  rmdir "$work"
  got="$(unwatched_rows "$MATRIX" | paste -sd ';' -)"
  expect "" "$got" "the corpus rows of $MATRIX with no reader and no recorded reason"

  got="$(chrome_stable <<< '{"timestamp":"2026-10-17T00:00:00Z","channels":{"Stable":{"channel":"Stable","version":"155.0.8059.84"},"Beta":{"version":"156.0.8100.10"}}}')"
  expect 155.0.8059.84 "$got" "the Stable channel of a Chrome for Testing feed"
  got="$(chrome_stable <<< '{"channels":{"Beta":{"version":"156.0.8100.10"}}}' 2> /dev/null || echo refused)"
  expect refused "$got" "a feed with no Stable channel"
  got="$(chrome_stable <<< 'not json' 2> /dev/null || echo refused)"
  expect refused "$got" "a feed that is no JSON"
  case "$(chrome_pin)" in
    [0-9]*.[0-9]*.[0-9]*.[0-9]*) ;;
    *) expect "a four-part version" "$(chrome_pin)" "the Chrome for Testing row of $MATRIX" ;;
  esac

  expect 1 "$(( $(day_number 2026-03-01) - $(day_number 2026-02-28) ))" "the day after the end of February"
  expect 366 "$(( $(day_number 2025-01-01) - $(day_number 2024-01-01) ))" "a leap year"
  expect 42 "$(( $(day_number 2026-11-30) - $(day_number 2026-10-19) ))" "one release cycle"
  expect "" "$(day_number nightly)" "text that is no date"
  got="$(printf '%s\n' 'manifest-version = "2"' 'date = "2026-10-24"' '[pkg.rustc]' | manifest_date)"
  expect 2026-10-24 "$got" "the date of a channel manifest"
  local did=https://www.w3.org/TR/2026/CRD-did-resolution-1.0-20261026/
  expect 2026-10-26 "$(w3c_date "$did")" "the date of a dated W3C publication"
  expect "" "$(w3c_date https://www.w3.org/TR/did-resolution/)" "an undated W3C URL"
  expect current "$(w3c_verdict "$did" "$did" - 90)" "the pinned W3C publication is the newest"
  expect "lagging 1" "$(w3c_verdict "$did" "${did/20261026/20261027}" - 90)" "a draft one day newer, within the lag"
  expect "lagging 90" "$(w3c_verdict "$did" "${did/20261026/20270124}" - 90)" "a draft exactly the lag newer"
  expect stale "$(w3c_verdict "$did" "${did/20261026/20270125}" - 90)" "a draft past the lag"
  expect stale "$(w3c_verdict "$did" "${did/20261026/20261027}" - -)" "a newer draft with no lag"
  expect stale "$(w3c_verdict "$did" https://www.w3.org/TR/did-resolution/ - 90)" "a lag against an undated newest version"
  expect held "$(w3c_verdict "$did" "${did/20261026/20270125}" "a cited version" -)" "a held W3C publication"
  got="$(awk -F'\t' '$1 == "W3C DID Resolution 1.0" { print $4 }' <<< "$WATCHED_W3C")"
  expect 90 "$got" "the lag of the DID Resolution draft"
  got="$(awk -F'|' -v want="$NIGHTLY_ROW" '{ l = $2; gsub(/^[ \t]+|[ \t]+$/, "", l) } l == want { v = $3; gsub(/[ `]/, "", v); print v; exit }' "$MATRIX")"
  [[ "$got" =~ ^nightly-[0-9]{4}-[0-9]{2}-[0-9]{2}$ ]] || expect "nightly-YYYY-MM-DD" "$got" "the nightly row of $MATRIX"

  local fixture d1 d2
  fixture="$(mktemp)"
  d1="sha256:$(printf '1%.0s' {1..64})"
  d2="sha256:$(printf '2%.0s' {1..64})"
  printf '%s\n' \
    "| A | \`ghcr.io/ferrohealth/ferroterm:0.4.2@$d1\` | x |" \
    "    image: \${FERROPIX_IMAGE:-ghcr.io/ferrohealth/ferropix:0.0.26@$d2}  # held: the PIX configuration" \
    "| B | \`ghcr.io/ferrohealth/ferroterm:0.4.2@$d1\` | y |" \
    "    image: ghcr.io/ferrohealth/ferrobridge:\${FERROBRIDGE_VERSION:-0.0.27}" > "$fixture"
  got="$(family_pins "$fixture" | cut -f1,2,5 | tr '\t' ' ' | paste -sd ';' -)"
  expect "ferropix 0.0.26 the PIX configuration;ferroterm 0.4.2 " "$got" "the product image pins of a file"
  got="$(family_pins "$fixture" "$fixture" | awk -F'\t' '$1 == "ferroterm" { print $4 }')"
  expect "$fixture" "$got" "a file named once for a pin it carries twice"
  rm -f "$fixture"
  got="$(printf '%s\n' v0.0.9 v0.0.10 v0.0.11-rc1 ferrohealth-smart-v0.33.1 | family_newest v)"
  expect "0.0.10" "$got" "the newest stable release of a v-tagged product"
  got="$(printf '%s\n' ferrohealth-smart-v0.33.1 ferrosmart-v0.3.0 ferrosmart-v0.2.0 | family_newest ferrosmart-v)"
  expect "0.3.0" "$got" "the newest server release among crate releases"
  got="$(family_verdict ferroterm 0.4.7 "$d1" f "" FerroTERM v0.4.7 0.4.7 "$d1" | cut -c1-10)"
  expect "current   " "$got" "a pin at the latest release and digest"
  got="$(family_verdict ferroterm 0.4.7 "$d1" f "" FerroTERM v0.4.7 0.4.7 "$d2" | cut -c1-10)"
  expect "STALE     " "$got" "a pin whose tag now serves another digest"
  got="$(family_verdict ferroterm 0.4.2 "$d1" f "" FerroTERM v0.4.7 0.4.7 "$d2")"
  case "$got" in
    "STALE      ghcr.io/ferrohealth/ferroterm: pinned 0.4.2 in f, latest release FerroTERM v0.4.7 "*"Upgrade notes"*) ;;
    *) expect "a STALE line naming the release and the upgrade notes" "$got" "a pin behind the latest release" ;;
  esac
  got="$(family_verdict ferroterm 0.4.2 "$d1" f "a reason" FerroTERM v0.4.7 0.4.7 "$d2" | cut -c1-10)"
  expect "HELD      " "$got" "a held pin behind the latest release"
  [[ "$failed" -eq 0 ]] || exit 1
  echo "pin-freshness: self-test OK."
}

case "${1:-}" in
  --self-test)
    self_test
    exit 0
    ;;
  --family)
    stale=0
    unreadable=0
    family_check "${FAMILY_SOURCES[@]}"
    [[ "$unreadable" -eq 0 ]] || exit 2
    exit "$stale"
    ;;
  '') ;;
  *)
    echo "usage: scripts/checks/pin-freshness.sh [--family | --self-test]" >&2
    exit 2
    ;;
esac

registry_scratch="$(mktemp -d)"
trap 'rm -f "$registry_scratch/headers" "$registry_scratch/tags.json" "$registry_scratch/tags.txt"; rmdir "$registry_scratch"' EXIT

# One "matrix label<TAB>upstream repository<TAB>hold" record per line: a row
# of the documentation toolchain of docs/VERSIONS.md. Every FerroHEALTH book
# builds with the same tools, so a newer release is printed and is not a
# stale pin of this repository alone.
readonly WATCHED_DOCS="\
mdBook	rust-lang/mdBook	the version the FerroHEALTH family book pins
mdbook-lint	joshrotenberg/mdbook-lint	the version the FerroHEALTH family book pins
lychee	lycheeverse/lychee	the version the FerroHEALTH family book pins"

# matrix_pin LABEL: the second cell of the matrix row whose first cell is
# LABEL, with the backticks stripped and only the first token kept, the same
# shape versions.sh reads.
matrix_pin() {
  local label="$1"
  awk -F'|' -v want="$label" '
    NF >= 3 {
      label = $2; value = $3
      gsub(/`/, "", label); gsub(/^[ \t]+|[ \t]+$/, "", label)
      gsub(/`/, "", value); gsub(/^[ \t]+|[ \t]+$/, "", value)
      if (label == want) { split(value, f, " "); print f[1]; exit }
    }' "$MATRIX"
}

# One "matrix label<TAB>upstream repository<TAB>tag prefix<TAB>hold" record
# per line: a build or release tool of docs/VERSIONS.md a script or a
# workflow installs by its release tag, read against the newest GitHub
# release of its project. A repository that releases several things under
# one prefix each (`cargo-cyclonedx-0.5.9` beside `cyclonedx-bom-0.8.1`) is
# read against its newest release of the prefix (`-` for none). A held tool
# is pinned at the release another pin binds (the hold says which).
readonly WATCHED_TOOLS="\
cargo-fuzz	rust-fuzz/cargo-fuzz	-	-
Trivy	aquasecurity/trivy	-	-
cargo-auditable	rust-secure-code/cargo-auditable	-	the newest release the pinned taiki-e/install-action manifest carries
cargo-cyclonedx	CycloneDX/cyclonedx-rust-cargo	cargo-cyclonedx-	the newest release the pinned taiki-e/install-action manifest carries
syft	anchore/syft	-	the newest release the pinned taiki-e/install-action manifest carries
cargo-deny	EmbarkStudios/cargo-deny	-	the newest release the pinned taiki-e/install-action manifest carries"

# release_pins: one "label<TAB>repository<TAB>pinned<TAB>hold<TAB>prefix"
# record per pin read against a GitHub release, the CI tools first.
release_pins() {
  local name repo version hold prefix
  while IFS=$'\t' read -r name repo version; do
    printf '%s\t%s\t%s\t-\t-\n' "$name" "$repo" "$version"
  done < <(ci_tools)
  while IFS=$'\t' read -r name repo hold; do
    printf '%s\t%s\t%s\t%s\t-\n' "$name" "$repo" "$(matrix_pin "$name")" "$hold"
  done <<< "$WATCHED_DOCS"
  while IFS=$'\t' read -r name repo prefix hold; do
    printf '%s\t%s\t%s\t%s\t%s\n' "$name" "$repo" "$(matrix_pin "$name")" "$hold" "$prefix"
  done <<< "$WATCHED_TOOLS"
}

# newest_release_tag REPOSITORY: the tag of the newest release of
# REPOSITORY, from the API, or, where the API refuses the read (an
# organisation with an IP allow list answers 403 to the workflow's token),
# from the redirect github.com serves for /releases/latest.
newest_release_tag() {
  local repo="$1" tag location
  if tag="$(gh api "repos/$repo/releases/latest" --jq '.tag_name' 2>&1)"; then
    printf '%s\n' "$tag"
    return 0
  fi
  location="$(curl --proto "$HTTPS_ONLY" --silent --show-error --head --user-agent "$REGISTRY_UA" \
    "https://github.com/$repo/releases/latest" | tr -d '\r' \
    | awk 'tolower($1) == "location:" { print $2; exit }')" || {
    printf '%s\n' "$tag"
    return 1
  }
  case "$location" in
    "https://github.com/$repo/releases/tag/"?*) printf '%s\n' "${location##*/releases/tag/}" ;;
    *)
      printf '%s\n' "$tag"
      return 1
      ;;
  esac
}

stale=0
unreadable=0
while IFS=$'\t' read -r label repo pinned hold prefix; do
  [[ -n "$label" ]] || continue

  if [[ -z "$pinned" ]]; then
    printf 'UNREADABLE %s: no pin in %s or %s\n' "$label" "$CI" "$MATRIX"
    unreadable=1
    continue
  fi

  if [[ "$prefix" != "-" ]]; then
    if ! tags="$(gh api --paginate "repos/$repo/releases" \
      --jq '.[] | select(.draft | not) | select(.prerelease | not) | .tag_name' 2>&1)"; then
      printf 'UNREADABLE %s: could not read the releases of %s (%s)\n' "$label" "$repo" "$tags"
      unreadable=1
      continue
    fi
    latest="$(sed -nE "s/^${prefix}v?([0-9]+(\.[0-9]+)+)$/\1/p" <<< "$tags" | newest_version "$pinned")"
    tag="${prefix}${latest}"
    if [[ -z "$latest" ]]; then
      printf 'UNREADABLE %s: %s has no release tagged %sX.Y.Z\n' "$label" "$repo" "$prefix"
      unreadable=1
      continue
    fi
  elif ! tag="$(newest_release_tag "$repo")"; then
    printf 'UNREADABLE %s: could not read the newest release of %s (%s)\n' "$label" "$repo" "$tag"
    unreadable=1
    continue
  else
    # A tag may lead with the repository's name: lychee tags its releases
    # lychee-vX.Y.Z. A `v` is dropped only before a digit, so a tag such as
    # version_133 stays whole.
    latest="${tag#"${repo##*/}"-}"
    [[ ! "$latest" =~ ^v[0-9] ]] || latest="${latest#v}"
  fi

  if [[ "$pinned" = "$latest" ]]; then
    printf 'current    %s %s (%s)\n' "$label" "$pinned" "$repo"
  elif [[ "$hold" != "-" ]]; then
    printf 'held       %s: pinned %s, newest upstream release %s, held at %s\n' \
      "$label" "$pinned" "$latest" "$hold"
  else
    printf 'STALE      %s: pinned %s, newest upstream release %s (https://github.com/%s/releases/tag/%s)\n' \
      "$label" "$pinned" "$latest" "$repo" "$tag"
    stale=1
  fi
done < <(release_pins)

# The fuzz lane's nightly, against the date of the newest nightly.
pinned="$(matrix_pin "$NIGHTLY_ROW")"
if ! [[ "$pinned" =~ ^nightly-[0-9]{4}-[0-9]{2}-[0-9]{2}$ ]]; then
  printf 'UNREADABLE %s: no nightly-YYYY-MM-DD pin in %s\n' "$NIGHTLY_ROW" "$MATRIX"
  unreadable=1
elif ! newest="$(curl --proto "$HTTPS_ONLY" --fail --silent --show-error --user-agent "$REGISTRY_UA" "$NIGHTLY_MANIFEST" \
  | manifest_date)" || [[ -z "$newest" ]]; then
  printf 'UNREADABLE %s: could not read the date of %s\n' "$NIGHTLY_ROW" "$NIGHTLY_MANIFEST"
  unreadable=1
else
  behind=$(( $(day_number "$newest") - $(day_number "${pinned#nightly-}") ))
  if [[ "$behind" -le "$NIGHTLY_MAX_DAYS" ]]; then
    printf 'current    %s %s (newest nightly-%s, %s days newer)\n' "$NIGHTLY_ROW" "$pinned" "$newest" "$behind"
  else
    printf 'STALE      %s: pinned %s, newest nightly-%s is %s days newer, past one release cycle\n' \
      "$NIGHTLY_ROW" "$pinned" "$newest" "$behind"
    stale=1
  fi
fi

# The commit-pinned corpora, each against the head of its branch.
while IFS=$'\t' read -r label repo branch; do
  [[ -n "$label" ]] || continue

  pinned="$(matrix_first "$label" '[0-9a-f]{40}')"
  if [[ -z "$pinned" ]]; then
    printf 'UNREADABLE %s: no commit pin in %s\n' "$label" "$MATRIX"
    unreadable=1
    continue
  fi

  if ! head="$(gh api "repos/$repo/commits/$branch" --jq '.sha' 2>&1)"; then
    printf 'UNREADABLE %s: could not read the head of %s %s (%s)\n' "$label" "$repo" "$branch" "$head"
    unreadable=1
    continue
  fi

  if [[ "$pinned" = "$head" ]]; then
    printf 'current    %s %s (%s %s)\n' "$label" "$pinned" "$repo" "$branch"
  else
    printf 'STALE      %s: pinned %s, newest commit on %s %s (https://github.com/%s/commit/%s)\n' \
      "$label" "$pinned" "$branch" "$head" "$repo" "$head"
    stale=1
  fi
done <<< "$WATCHED_COMMITS"

# The tag-pinned corpora, each against the newest tag of its shape.
while IFS=$'\t' read -r label repo prefix hold; do
  [[ -n "$label" ]] || continue
  [[ "$prefix" != "-" ]] || prefix=""

  pinned_tag="$(matrix_cell_token "$label" tag)"
  pinned="${pinned_tag#"$prefix"}"
  if [[ -z "$pinned_tag" || "$pinned" = "$pinned_tag" && -n "$prefix" ]] \
    || ! [[ "$pinned" =~ ^[0-9]+(\.[0-9]+)*$ ]]; then
    printf 'UNREADABLE %s: no %sX.Y tag pin in %s\n' "$label" "$prefix" "$MATRIX"
    unreadable=1
    continue
  fi

  if ! tags="$(gh api --paginate "repos/$repo/tags" --jq '.[].name' 2>&1)"; then
    printf 'UNREADABLE %s: could not read the tags of %s (%s)\n' "$label" "$repo" "$tags"
    unreadable=1
    continue
  fi
  latest="$(sed -nE "s/^$prefix([0-9]+(\.[0-9]+)+)$/\1/p" <<< "$tags" | newest_version "$pinned")"
  if [[ -z "$latest" ]]; then
    printf 'UNREADABLE %s: %s has no %sX.Y tag\n' "$label" "$repo" "$prefix"
    unreadable=1
  elif [[ "$pinned" = "$latest" ]]; then
    printf 'current    %s %s (%s)\n' "$label" "$pinned_tag" "$repo"
  elif [[ "$hold" != "-" ]]; then
    printf 'held       %s: pinned %s, newest release tag %s%s, held at %s\n' \
      "$label" "$pinned_tag" "$prefix" "$latest" "$hold"
  else
    printf 'STALE      %s: pinned %s, newest release tag %s%s (https://github.com/%s/tree/%s%s)\n' \
      "$label" "$pinned_tag" "$prefix" "$latest" "$repo" "$prefix" "$latest"
    stale=1
  fi
done <<< "$WATCHED_TAGS"

# The FHIR packages and the guides they publish, each against its registry
# entry.
while IFS=$'\t' read -r label package hold; do
  [[ -n "$label" ]] || continue

  pinned="$(matrix_package_version "$label" "$package")"
  if [[ -z "$pinned" ]]; then
    printf 'UNREADABLE %s: no version of %s in %s\n' "$label" "$package" "$MATRIX"
    unreadable=1
    continue
  fi

  if ! versions="$(curl --proto "$HTTPS_ONLY" --fail --silent --show-error --user-agent "$REGISTRY_UA" "$FHIR_REGISTRY/$package" \
    | jq --raw-output --exit-status '.versions | keys[]' 2>&1)"; then
    printf 'UNREADABLE %s: could not read the registry entry of %s (%s)\n' "$label" "$package" "$versions"
    unreadable=1
    continue
  fi
  latest="$(newest_version "$pinned" <<< "$versions")"
  if [[ -z "$latest" ]]; then
    printf 'UNREADABLE %s: the registry entry of %s lists no version of the shape of %s\n' "$label" "$package" "$pinned"
    unreadable=1
  elif [[ "$pinned" = "$latest" ]]; then
    printf 'current    %s %s %s (%s/%s)\n' "$label" "$package" "$pinned" "$FHIR_REGISTRY" "$package"
  elif [[ "$hold" != "-" ]]; then
    printf 'held       %s: %s pinned %s, newest release %s, held at %s\n' \
      "$label" "$package" "$pinned" "$latest" "$hold"
  else
    printf 'STALE      %s: %s pinned %s, newest release %s (%s/%s)\n' \
      "$label" "$package" "$pinned" "$latest" "$FHIR_REGISTRY" "$package"
    stale=1
  fi
done <<< "$WATCHED_PACKAGES"

# The documents at unversioned URLs, each against the bytes served now.
while IFS=$'\t' read -r label url; do
  [[ -n "$label" ]] || continue

  pinned="$(matrix_first "$label" '[0-9a-f]{64}')"
  if [[ -z "$pinned" ]]; then
    printf 'UNREADABLE %s: no sha256 pin in %s\n' "$label" "$MATRIX"
    unreadable=1
    continue
  fi

  if ! served="$(curl --proto "$HTTPS_ONLY" --proto-redir "$HTTPS_ONLY" --fail --silent --show-error --location --user-agent "$REGISTRY_UA" "$url" \
    | shasum -a 256 | cut -d' ' -f1)" || ! [[ "$served" =~ ^[0-9a-f]{64}$ ]]; then
    printf 'UNREADABLE %s: could not read %s\n' "$label" "$url"
    unreadable=1
    continue
  fi
  if [[ "$pinned" = "$served" ]]; then
    printf 'current    %s sha256 %s (%s)\n' "$label" "$pinned" "$url"
  else
    printf 'STALE      %s: pinned sha256 %s, %s now serves %s, a new revision or an edit\n' \
      "$label" "$pinned" "$url" "$served"
    stale=1
  fi
done <<< "$WATCHED_DOCUMENTS"

# The RFCs, each against what the RFC Editor records as obsoleting it.
while IFS=$'\t' read -r label _; do
  [[ "$label" =~ ^IETF\ RFC\ ([0-9]+)$ ]] || continue
  number="${BASH_REMATCH[1]}"
  if ! obsoleted="$(curl --proto "$HTTPS_ONLY" --fail --silent --show-error --user-agent "$REGISTRY_UA" "$RFC_INDEX/rfc$number.json" \
    | jq --raw-output --exit-status '.obsoleted_by | join(", ")' 2>&1)"; then
    printf 'UNREADABLE %s: could not read the RFC Editor record %s/rfc%s.json (%s)\n' \
      "$label" "$RFC_INDEX" "$number" "$obsoleted"
    unreadable=1
  elif [[ -z "$obsoleted" ]]; then
    printf 'current    %s, obsoleted by none (%s/rfc%s.json)\n' "$label" "$RFC_INDEX" "$number"
  else
    printf 'STALE      %s: obsoleted by %s (%s/rfc%s.json)\n' "$label" "$obsoleted" "$RFC_INDEX" "$number"
    stale=1
  fi
done < <(corpus_rows "$MATRIX")

# The dated W3C publications, each against the newest version of its
# specification.
while IFS=$'\t' read -r label shortname hold lag; do
  [[ -n "$label" ]] || continue

  pinned="$(matrix_first "$label" 'https://www\.w3\.org/TR/[^ ,;]+')"
  if [[ -z "$pinned" ]]; then
    printf 'UNREADABLE %s: no W3C publication URL in %s\n' "$label" "$MATRIX"
    unreadable=1
    continue
  fi

  if ! latest="$(curl --proto "$HTTPS_ONLY" --proto-redir "$HTTPS_ONLY" --fail --silent --show-error --location --user-agent "$REGISTRY_UA" \
    --header 'Accept: application/json' "$W3C_API/$shortname/versions/latest" \
    | jq --raw-output --exit-status '.uri' 2>&1)"; then
    printf 'UNREADABLE %s: could not read the newest version of %s from %s (%s)\n' \
      "$label" "$shortname" "$W3C_API" "$latest"
    unreadable=1
  else
    verdict="$(w3c_verdict "$pinned" "$latest" "$hold" "$lag")"
    case "$verdict" in
      current) printf 'current    %s %s\n' "$label" "$pinned" ;;
      held) printf 'held       %s: pinned %s, newest version %s, held at %s\n' "$label" "$pinned" "$latest" "$hold" ;;
      lagging\ *)
        printf 'current    %s %s (newest version %s, %s days newer, within the lag of %s days)\n' \
          "$label" "$pinned" "$latest" "${verdict#lagging }" "$lag"
        ;;
      *)
        printf 'STALE      %s: pinned %s, newest version %s\n' "$label" "$pinned" "$latest"
        stale=1
        ;;
    esac
  fi
done <<< "$WATCHED_W3C"

# A corpus row with no reader and no recorded reason is a pin nobody reads.
while IFS= read -r label; do
  [[ -n "$label" ]] || continue
  printf 'UNREADABLE %s: no freshness reader, and its vendor script is not in UNWATCHED_SCRIPTS\n' "$label"
  unreadable=1
done < <(unwatched_rows "$MATRIX")

# The container images of the matrix, each against the registry that serves
# it.
images="$(matrix_images)"
if [[ -z "$images" ]]; then
  printf 'UNREADABLE container images: no image row in %s\n' "$MATRIX"
  unreadable=1
fi
while IFS=$'\t' read -r label repository tag; do
  [[ -n "$label" ]] || continue
  # A tag that names no version moves with every rebuild of the image, so the
  # pin is its digest, read against the digest the tag resolves to now.
  if ! [[ "$tag" =~ ^[0-9] ]]; then
    pinned="$(matrix_first "$label" 'sha256:[0-9a-f]{64}')"
    if ! now="$(registry_digest "$repository" "$tag")"; then
      printf 'UNREADABLE %s: could not read the digest of %s:%s\n' "$label" "$repository" "$tag"
      unreadable=1
    elif [[ "$now" = "$pinned" ]]; then
      printf 'current    %s %s:%s@%s\n' "$label" "$repository" "$tag" "$pinned"
    else
      printf 'STALE      %s: %s:%s pinned %s, the tag resolves to %s now\n' \
        "$label" "$repository" "$tag" "$pinned" "$now"
      stale=1
    fi
    continue
  fi
  if ! tags="$(registry_tags "$repository")"; then
    printf 'UNREADABLE %s: could not read the tags of %s\n' "$label" "$repository"
    unreadable=1
    continue
  fi

  held="$(awk -F'\t' -v want="$label" '$1 == want { print $2; exit }' <<< "$HELD_LINES")"
  if awk -F'\t' -v want="$label" '$1 == want { found = 1 } END { exit !found }' <<< "$STABLE_EVEN_MINOR"; then
    tags="$(even_minor <<< "$tags")"
  fi
  newest="$(newest_release "$tag" <<< "$tags")"
  compared="$newest"
  scope="newest stable tag"
  if [[ -n "$held" ]]; then
    compared="$(newest_release "$tag" "${tag%%[!0-9]*}" <<< "$tags")"
    scope="newest stable tag of the ${tag%%[!0-9]*} line, held for $held"
  fi
  if [[ -z "$compared" ]]; then
    printf 'UNREADABLE %s: %s has no stable tag of the shape of %s\n' "$label" "$repository" "$tag"
    unreadable=1
    continue
  fi

  later=""
  [[ "$newest" = "$compared" ]] || later="; newest stable tag of any line $newest"
  if [[ "$compared" = "$tag" ]]; then
    printf 'current    %s %s:%s%s\n' "$label" "$repository" "$tag" "$later"
  else
    printf 'STALE      %s: %s pinned %s, %s %s%s\n' \
      "$label" "$repository" "$tag" "$scope" "$compared" "$later"
    stale=1
  fi
done <<< "$images"

# The Chrome for Testing release, against the newest Stable one.
pinned="$(chrome_pin)"
if [[ -z "$pinned" ]]; then
  printf 'UNREADABLE %s: no pin row in %s\n' "$CHROME_LABEL" "$MATRIX"
  unreadable=1
elif ! latest="$(curl --proto "$HTTPS_ONLY" --proto-redir "$HTTPS_ONLY" --tlsv1.2 -fsSL "$CHROME_FEED" | chrome_stable 2>&1)"; then
  printf 'UNREADABLE %s: could not read the newest Stable release from %s (%s)\n' \
    "$CHROME_LABEL" "$CHROME_FEED" "$latest"
  unreadable=1
elif [[ "$pinned" = "$latest" ]]; then
  printf 'current    %s %s (%s)\n' "$CHROME_LABEL" "$pinned" "$CHROME_FEED"
else
  printf 'STALE      %s: pinned %s, newest Stable release %s (%s)\n' \
    "$CHROME_LABEL" "$pinned" "$latest" "$CHROME_FEED"
  stale=1
fi

# Each family script pinned in docs/VERSIONS.md, against the newest commit of
# its master for that path (scripts/checks/family-scripts.sh --stale).
family_code=0
family_out="$(bash scripts/checks/family-scripts.sh --stale)" || family_code=$?
[[ -z "$family_out" ]] || printf '%s\n' "$family_out"
case "$family_code" in
  0) ;;
  1) stale=1 ;;
  *) unreadable=1 ;;
esac

[[ "$unreadable" -eq 0 ]] || exit 2
exit "$stale"
