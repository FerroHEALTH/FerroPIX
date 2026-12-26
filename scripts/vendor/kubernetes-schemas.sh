#!/usr/bin/env bash
# SPDX-FileCopyrightText: Cadasto B.V.
# SPDX-License-Identifier: BUSL-1.1
# scripts/vendor/kubernetes-schemas.sh
#
# Vendors the Kubernetes JSON schemas deploy/helm/validate.sh holds the
# chart's manifests to into deploy/helm/schemas/, for each Kubernetes version
# that script names, so a run of the check asks the network for nothing.
#
# The "Kubernetes JSON schemas" row of docs/VERSIONS.md pins the commit and
# the digest over the vendored files; the script fails before it touches the
# tree when the bytes differ. A kind the chart starts to render needs a line
# in `kinds`, and a version its change in validate.sh, then a run of this
# script with the digest it reports moved into the row.
#
# Redistribution: Apache-2.0 (LICENSE, vendored beside the files).
#
# Usage:
#   scripts/vendor/kubernetes-schemas.sh
#
# Requires: curl, shasum.

set -euo pipefail

root="$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)"
cd "$root"

# shellcheck source=scripts/vendor/lib/corpus.sh
# shellcheck disable=SC1091 # shellcheck is not run with -x; the library is checked on its own
. "$root/scripts/vendor/lib/corpus.sh"

corpus_require curl shasum

dest="deploy/helm/schemas"
# Each kind as upstream names its file: the kind, its group and its version.
kinds=(
  configmap-v1
  deployment-apps-v1
  networkpolicy-networking-v1
  poddisruptionbudget-policy-v1
  service-v1
  serviceaccount-v1
)
versions="$(sed -nE 's/^versions=\(([0-9. ]+)\)$/\1/p' deploy/helm/validate.sh)"
[ -n "$versions" ] || die "deploy/helm/validate.sh names no Kubernetes version"

pin="$(corpus_pin_cell "Kubernetes JSON schemas")"
repo="$(corpus_pin_repo "$pin")"
commit="$(corpus_pin_commit "$pin")"
want="$(corpus_pin_sha256 "$pin")"

tmp="$(mktemp -d)"
trap 'rm -rf "$tmp"' EXIT

# The whole repository is gigabytes, so each file is fetched on its own.
paths=(LICENSE)
for version in $versions; do
  for kind in "${kinds[@]}"; do
    paths+=("v$version-standalone-strict/$kind.json")
  done
done
say "fetching ${#paths[@]} files of $repo at $commit"
for path in "${paths[@]}"; do
  mkdir -p "$tmp/tree/$(dirname "$path")"
  corpus_download "https://raw.githubusercontent.com/$repo/$commit/$path" "$tmp/tree/$path" ||
    die "download of $path failed"
done
got="$(corpus_tree_digest "$tmp/tree")"
[ "$got" = "$want" ] || die "the files have tree digest $got, docs/VERSIONS.md pins $want"

cat > "$tmp/tree/PROVENANCE.md" << PROV
<!-- SPDX-FileCopyrightText: Cadasto B.V. -->
<!-- SPDX-License-Identifier: BUSL-1.1 -->

# Provenance: the Kubernetes JSON schemas

Vendored verbatim by \`scripts/vendor/kubernetes-schemas.sh\`. Never edit a
file here: change the pin in docs/VERSIONS.md and re-run the script. The
files keep their upstream terms and are not covered by the project's licence.

- Source: <https://github.com/$repo>, made from the OpenAPI document of each
  Kubernetes release
- Pin: commit \`$commit\`
- Kubernetes: $versions, the versions \`deploy/helm/validate.sh\` names
- Fetched: $(corpus_fetched)
- Upstream licence: the Apache License 2.0 (\`LICENSE\`)
- Layout: the upstream paths, unchanged; the kinds the chart renders
- Files: $(corpus_file_count "$tmp/tree")
- Tree digest (sha256 over the sorted per-file \`sha256  path\` listing,
  \`PROVENANCE.md\` excluded): \`$got\`
- Read by: \`deploy/helm/validate.sh\`, which checks the digest on every run
PROV
corpus_keep_fetched "$dest/PROVENANCE.md" "$tmp/tree/PROVENANCE.md"
rm -rf "$dest"
cp -R "$tmp/tree" "$dest"

say "done, tree digest $got"
