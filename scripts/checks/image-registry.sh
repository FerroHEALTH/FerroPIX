#!/usr/bin/env bash
# SPDX-FileCopyrightText: Cadasto B.V.
# SPDX-License-Identifier: BUSL-1.1
# Image-registry guard: no container image the testkit, CI, the kind lane or
# the quickstart pulls names Docker Hub, and every image of the family GHCR
# mirror they name is pinned by tag and digest (#1058). A Docker Hub pull
# broke CI mid-download on 2026-12-11, so each such image is pulled from
# ghcr.io/ferrohealth/mirror, which the FerroHEALTH/mirror repository fills
# by digest. No specification governs this: our own design, after
# FerroTASK's guard.
#
# It reads the tracked workflows and composite actions under .github/, every
# tracked compose file, the kind lane's manifests under deploy/helm/ci/, and
# the tracked Rust under tools/, crates/ and app/:
#
#   YAML  an `image:` value, a `uses: docker://` step, a `docker pull`
#         argument and every reference pinned by `@sha256:`
#   Rust  a `repository: "..."` field and a `GenericImage::new("...")`
#
# A reference names Docker Hub when its first path component is no registry
# host (no `.` or `:`, not `localhost`) or is a Docker Hub host. A reference
# under ghcr.io/ferrohealth/mirror, written whole in a workflow or as the
# `repository`, `tag` and `digest` of a testkit `PinnedImage`, must carry a
# tag and a full sha256 digest, and GHCR must hold the digest and serve the
# tag at it: the guard reads both manifests with an anonymous pull token,
# compares each Docker-Content-Digest, and fails when ghcr.io cannot be
# read. A reference under a product's own
# `ghcr.io/ferrohealth/<name>-mirror` is refused: the family mirror is the
# one mirror. An `image:` built from a `${{ }}` expression is not read.
#
#   scripts/checks/image-registry.sh              the checkout
#   scripts/checks/image-registry.sh --root DIR   another checkout
#   scripts/checks/image-registry.sh --self-test
#
# Needs curl and jq. Exit 0 when clean, 1 naming each finding by file and
# line (an unreadable ghcr.io included), 2 on a usage error.

set -euo pipefail

readonly MIRROR='ghcr.io/ferrohealth/mirror/'
readonly PINNED='^ghcr\.io/ferrohealth/mirror/[a-z0-9][a-z0-9._/-]*:[A-Za-z0-9_][A-Za-z0-9_.-]*@sha256:[0-9a-f]{64}$'
readonly PRODUCT_MIRROR='^ghcr\.io/ferrohealth/[a-z0-9-]+-mirror/'
readonly MANIFEST_TYPES='application/vnd.oci.image.index.v1+json, application/vnd.docker.distribution.manifest.list.v2+json, application/vnd.oci.image.manifest.v1+json, application/vnd.docker.distribution.manifest.v2+json'

self="${BASH_SOURCE[0]}"

# Whether the reference $1 (tag and digest allowed) names Docker Hub.
on_docker_hub() {
  local ref="${1%%@*}" first
  [[ "$ref" == */* ]] || return 0
  first="${ref%%/*}"
  case "$first" in
    docker.io | index.docker.io | registry-1.docker.io | registry.hub.docker.com) return 0 ;;
    localhost) return 1 ;;
  esac
  [[ "$first" == *.* || "$first" == *:* ]] && return 1
  return 0
}

# Prints `file<TAB>line<TAB>reference` for every image reference of the
# workflow or action $2 under the checkout $1.
workflow_refs() {
  local root="$1" file="$2"
  awk -v file="$file" '
    { line = $0; sub(/[[:space:]]#.*$/, "", line) }
    line ~ /^[[:space:]]*-?[[:space:]]*image:[[:space:]]*[^[:space:]]/ {
      v = line; sub(/^[^:]*image:[[:space:]]*/, "", v); gsub(/["\047[:space:]]/, "", v)
      if (v != "" && v !~ /\$\{\{/) print file "\t" NR "\t" v
    }
    line ~ /uses:[[:space:]]*["\047]?docker:\/\// {
      v = line; sub(/^.*docker:\/\//, "", v); gsub(/["\047[:space:]]/, "", v); print file "\t" NR "\t" v
    }
    line ~ /docker[[:space:]]+pull[[:space:]]/ {
      v = line; sub(/^.*docker[[:space:]]+pull[[:space:]]+/, "", v)
      n = split(v, w, /[[:space:]]+/)
      for (i = 1; i <= n; i++) if (w[i] !~ /^-/) { gsub(/["\047]/, "", w[i]); if (w[i] !~ /^\$/) print file "\t" NR "\t" w[i]; break }
    }
    {
      rest = line
      while (match(rest, /[A-Za-z0-9][A-Za-z0-9._\/:-]*@sha256:[0-9a-f]+/)) {
        v = substr(rest, RSTART, RLENGTH); rest = substr(rest, RSTART + RLENGTH)
        if (v !~ /^(image|docker):/) print file "\t" NR "\t" v
      }
    }
  ' "$root/$file" | sort -u
}

# Prints `file<TAB>line<TAB>reference` for every repository the Rust file $2
# under the checkout $1 names. A `PinnedImage` on the family mirror is
# printed once, as its whole `repository:tag@digest`, or as its bare
# repository when the struct ends before its digest.
rust_refs() {
  local root="$1" file="$2"
  awk -v file="$file" -v mirror="$MIRROR" '
    function str(s) { sub(/^[^"]*"/, "", s); sub(/".*$/, "", s); return s }
    /GenericImage::new\("[^"]*",/ { v = $0; sub(/^.*GenericImage::new\(/, "", v); print file "\t" NR "\t" str(v) }
    /^[[:space:]]*repository:[[:space:]]*"/ {
      repo = str($0); at = NR; tag = ""
      if (index(repo, mirror) != 1) { print file "\t" NR "\t" repo; repo = "" }
      next
    }
    repo != "" && /^[[:space:]]*tag:[[:space:]]*"/ { tag = str($0); next }
    repo != "" && /^[[:space:]]*digest:[[:space:]]*"/ { print file "\t" at "\t" repo ":" tag "@" str($0); repo = ""; next }
    repo != "" && /^[[:space:]]*}/ { print file "\t" at "\t" repo; repo = "" }
  ' "$root/$file"
}

# Prints the digest GHCR serves for the manifest $2 (a tag or a digest) of
# the repository ghcr.io/$1, nothing when GHCR holds no such manifest or
# refuses an anonymous pull of the repository, and fails when ghcr.io cannot
# be read.
ghcr_digest() {
  local repo="$1" ref="$2" out status token
  out="$(curl -sS --max-time 20 --retry 2 -w '\n%{http_code}' \
    "https://ghcr.io/token?scope=repository:$repo:pull")" || return 1
  status="${out##*$'\n'}"
  case "$status" in
    200) token="$(jq -er .token <<<"${out%$'\n'*}")" || return 1 ;;
    401 | 403) return 0 ;;
    *) return 1 ;;
  esac
  out="$(curl -sS --max-time 20 --retry 2 -I -H "Authorization: Bearer $token" \
    -H "Accept: $MANIFEST_TYPES" "https://ghcr.io/v2/$repo/manifests/$ref")" || return 1
  status="$(tr -d '\r' <<<"$out" | awk '/^HTTP\// { s = $2 } END { print s }')"
  case "$status" in
    200) tr -d '\r' <<<"$out" | awk 'tolower($1) == "docker-content-digest:" { print $2 }' ;;
    404) return 0 ;;
    *) return 1 ;;
  esac
}

# Prints a finding when GHCR does not hold the digest of the pinned family
# mirror reference $3, found at $1:$2, or serves its tag at another digest.
held_on_ghcr() {
  local file="$1" line="$2" ref="$3" name tag digest repo by_digest by_tag
  name="${ref%@*}"
  digest="${ref##*@}"
  tag="${name##*:}"
  repo="${name%:*}"
  repo="${repo#ghcr.io/}"
  if ! by_digest="$(ghcr_digest "$repo" "$digest")" || ! by_tag="$(ghcr_digest "$repo" "$tag")"; then
    printf '%s:%s\tcould not be read from ghcr.io: %s\n' "$file" "$line" "$ref"
  elif [[ "$by_digest" != "$digest" ]]; then
    printf '%s:%s\tnames a digest the family mirror does not hold: %s\n' "$file" "$line" "$ref"
  elif [[ "$by_tag" != "$digest" ]]; then
    printf '%s:%s\tnames a tag the family mirror serves at %s, not its digest: %s\n' "$file" "$line" "${by_tag:-no manifest}" "$ref"
  fi
}

# Lists every finding over the checkout at $1.
scan() {
  local root="$1" file line ref refs
  refs="$({
    git -C "$root" ls-files -- '.github/workflows/*.yml' '.github/workflows/*.yaml' \
      '.github/actions/*.yml' '.github/actions/*.yaml' \
      ':(glob)**/compose*.yml' ':(glob)**/compose*.yaml' \
      ':(glob)**/docker-compose*.yml' ':(glob)**/docker-compose*.yaml' \
      'deploy/helm/ci/*.yml' 'deploy/helm/ci/*.yaml' |
      while IFS= read -r file; do workflow_refs "$root" "$file"; done
    git -C "$root" ls-files -- 'tools/*.rs' 'crates/*.rs' 'app/*.rs' |
      while IFS= read -r file; do rust_refs "$root" "$file"; done
  })"
  # Each pinned family mirror reference is read from GHCR once, at the first
  # place that names it.
  while IFS="$(printf '\t')" read -r file line ref; do
    if [[ "$ref" =~ $PINNED ]]; then printf '%s\t%s\t%s\n' "$ref" "$file" "$line"; fi
  done <<<"$refs" | sort -s -t "$(printf '\t')" -k1,1 -u |
    while IFS="$(printf '\t')" read -r ref file line; do held_on_ghcr "$file" "$line" "$ref"; done
  while IFS="$(printf '\t')" read -r file line ref; do
    [[ -n "$ref" ]] || continue
    if on_docker_hub "$ref"; then
      printf '%s:%s\tnames Docker Hub: %s\n' "$file" "$line" "$ref"
    elif [[ "$ref" =~ $PRODUCT_MIRROR ]]; then
      printf '%s:%s\tnames a product mirror, not the family mirror: %s\n' "$file" "$line" "$ref"
    elif [[ "$ref" == "$MIRROR"* && ! "$ref" =~ $PINNED ]]; then
      printf '%s:%s\tis a family mirror image not pinned by tag and digest: %s\n' "$file" "$line" "$ref"
    fi
  done <<<"$refs"
}

check() {
  local root="$1" found
  found="$(scan "$root")"
  if [[ -n "$found" ]]; then
    echo "image-registry: a container image the testkit, CI, the kind lane or the quickstart pulls is not on the family GHCR mirror, pinned:" >&2
    printf '%s\n' "$found" | tr '\t' ' ' | sed 's/^/  /' >&2
    echo "add its Docker Hub source to the FerroHEALTH/mirror repository, let its merge publish it," >&2
    echo "and pull ghcr.io/ferrohealth/mirror/<path>:<tag>@<digest> (docs/VERSIONS.md)." >&2
    return 1
  fi
  echo "image-registry: OK, no testkit, workflow, compose or kind image names Docker Hub, and every family mirror image is pinned by tag and digest and served by GHCR."
}

self_test() {
  local work tree failed=0 n=0 d1 d2 d3
  work="$(mktemp -d)"
  trap 'rm -rf "$work"' RETURN
  d1="sha256:$(printf '1%.0s' $(seq 1 64))"
  d2="sha256:$(printf '2%.0s' $(seq 1 64))"
  d3="sha256:$(printf '3%.0s' $(seq 1 64))"
  # A stub curl answers from $work/ghcr, one "repository<TAB>tag or
  # digest<TAB>digest" line per manifest GHCR serves; a repository with no
  # line refuses the pull token, and STUB_OFFLINE makes every read fail.
  mkdir -p "$work/bin"
  cat >"$work/bin/curl" <<'STUB'
#!/usr/bin/env bash
if [[ -n "${STUB_OFFLINE:-}" ]]; then
  echo "curl: (6) Could not resolve host: ghcr.io" >&2
  exit 6
fi
url="${*: -1}"
case "$url" in
  https://ghcr.io/token\?scope=repository:*)
    repo="${url#*repository:}"
    repo="${repo%:pull}"
    if cut -f1 "$STUB_GHCR" | grep -qxF -- "$repo"; then printf '{"token":"t"}\n200'; else printf '{"errors":[]}\n403'; fi
    ;;
  https://ghcr.io/v2/*/manifests/*)
    rest="${url#https://ghcr.io/v2/}"
    digest="$(awk -F'\t' -v r="${rest%/manifests/*}" -v m="${rest##*/manifests/}" '$1 == r && $2 == m { print $3 }' "$STUB_GHCR")"
    if [[ -n "$digest" ]]; then printf 'HTTP/2 200\r\ndocker-content-digest: %s\r\n\r\n' "$digest"; else printf 'HTTP/2 404\r\n\r\n'; fi
    ;;
  *) exit 2 ;;
esac
STUB
  chmod +x "$work/bin/curl"
  printf '%s\t%s\t%s\n' \
    ferrohealth/mirror/postgres 19.0 "$d1" ferrohealth/mirror/postgres "$d1" "$d1" \
    ferrohealth/mirror/postgres 18.7 "$d2" ferrohealth/mirror/postgres "$d2" "$d2" \
    ferrohealth/mirror/rhysd/actionlint 1 "$d1" ferrohealth/mirror/rhysd/actionlint "$d1" "$d1" >"$work/ghcr"
  tree="$work/repo"
  reset() {
    rm -rf "$tree"
    mkdir -p "$tree/.github/workflows" "$tree/.github/actions/a" "$tree/tools/kit/src"
    git init -q "$tree"
    printf 'jobs:\n  a:\n    steps:\n      - run: echo ok\n' >"$tree/.github/workflows/ci.yml"
    printf 'pub const P: PinnedImage = PinnedImage {\n    repository: "%spostgres",\n    tag: "19.0",\n    digest: "%s",\n};\n' "$MIRROR" "$d1" >"$tree/tools/kit/src/c.rs"
  }
  add() {
    git -C "$tree" add -A
  }
  # expect WANT NAME [NEEDLE]: the guard over the fixture exits WANT, and a
  # refusal names NEEDLE.
  expect() {
    local want="$1" name="$2" needle="${3:-}" status=0
    n=$((n + 1))
    add
    PATH="$work/bin:$PATH" STUB_GHCR="$work/ghcr" bash "$self" --root "$tree" >/dev/null 2>"$work/err" || status=$?
    if [[ "$status" -ne "$want" ]]; then
      echo "image-registry: self-test failed: $name exited $status, wanted $want: $(cat "$work/err")" >&2
      failed=1
    elif [[ -n "$needle" ]] && ! grep -qF -- "$needle" "$work/err"; then
      echo "image-registry: self-test failed: $name did not name $needle: $(cat "$work/err")" >&2
      failed=1
    fi
  }

  reset
  # shellcheck disable=SC2016 # the ${{ }} expression is workflow text, never expanded here
  printf '    services:\n      db:\n        image: ghcr.io/ferrohealth/ferroehr-postgres:1@%s # pinned\n      - run: docker run --rm %srhysd/actionlint:1@%s\n      x:\n        image: ${{ needs.a.outputs.image }}\n      - uses: docker://ghcr.io/o/i:1\n      - run: docker pull localhost:5000/i:1\n' "$d1" "$MIRROR" "$d1" >>"$tree/.github/workflows/ci.yml"
  printf 'let i = GenericImage::new("quay.io/x/y", "1");\n' >>"$tree/tools/kit/src/c.rs"
  expect 0 "GHCR, quay, localhost, an expression and the mirror"

  reset
  printf '      - run: docker run --rm rhysd/actionlint:1@%s -color\n' "$d1" >>"$tree/.github/workflows/ci.yml"
  expect 1 "a pinned Docker Hub image on a docker run line" ".github/workflows/ci.yml:5 names Docker Hub: rhysd/actionlint:1@"
  reset
  printf '    services:\n      db:\n        image: "postgres:19"\n' >>"$tree/.github/workflows/ci.yml"
  expect 1 "an unpinned official image under image:" "names Docker Hub: postgres:19"
  reset
  printf '  using: composite\n  steps:\n    - uses: docker://docker.io/library/alpine:3\n' >"$tree/.github/actions/a/action.yml"
  expect 1 "a docker:// step on docker.io" ".github/actions/a/action.yml:3 names Docker Hub: docker.io/library/alpine:3"
  reset
  printf '      - run: docker pull --quiet versity/versitygw:v1\n' >>"$tree/.github/workflows/ci.yml"
  expect 1 "an unpinned docker pull" "names Docker Hub: versity/versitygw:v1"
  reset
  printf 'pub const V: PinnedImage = PinnedImage {\n    repository: "versity/versitygw",\n    tag: "v1",\n    digest: "%s",\n};\n' "$d1" >>"$tree/tools/kit/src/c.rs"
  expect 1 "a testkit repository on Docker Hub" "tools/kit/src/c.rs:7 names Docker Hub: versity/versitygw"
  reset
  printf 'let i = GenericImage::new("postgres", "19");\n' >>"$tree/tools/kit/src/c.rs"
  expect 1 "a GenericImage on Docker Hub" "names Docker Hub: postgres"
  reset
  printf 'assert_eq!(1, source.matches("GenericImage::new(").count());\n' >>"$tree/tools/kit/src/c.rs"
  expect 0 "a GenericImage::new( inside a string"
  reset
  printf 'pub const Q: PinnedImage = PinnedImage {\n    repository: "%spostgres",\n    tag: "18.7",\n    digest: "%s",\n};\n' "$MIRROR" "$d2" >>"$tree/tools/kit/src/c.rs"
  expect 0 "a second testkit mirror image pinned by tag and digest"
  reset
  printf 'pub const Q: PinnedImage = PinnedImage {\n    repository: "%spostgres",\n    tag: "19.0",\n    digest: "sha256:22",\n};\n' "$MIRROR" >>"$tree/tools/kit/src/c.rs"
  expect 1 "a testkit mirror image with a short digest" "tools/kit/src/c.rs:7 is a family mirror image not pinned by tag and digest: ${MIRROR}postgres:19.0@sha256:22"
  reset
  printf 'pub const Q: PinnedImage = PinnedImage {\n    repository: "%spostgres",\n    tag: "",\n    digest: "%s",\n};\n' "$MIRROR" "$d1" >>"$tree/tools/kit/src/c.rs"
  expect 1 "a testkit mirror image with no tag" "is a family mirror image not pinned by tag and digest: ${MIRROR}postgres:@$d1"
  reset
  printf 'pub const Q: Image = Image {\n    repository: "%spostgres",\n    tag: "19.0",\n};\n' "$MIRROR" >>"$tree/tools/kit/src/c.rs"
  expect 1 "a testkit mirror image with no digest" "tools/kit/src/c.rs:7 is a family mirror image not pinned by tag and digest: ${MIRROR}postgres"
  reset
  printf '    services:\n      db:\n        image: %spostgres:19.0\n' "$MIRROR" >>"$tree/.github/workflows/ci.yml"
  expect 1 "a workflow mirror image with no digest" "is a family mirror image not pinned by tag and digest: ${MIRROR}postgres:19.0"
  reset
  printf '      - run: docker run %spostgres@%s\n' "$MIRROR" "$d1" >>"$tree/.github/workflows/ci.yml"
  expect 1 "a workflow mirror image with no tag" "is a family mirror image not pinned by tag and digest: ${MIRROR}postgres@$d1"
  reset
  printf '      - run: docker run ghcr.io/ferrohealth/ferropix-mirror/postgres:19.0@%s\n' "$d1" >>"$tree/.github/workflows/ci.yml"
  expect 1 "a workflow image on a product mirror" "names a product mirror, not the family mirror: ghcr.io/ferrohealth/ferropix-mirror/postgres:19.0@"
  reset
  printf 'pub const Q: PinnedImage = PinnedImage {\n    repository: "ghcr.io/ferrohealth/ferrotask-mirror/postgres",\n    tag: "19.0",\n    digest: "%s",\n};\n' "$d1" >>"$tree/tools/kit/src/c.rs"
  expect 1 "a testkit repository on a product mirror" "names a product mirror, not the family mirror: ghcr.io/ferrohealth/ferrotask-mirror/postgres"
  reset
  printf 'services:\n  db:\n    image: postgres:19.0@%s\n' "$d1" >"$tree/compose.yaml"
  expect 1 "a Docker Hub image in a compose file" "compose.yaml:3 names Docker Hub: postgres:19.0@"
  reset
  printf 'services:\n  db:\n    image: %spostgres:19.0@%s\n' "$MIRROR" "$d1" >"$tree/compose.yaml"
  expect 0 "a compose file on the mirror"
  reset
  mkdir -p "$tree/deploy/helm/ci/kind"
  printf 'spec:\n  containers:\n    - name: db\n      image: postgres:19.0@%s\n' "$d1" >"$tree/deploy/helm/ci/kind/pg.yaml"
  expect 1 "a Docker Hub image in a kind manifest" "deploy/helm/ci/kind/pg.yaml:4 names Docker Hub: postgres:19.0@"
  reset
  mkdir -p "$tree/deploy/helm/ci/kind"
  printf 'spec:\n  containers:\n    - name: db\n      image: %spostgres:19.0@%s\n' "$MIRROR" "$d1" >"$tree/deploy/helm/ci/kind/pg.yaml"
  expect 0 "a kind manifest on the mirror"
  reset
  mkdir -p "$tree/deploy/helm/ci/kind"
  printf 'spec:\n  containers:\n    - name: db\n      image: %spostgres:19.0\n' "$MIRROR" >"$tree/deploy/helm/ci/kind/pg.yaml"
  expect 1 "a kind manifest mirror image with no digest" "deploy/helm/ci/kind/pg.yaml:4 is a family mirror image not pinned by tag and digest"
  reset
  printf 'pub const Q: PinnedImage = PinnedImage {\n    repository: "%spostgres",\n    tag: "19.0",\n    digest: "%s",\n};\n' "$MIRROR" "$d3" >>"$tree/tools/kit/src/c.rs"
  expect 1 "a testkit mirror image whose digest the mirror does not hold" "tools/kit/src/c.rs:7 names a digest the family mirror does not hold: ${MIRROR}postgres:19.0@$d3"
  reset
  printf '      - run: docker run %spostgres:18.6@%s\n' "$MIRROR" "$d2" >>"$tree/.github/workflows/ci.yml"
  expect 1 "a workflow mirror image whose tag the mirror does not hold" ".github/workflows/ci.yml:5 names a tag the family mirror serves at no manifest, not its digest: ${MIRROR}postgres:18.6@$d2"
  reset
  printf 'services:\n  db:\n    image: %spostgres:18.7@%s\n' "$MIRROR" "$d1" >"$tree/compose.yaml"
  expect 1 "a compose mirror image whose tag the mirror serves at another digest" "compose.yaml:3 names a tag the family mirror serves at $d2, not its digest: ${MIRROR}postgres:18.7@$d1"
  reset
  printf '      - run: docker run %snginx:1.30.9-alpine@%s\n' "$MIRROR" "$d1" >>"$tree/.github/workflows/ci.yml"
  expect 1 "a workflow mirror image of a package the mirror does not serve" "names a digest the family mirror does not hold: ${MIRROR}nginx:1.30.9-alpine@$d1"
  reset
  STUB_OFFLINE=1 expect 1 "a mirror image while ghcr.io cannot be read" "tools/kit/src/c.rs:2 could not be read from ghcr.io: ${MIRROR}postgres:19.0@$d1"

  if [[ "$failed" -ne 0 ]]; then
    exit 1
  fi
  echo "image-registry: self-test OK ($n cases: GHCR, other registries, localhost, expressions, a constructor named in a string and family mirror images pinned by tag and digest passed; Docker Hub refused under image:, docker://, docker run, docker pull, a compose file, a kind manifest, a testkit repository and a GenericImage; a family mirror image without a tag, without a digest or with a short digest refused in a workflow, the testkit and a kind manifest; a product mirror refused; against a stub GHCR, a digest the mirror does not hold, a tag it does not serve or serves at another digest and a package it does not serve refused, and an unreadable ghcr.io fails)."
}

root="$(cd "$(dirname "$self")/../.." && pwd)"
case "${1:-}" in
  "") check "$root" ;;
  --root)
    [[ $# -eq 2 ]] || { echo "usage: $0 [--root DIR | --self-test]" >&2; exit 2; }
    check "$2"
    ;;
  --self-test) self_test ;;
  *)
    echo "usage: $0 [--root DIR | --self-test]" >&2
    exit 2
    ;;
esac
