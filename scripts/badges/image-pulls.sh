#!/usr/bin/env bash
# SPDX-FileCopyrightText: Cadasto B.V.
# SPDX-License-Identifier: BUSL-1.1
#
# Writes the image pulls badge: a shields.io endpoint document holding the
# total downloads of a GHCR package, read from its package page.
#
#   scripts/badges/image-pulls.sh <owner> <repo> <package> <badge.json>
#   scripts/badges/image-pulls.sh --parse <page.html>   # print the count
#   scripts/badges/image-pulls.sh --self-test
#
# The GitHub Packages REST and GraphQL APIs carry no download count for a
# container package, so the page is the one source. A failed fetch or a page
# that no longer parses keeps the last good document and warns: the badge
# shows a stale count, never "inaccessible". It prints changed=1 to
# GITHUB_OUTPUT only when the message moved. No specification governs this:
# our own design, shared by the FerroHEALTH repositories.
set -euo pipefail

self="${BASH_SOURCE[0]}"

warn() {
  printf '::warning::image-pulls: %s\n' "$1" >&2
}

# The exact count of a package page on stdin: the title of the heading that
# follows "Total downloads", which GitHub abbreviates in its text.
parse() {
  tr -d '\n\r' |
    grep -oE 'Total downloads[[:space:]]*</span>[[:space:]]*<h3[^>]*title="[0-9,]+"' |
    head -n 1 | grep -oE 'title="[0-9,]+"' | tr -dc '0-9'
}

# The count in the shields.io metric style: 999, 1.2k, 12k, 1.2M.
metric() {
  awk -v n="$1" 'BEGIN {
    if (n < 1000) { printf "%d", n; exit }
    split("k M G", unit, " ")
    i = 0
    while (n >= 1000 && i < 3) { n = n / 1000; i++ }
    if (n < 10) { s = sprintf("%.1f", int(n * 10) / 10); sub(/\.0$/, "", s) }
    else { s = sprintf("%d", int(n)) }
    printf "%s%s", s, unit[i]
  }'
}

render() {
  jq -cn --arg message "$1" \
    '{schemaVersion: 1, label: "image pulls", message: $message, color: "blue", namedLogo: "github"}'
}

output() {
  if [[ -n "${GITHUB_OUTPUT:-}" ]]; then
    printf 'changed=%s\n' "$1" >>"$GITHUB_OUTPUT"
  fi
}

update() {
  local owner="$1" repo="$2" package="$3" badge="$4" page count message
  local url="https://github.com/$owner/$repo/pkgs/container/$package"
  page="$(mktemp)"
  trap 'rm -f "$page"' RETURN
  if ! curl --proto '=https' --tlsv1.2 -fsSL --connect-timeout 20 --max-time 120 \
    --retry 4 --retry-all-errors -o "$page" "$url"; then
    warn "could not read $url; $badge keeps its last count"
    output 0
    return 0
  fi
  count="$(parse <"$page")"
  if [[ ! "$count" =~ ^[0-9]+$ ]]; then
    warn "$url no longer shows a total download count; $badge keeps its last count"
    output 0
    return 0
  fi
  message="$(metric "$count")"
  if [[ -f "$badge" ]] && [[ "$(jq -r .message "$badge" 2>/dev/null)" == "$message" ]]; then
    printf 'image-pulls: %s downloads, %s already says %s\n' "$count" "$badge" "$message"
    output 0
    return 0
  fi
  mkdir -p "$(dirname "$badge")"
  render "$message" >"$badge"
  printf 'image-pulls: %s downloads, %s now says %s\n' "$count" "$badge" "$message"
  output 1
}

self_test() {
  local work failed=0 n=0 got
  work="$(mktemp -d)"
  trap 'rm -rf "$work"' RETURN
  expect() {
    n=$((n + 1))
    if [[ "$2" != "$3" ]]; then
      printf 'FAIL %s: got "%s", wanted "%s"\n' "$1" "$3" "$2" >&2
      failed=1
    fi
  }
  printf '%s\n' '<div><span class="d-block color-fg-muted text-small mb-1">Total downloads</span>' \
    '  <h3 title="12345">12.3K</h3></div>' >"$work/page.html"
  expect "the exact count of a page" 12345 "$(parse <"$work/page.html")"
  expect "a page with no count" "" "$(printf '<h3 title="9">9</h3>' | parse)"
  expect "under a thousand" 999 "$(metric 999)"
  expect "a round thousand" 1k "$(metric 1000)"
  expect "a thousand and some" 1.2k "$(metric 1250)"
  expect "tens of thousands" 12k "$(metric 12345)"
  expect "millions" 3.4M "$(metric 3456789)"

  mkdir -p "$work/bin"
  printf '#!/usr/bin/env bash\nexit 22\n' >"$work/bin/curl"
  chmod 0755 "$work/bin/curl"
  render 7 >"$work/badge.json"
  PATH="$work/bin:$PATH" GITHUB_OUTPUT="$work/out" bash "$self" o r p "$work/badge.json" 2>/dev/null
  expect "a failed fetch keeps the last count" 7 "$(jq -r .message "$work/badge.json")"
  expect "a failed fetch reports no change" changed=0 "$(cat "$work/out")"

  cat >"$work/bin/curl" <<EOF
#!/usr/bin/env bash
while [[ \$# -gt 0 ]]; do
  if [[ "\$1" == -o ]]; then cp "$work/page.html" "\$2"; shift; fi
  shift
done
EOF
  : >"$work/out"
  PATH="$work/bin:$PATH" GITHUB_OUTPUT="$work/out" bash "$self" o r p "$work/badge.json" >/dev/null
  expect "a new count is written" 12k "$(jq -r .message "$work/badge.json")"
  expect "a new count reports a change" changed=1 "$(cat "$work/out")"
  got="$(jq -r '[.schemaVersion, .label] | join(" ")' "$work/badge.json")"
  expect "the document is a shields.io endpoint" "1 image pulls" "$got"

  if [[ "$failed" -ne 0 ]]; then
    echo "image-pulls self-test: FAILED" >&2
    return 1
  fi
  echo "image-pulls self-test: OK ($n cases)"
}

case "${1:-}" in
  --self-test) self_test ;;
  --parse)
    [[ $# -eq 2 ]] || { echo "usage: $0 --parse <page.html>" >&2; exit 2; }
    parse <"$2"
    ;;
  *)
    [[ $# -eq 4 ]] || { echo "usage: $0 <owner> <repo> <package> <badge.json> | --parse <page.html> | --self-test" >&2; exit 2; }
    update "$@"
    ;;
esac
