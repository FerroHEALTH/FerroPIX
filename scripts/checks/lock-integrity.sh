#!/usr/bin/env bash
# SPDX-FileCopyrightText: Cadasto B.V.
# SPDX-License-Identifier: BUSL-1.1
# Lock file guard: every package a tracked package-lock.json takes from a
# registry states its `resolved` address, over https, and its `integrity`
# checksum, so `npm ci` compares what it downloads with what was locked
# (#1406).
#
# npm writes a lock file without the two when it makes one from an installed
# node_modules that has no lock file of its own
# (node_modules/.package-lock.json), and no later install adds them: `npm ci`
# then takes whatever the registry serves. Two entries need neither: a link
# into the checkout (`link`), and a package that arrives inside another one
# (`inBundle`), whose bytes the outer checksum covers.
# No specification governs this: our own design.
#
#   scripts/checks/lock-integrity.sh              the checkout
#   scripts/checks/lock-integrity.sh --root DIR   another checkout
#   scripts/checks/lock-integrity.sh --self-test
#
# Needs jq. Exit 0 when clean, 1 naming each package by its lock file, 2 on a
# usage error.

set -euo pipefail

self="${BASH_SOURCE[0]}"

usage() {
  echo "usage: scripts/checks/lock-integrity.sh [--root DIR | --self-test]" >&2
  exit 2
}

# Prints `key<TAB>what is missing` for each package of the lock file $1. The
# packages without a node_modules/ in their key are the checkout's own.
findings() {
  local lock="$1"
  jq -r '
    if (.lockfileVersion // 0) < 2 or (.packages | type) != "object"
    then "lockfileVersion \(.lockfileVersion)\tno packages table"
    else .packages | to_entries[]
      | select(.key | test("(^|/)node_modules/"))
      | select((.value.link // false) or (.value.inBundle // false) | not)
      | [ (if (.value.resolved // "" | startswith("https://")) then empty else "no https address" end),
          (if (.value.integrity // "" | test("^sha512-[A-Za-z0-9+/]+=*$")) then empty else "no sha512 checksum" end)
        ] as $missing
      | select($missing | length > 0)
      | "\(.key)\t\($missing | join(", "))"
    end' "$lock"
}

check() {
  local root="$1" lock found locks=0 bad=0
  while IFS= read -r lock; do
    locks=$((locks + 1))
    found="$(findings "$root/$lock")" || {
      echo "lock-integrity: $lock cannot be read" >&2
      return 1
    }
    [[ -n "$found" ]] || continue
    bad=1
    while IFS=$'\t' read -r key missing; do
      echo "::error file=$lock::$key: $missing"
    done <<< "$found" >&2
  done < <(git -C "$root" ls-files -- 'package-lock.json' '**/package-lock.json')
  if [[ "$locks" -eq 0 ]]; then
    echo "lock-integrity: no tracked package-lock.json was found" >&2
    return 1
  fi
  if [[ "$bad" -ne 0 ]]; then
    echo "lock-integrity: npm cannot check the packages above. Take the lock file of main and run the install again beside no node_modules folder." >&2
    return 1
  fi
  echo "lock-integrity: OK, every registry package of $locks lock file(s) states its address and its checksum."
}

self_test() {
  local work n=0
  work="$(mktemp -d)"
  # shellcheck disable=SC2064 # the path is fixed here
  trap "rm -rf '$work'" EXIT
  git -C "$work" init -q
  mkdir -p "$work/app/web"

  # expect NAME STATUS TEXT LOCK: the guard over a checkout that tracks LOCK.
  expect() {
    local name="$1" want="$2" text="$3" lock="$4" status=0
    printf '%s\n' "$lock" > "$work/app/web/package-lock.json"
    git -C "$work" add app/web/package-lock.json
    bash "$self" --root "$work" > "$work/out" 2>&1 || status=$?
    if [[ "$status" -ne "$want" ]] || ! grep -qF -- "$text" "$work/out"; then
      echo "lock-integrity: self-test failed: $name exited $status, wanted $want with '$text': $(cat "$work/out")" >&2
      exit 1
    fi
    n=$((n + 1))
  }

  local good='"version":"1.0.0","resolved":"https://registry.npmjs.org/a/-/a-1.0.0.tgz","integrity":"sha512-AAAA=="'
  lock_of() { printf '{"lockfileVersion":3,"packages":{"":{"name":"web"},%s}}' "$1"; }

  local status=0
  bash "$self" --root "$work" > "$work/out" 2>&1 || status=$?
  if [[ "$status" -ne 1 ]] || ! grep -qF 'no tracked package-lock.json' "$work/out"; then
    echo "lock-integrity: self-test failed: a checkout with no lock file passed" >&2
    exit 1
  fi
  n=$((n + 1))

  expect "a full entry" 0 "OK" "$(lock_of "\"node_modules/a\":{$good}")"
  expect "an entry with a version alone" 1 "node_modules/a: no https address, no sha512 checksum" \
    "$(lock_of '"node_modules/a":{"version":"1.0.0"}')"
  expect "no checksum" 1 "node_modules/a: no sha512 checksum" \
    "$(lock_of '"node_modules/a":{"version":"1.0.0","resolved":"https://registry.npmjs.org/a/-/a-1.0.0.tgz"}')"
  expect "a sha1 checksum" 1 "node_modules/a: no sha512 checksum" \
    "$(lock_of "\"node_modules/a\":{${good/sha512-AAAA==/sha1-AAAA}}")"
  expect "an http address" 1 "node_modules/a: no https address" \
    "$(lock_of "\"node_modules/a\":{${good/https:/http:}}")"
  expect "a nested package" 1 "node_modules/a/node_modules/b: no https address" \
    "$(lock_of "\"node_modules/a\":{$good},\"node_modules/a/node_modules/b\":{\"version\":\"2.0.0\"}")"
  expect "a bundled package" 0 "OK" \
    "$(lock_of "\"node_modules/a\":{$good},\"node_modules/a/node_modules/b\":{\"version\":\"2.0.0\",\"inBundle\":true}")"
  expect "a workspace and its link" 0 "OK" \
    "$(lock_of '"packages/w":{"version":"0.0.0"},"node_modules/w":{"resolved":"packages/w","link":true}')"
  expect "an old lock file" 1 "no packages table" '{"lockfileVersion":1,"dependencies":{}}'
  expect "a file that is no JSON" 1 "cannot be read" '{'
  echo "lock-integrity: self-test OK ($n cases)"
}

case "${1:-}" in
  "") [[ $# -eq 0 ]] || usage; check "$(cd "$(dirname "$self")/../.." && pwd)" ;;
  --root) [[ $# -eq 2 ]] || usage; check "$2" ;;
  --self-test) [[ $# -eq 1 ]] || usage; self_test ;;
  *) usage ;;
esac
