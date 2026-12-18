#!/usr/bin/env bash
# SPDX-FileCopyrightText: Cadasto B.V.
# SPDX-License-Identifier: BUSL-1.1
# The pin guard of FerroUI's agent kit, for every console
# (`app/<product>-console/`) of a product repository:
#   - every dependency, devDependency, optionalDependency and override of
#     the console's package.json is an exact version (`1.2.3`, `1.2.3-rc.1`
#     or an `npm:` alias to one), `@ferrohealth/ui` included;
#   - the console's Cargo.toml requires `laravel-rust` as `=X.Y.Z`, and
#     X.Y.Z is the version `.agents/skills/PROVENANCE.md` records, so the
#     framework skills move with the framework.
#
#   versions_guard.sh            Claude Code PostToolUse hook (Edit|Write):
#                                checks the console an edited package.json,
#                                Cargo.toml or skills PROVENANCE.md belongs to
#   versions_guard.sh --all      checks every console; CI runs this form
#
# Exit 2 (hook) or 1 (--all) names each finding. No specification governs
# the pins: our own design, after FerroUI's npm-publishing rule.

set -uo pipefail

findings=""

check_console() {
  local console="$1" root="$2"
  local pkg="$console/package.json" cargo="$console/Cargo.toml"
  local provenance="$root/.agents/skills/PROVENANCE.md"
  local exact='^(npm:(@[^/]+/)?[^@]+@)?[0-9]+\.[0-9]+\.[0-9]+(-[0-9A-Za-z.-]+)?$'
  if [[ -f "$pkg" ]]; then
    if ! jq -e . "$pkg" >/dev/null 2>&1; then
      findings+=$'\n'"  $pkg is not valid JSON"
    else
      findings+=$'\n'"$(jq -r --arg re "$exact" --arg pkg "$pkg" '
        [ (.dependencies // {}), (.devDependencies // {}), (.optionalDependencies // {}), (.overrides // {}) ]
        | add // {}
        | to_entries[]
        | select((.value | type) == "string")
        | select((.value | test($re)) | not)
        | "  \($pkg) \(.key): \"\(.value)\" is not an exact version"' "$pkg")"
    fi
  fi
  if [[ -f "$cargo" ]]; then
    local req want
    req="$(sed -nE 's/^[[:space:]]*laravel-rust[[:space:]]*=[[:space:]]*(\{[^}]*version[[:space:]]*=[[:space:]]*)?"([^"]+)".*/\2/p' "$cargo" | head -n 1)"
    if [[ -n "$req" ]]; then
      if [[ ! "$req" =~ ^=[0-9]+\.[0-9]+\.[0-9]+$ ]]; then
        findings+=$'\n'"  $cargo requires laravel-rust \"$req\"; pin it as \"=X.Y.Z\""
      fi
      want="$(sed -nE 's/.*laravel-rust ([0-9]+\.[0-9]+\.[0-9]+).*/\1/p' "$provenance" 2>/dev/null | head -n 1)"
      if [[ -z "$want" ]]; then
        findings+=$'\n'"  $provenance is missing or names no laravel-rust version; copy the skills from FerroUI's agent kit"
      elif [[ "${req#=}" != "$want" ]]; then
        findings+=$'\n'"  $cargo pins laravel-rust ${req#=}, the skills in .agents/skills/ are $want's; copy the skills of FerroUI's agent kit for ${req#=}"
      fi
    fi
  fi
}

report() {
  findings="$(printf '%s' "$findings" | sed '/^[[:space:]]*$/d')"
  [[ -z "$findings" ]] && return 0
  echo "versions_guard: the console pins disagree:" >&2
  printf '%s\n' "$findings" >&2
  echo "Pin the version you read on the registry (npm install <pkg>@<version> --save-exact) and keep laravel-rust and .agents/skills/ on one version." >&2
  return 1
}

command -v jq >/dev/null 2>&1 || { echo "versions_guard: needs jq" >&2; exit 1; }

if [[ "${1:-}" == --all ]]; then
  root="$(git rev-parse --show-toplevel)"
  for console in "$root"/app/*-console; do
    [[ -d "$console" ]] && check_console "$console" "$root"
  done
  report || exit 1
  echo "versions_guard: every console's pins agree"
  exit 0
fi

payload="$(cat)" || exit 0
file="$(jq -r '.tool_input.file_path // empty' <<<"$payload" 2>/dev/null)" || exit 0
[[ -n "$file" ]] || exit 0
case "$file" in */node_modules/* | */target/*) exit 0 ;; *) ;; esac
root="$(git -C "$(dirname -- "$file")" rev-parse --show-toplevel 2>/dev/null)" || exit 0

case "$file" in
*/app/*-console/package.json | */app/*-console/Cargo.toml) check_console "$(dirname -- "$file")" "$root" ;;
*/.agents/skills/PROVENANCE.md)
  for console in "$root"/app/*-console; do
    [[ -d "$console" ]] && check_console "$console" "$root"
  done
  ;;
*) exit 0 ;;
esac
report || exit 2
exit 0
