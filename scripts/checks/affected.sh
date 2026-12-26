#!/usr/bin/env bash
# SPDX-FileCopyrightText: Cadasto B.V.
# SPDX-License-Identifier: BUSL-1.1
# Which workspace members a change reaches, and so which CI lanes it needs
# (#1174). The `detect` job of ci.yml reads it. No specification governs
# this: our own design.
#
# Usage:
#   scripts/checks/affected.sh --base <rev> [--head <rev> | --worktree]
#   scripts/checks/affected.sh --all
#   scripts/checks/affected.sh --self-test
#
#   --base <rev>   the revision the change is measured from
#   --head <rev>   the revision the change ends at (default HEAD)
#   --worktree     measure to the working tree, untracked files included
#                  (the local gate, scripts/checks/fast.sh)
#   --all          every member, every lane (a push to main, a dispatch)
#   --self-test    checks the classification of synthetic changes against
#                  the real workspace graph
#
# Output: key=value lines on stdout, the form $GITHUB_OUTPUT reads:
#   all          true when a changed path reaches everything
#   build        the members whose code the change reaches, space-separated
#   test         the members whose tests the change reaches: build, their
#                dev-dependants, and the members whose sources name a
#                changed file they read
#   build_args   cargo's package arguments for build (--workspace when all)
#   test_args    cargo's package arguments for test (--workspace when all)
#   doc_args     cargo's package arguments for the doctests: the members of
#                test with a library target (--workspace when all)
#   rust         true when any member's code is reached (rustfmt, clippy,
#                rustdoc)
#   tests        true when any member's tests are reached (the test lane)
#   server       ferropix-server's tests are reached through code, its own
#                or a member it builds or tests with, or a file a container
#                test reads (the container lane)
#   conformance  the conformance lane: the server's code, or a file one of
#                its scripts names
#   quickstart   the quickstart lane, which builds both apps: the server's
#                or the console's code, or a file one of its scripts names
#   console      ferropix-console is reached (the console's Node lane)
#   library      a member under crates/ is reached (the feature sets and the
#                packaging dry run)
#   dependencies a Cargo manifest or the lockfile changed (cargo-deny, the
#                fuzz lockfile, the dependency review)
#   packages     an npm manifest or lockfile changed (the dependency review)
#   perf         something the server is built or measured from changed (the
#                performance gate, #1311)
#   perf_reason  why, in one line: the first such path, or that there is none
#
# A path under a member's directory reaches that member's code. A path
# outside every member reaches everything, unless it is documentation (the
# book, the docs other than the vendored specifications and the pin matrix,
# the changelog and its fragments, the agent rules under .claude and .agents,
# and the Markdown files at the root): such
# a path reaches the tests of every member whose Rust source names it, or a
# directory above it, in a string literal, and the code of a member whose
# build script names it; a bare directory name counts, so a member can count
# as a reader when it is not, never the reverse. A member whose code is
# reached reaches the code of its normal and build dependants, transitively,
# and the tests of their dev-dependants; a member whose tests read a file
# reaches no other member. A script directly under scripts/checks that only
# the lint and guards jobs name, and no other file but documentation, reaches
# nothing; the guards job runs it.
# A changed row of the pin matrix, docs/VERSIONS.md, reaches the code of the
# member whose file it names, the file that holds the pin (versions.sh holds
# the two equal); a row that names no member's file, and any other changed
# line of the matrix, reaches everything.
# CI configuration, the manifests' root, the lockfile, the toolchain and any
# other script reach everything, so an unknown input is never unguarded.
#
# The performance gate compares the release build of the server with that of
# its base, so it is decided apart from the lanes above, from what that build
# and scripts/perf/gate.sh read: the server and the members it depends on
# with a normal or build dependency, without their tests/, benches/ and
# examples/; every file their sources or the gate's own files name; the rows
# of the pin matrix the gate reads; and the detect and perf jobs of ci.yml. A
# path that is none of these is passed over only where its reader is known:
# another member, documentation, or a directory `elsewhere` lists. Any other
# path counts as changed.
#
# Needs git, jq, yq and cargo (cargo metadata --no-deps reads no registry).
# Exit 0 on success, 1 on a failed self-test or a graph it cannot read, 2 on a
# usage error.
set -euo pipefail
export LC_ALL=C

die() {
  echo "affected: $*" >&2
  exit 1
}

usage() {
  sed -n '/^# Usage:/,/^# Output:/p' "$0" | sed '$d' | sed 's/^# \{0,1\}//' >&2
  exit 2
}


readonly CI=.github/workflows/ci.yml
# A path literal: an optional run of leading / and ../, then path segments.
readonly LITERAL='"(/|\.\./)*[A-Za-z0-9_.-]+(/[A-Za-z0-9_.-]+)*/?"'
# The files the performance gate runs from, read for the paths they name.
readonly GATE_FILES=(scripts/perf/gate.sh .github/workflows/perf.yml .github/actions/perf-attempt/action.yml
  perf/plan.toml perf/busy-loop.toml perf/ferropix.toml)

# graph: one line per member, "name<TAB>dir<TAB>deps<TAB>lib", deps the
# workspace members it depends on as name:kind, kind normal, build or dev,
# and lib true when the member has a library target.
graph() {
  local root
  root="$(pwd -P)/"
  cargo metadata --no-deps --format-version 1 --offline 2>/dev/null |
    jq -r --arg root "$root" '
      [.packages[].name] as $members
      | .packages[]
      | [ .name,
          (.manifest_path | sub("/Cargo.toml$"; "") | ltrimstr($root)),
          ([ .dependencies[]
             | select(.path != null and (.name as $n | $members | index($n)))
             | "\(.name):\(.kind // "normal")" ] | join(" ")),
          (any(.targets[]; any(.kind[]; . == "lib")) | tostring) ]
      | @tsv' || die "cargo metadata could not read the workspace graph"
}

# members: the member names in workspace order, space-separated.
members() {
  awk -F'\t' '{ printf "%s%s", sep, $1; sep = " " } END { print "" }' <<< "$GRAPH"
}

# owner: the member whose directory holds path $1, or nothing.
owner() {
  awk -F'\t' -v path="$1" 'index(path, $2 "/") == 1 { print $1; exit }' <<< "$GRAPH"
}

# documentation: whether path $1 is documentation (see the header).
documentation() {
  case "$1" in
  docs/specs/* | docs/VERSIONS.md) return 1 ;;
  website/* | docs/* | changelog.d/* | .claude/* | .agents/*) return 0 ;;
  */*) return 1 ;;
  *.md) return 0 ;;
  *) return 1 ;;
  esac
}

# normal: the literals on stdin, their quotes, leading / and ../ and trailing
# / taken off, the empty ones dropped.
normal() {
  awk '{
    gsub(/"/, "")
    while (sub(/^(\.\.\/|\/)/, "")) {}
    sub(/\/$/, "")
    if ($0 != "") print
  }'
}

# read_table: every path literal of the members' Rust sources, one a line as
# member:kind<TAB>literal, kind build in a build script, e2e in a container
# test module and test otherwise.
read_table() {
  { git grep -o -E -- "$LITERAL" -- '*.rs' || true; } |
    awk -F"\t" '
      NR == FNR { n++; name[n] = $1; dir[n] = $2; next }
      {
        cut = index($0, ":")
        file = substr($0, 1, cut - 1)
        literal = substr($0, cut + 1)
        for (i = 1; i <= n; i++) {
          if (index(file, dir[i] "/") == 1) {
            kind = "test"
            if (file == dir[i] "/build.rs") kind = "build"
            else if (file ~ /\/tests\/it\/e2e(\/|\.rs$)/) kind = "e2e"
            gsub(/"/, "", literal)
            while (sub(/^(\.\.\/|\/)/, "", literal)) {}
            sub(/\/$/, "", literal)
            if (literal != "") print name[i] ":" kind "\t" literal
            break
          }
        }
      }' <(printf "%s\n" "$GRAPH") - | sort -u
}

# lane_table: every path the scripts of the ci.yml job $1 name.
lane_table() {
  local scripts
  scripts="$(yq ".jobs.\"$1\".steps[].run // \"\"" "$CI" |
    grep -o -E 'scripts/[A-Za-z0-9_./-]+\.sh' | sort -u)"
  [[ -n "$scripts" ]] || die "the $1 job of $CI runs no script"
  # shellcheck disable=SC2086
  grep -h -o -E '[A-Za-z0-9_.-]+(/[A-Za-z0-9_.-]+)*/?' $scripts | normal | sort -u
}

# pin_members: the members the changed lines of the pin matrix on stdin
# reach, or the word all.
# shellcheck disable=SC2016 # the backticks of a Markdown code span
pin_members() {
  local line token member found
  while IFS= read -r line; do
    line="${line#[-+]}"
    [[ -n "${line// /}" ]] || continue
    if [[ "$line" != "|"* ]]; then
      echo all
      return
    fi
    found=""
    while IFS= read -r token; do
      member="$(owner "$token")"
      [[ -n "$member" ]] && found="$member" && echo "$member"
    done < <(grep -o -E '`[A-Za-z0-9_.-]+(/[A-Za-z0-9_.-]+)+`' <<< "$line" | tr -d '`')
    if [[ -z "$found" ]]; then
      echo all
      return
    fi
  done
}

# guard_only: whether the script $1 is named only by the lint and guards jobs
# of ci.yml, by documentation and by this script's self-test, so no other
# lane reads it.
guard_only() {
  local name file
  name="$(basename "$1")"
  if grep -Fq -- "$name" <<< "$(yq '.jobs | del(.lint) | del(.guards)' "$CI")"; then
    return 1
  fi
  while IFS= read -r file; do
    [[ "$file" == "$1" || "$file" == "$CI" || "$file" == scripts/checks/affected.sh ]] && continue
    documentation "$file" && continue
    return 1
  done < <(git grep -l -F -- "$name" || true)
  return 0
}

# matching: the first fields of the table on stdin whose literal names path
# $1: the literal is the path, or a directory above it.
matching() {
  awk -F'\t' -v path="$1" '
    path == $NF || index(path, $NF "/") == 1 { print $1 }' | sort -u
}

# dependants: the members that depend on member $1 with a dependency of the
# kinds matching the regex $2.
dependants() {
  awk -F'\t' -v member="$1" -v kinds="$2" '
    {
      n = split($3, deps, " ")
      for (i = 1; i <= n; i++) {
        split(deps[i], dep, ":")
        if (dep[1] == member && dep[2] ~ kinds && $1 != member) { print $1; break }
      }
    }' <<< "$GRAPH"
}

# close: the members on stdin with their normal and build dependants,
# transitively.
close() {
  local set next member
  set="$(sed '/^$/d' | sort -u)"
  while :; do
    next="$( {
      printf '%s\n' "$set"
      while read -r member; do
        [[ -n "$member" ]] && dependants "$member" '^(normal|build)$'
      done <<< "$set"
    } | sed '/^$/d' | sort -u)"
    [[ "$next" == "$set" ]] && break
    set="$next"
  done
  printf '%s\n' "$set"
}

# with_dev: the members on stdin and their dev-dependants.
with_dev() {
  local member
  while read -r member; do
    [[ -n "$member" ]] || continue
    echo "$member"
    dependants "$member" '^dev$'
  done
}

# ordered: the members on stdin in workspace order, space-separated.
ordered() {
  local set member out=()
  set="$(sed '/^$/d' | sort -u)"
  for member in $(members); do
    grep -Fxq -- "$member" <<< "$set" && out+=("$member")
  done
  echo "${out[*]:-}"
}

# args: cargo's package arguments for the members $1, --workspace for all.
args() {
  local member out=()
  if [[ "$1" == "$(members)" ]]; then
    echo --workspace
    return
  fi
  for member in $1; do
    out+=(-p "$member")
  done
  echo "${out[*]:-}"
}

# libraries: the members of $1 with a library target, space-separated.
libraries() {
  awk -F'\t' -v set=" $1 " '$4 == "true" && index(set, " " $1 " ") { print $1 }' <<< "$GRAPH" |
    ordered
}

has() {
  [[ " $1 " == *" $2 "* ]]
}

# server_members: ferropix-server and the members it depends on with a normal
# or build dependency, transitively: the members of its release build.
server_members() {
  awk -F'\t' '
    { deps[$1] = $3 }
    END {
      queue[n = 1] = "ferropix-server"
      seen["ferropix-server"] = 1
      for (i = 1; i <= n; i++) {
        print queue[i]
        count = split(deps[queue[i]], list, " ")
        for (j = 1; j <= count; j++) {
          split(list[j], dep, ":")
          if (dep[2] != "dev" && !(dep[1] in seen)) { seen[dep[1]] = 1; queue[++n] = dep[1] }
        }
      }
    }' <<< "$GRAPH"
}

# dir_of: the directory of member $1.
dir_of() {
  awk -F'\t' -v member="$1" '$1 == member { print $2 }' <<< "$GRAPH"
}

# elsewhere: whether path $1 lies in a directory whose readers are known and
# are neither the server's build nor the performance gate. A file of one that
# a source of the server or the gate names is still an input.
elsewhere() {
  documentation "$1" && return 0
  case "$1" in
  docs/specs/* | conformance/* | deploy/* | assets/* | .github/workflows/*) return 0 ;;
  scripts/checks/* | scripts/gh/* | scripts/quickstart/* | scripts/release/*) return 0 ;;
  scripts/security/* | scripts/site/* | scripts/vendor/*) return 0 ;;
  *) return 1 ;;
  esac
}

# gate_reads: every path the performance gate's files name; a name that ends
# in a shell variable stands for the directory it lies in.
gate_reads() {
  sed -E 's#/[A-Za-z0-9_.-]*\$#/ #g' "${GATE_FILES[@]}" |
    grep -o -E '[A-Za-z0-9_.-]+(/[A-Za-z0-9_.-]+)*/?' | normal | sort -u
}

# source_reads: every path literal of the Rust sources and build scripts the
# server is built from, given their members' directories.
source_reads() {
  local dir specs=()
  for dir in "$@"; do
    specs+=("$dir/src/*.rs" "$dir/build.rs")
  done
  { git grep -h -o -E -- "$LITERAL" -- ${specs[@]+"${specs[@]}"} || true; } | normal | sort -u
}

# gate_pin: the first item of the changed pin matrix lines on stdin whose row
# scripts/perf/gate.sh reads.
gate_pin() {
  local items
  items="$(grep -o -E '\(pin "[^"]+"' scripts/perf/gate.sh | cut -d'"' -f2 | sort -u)"
  [[ -n "$items" ]] || die "scripts/perf/gate.sh reads no pin"
  awk -F'|' '
    NR == FNR { read_by_gate[$0] = 1; next }
    /^[-+]\|/ {
      gsub(/^[[:space:]]+|[[:space:]]+$/, "", $2)
      if (!found && $2 in read_by_gate) { print $2; found = 1 }
    }' <(printf '%s\n' "$items") -
}

# gate_jobs: what the ci.yml on stdin says to the performance gate: all of it
# but the other jobs, without comments.
gate_jobs() {
  yq -o=json '.jobs |= pick(["detect", "perf"])' -
}

# named: whether the table $1 names one of the paths $2...
named() {
  local table="$1" path
  shift
  for path in "$@"; do
    [[ -n "$(awk '{ print "x\t" $0 }' <<< "$table" | matching "$path")" ]] && return 0
  done
  return 1
}

# perf_input: why the changed path $1 is an input of the performance gate, or
# nothing when it is none.
perf_input() {
  local path="$1" member dir item
  case "$path" in
  "$CI")
    [[ "$GATE_JOBS_CHANGED" == false ]] || echo "$path, whose detect or perf job changed"
    return
    ;;
  docs/VERSIONS.md)
    item="$(gate_pin <<< "$PIN_LINES")"
    if [[ -n "$item" ]]; then
      echo "$path, whose row \"$item\" the gate reads"
    elif [[ -z "$PIN_LINES" ]]; then
      echo "$path, with no changed line to judge"
    fi
    return
    ;;
  scripts/checks/affected.sh)
    echo "$path, which makes this decision"
    return
    ;;
  scripts/perf/* | .github/workflows/perf.yml | .github/actions/*)
    echo "$path, which the gate runs"
    return
    ;;
  esac
  if named "$GATE_READS" "$path"; then
    echo "$path, which the gate names"
    return
  fi
  member="$(owner "$path")"
  dir=""
  [[ -n "$member" ]] && dir="$(dir_of "$member")"
  if named "$SOURCE_READS" "$path" "${path#*/}" "${path#"$dir"/}"; then
    echo "$path, which a source of the server names"
    return
  fi
  if [[ -n "$member" ]]; then
    grep -Fxq -- "$member" <<< "$SERVER_MEMBERS" || return 0
    case "${path#"$dir"/}" in
    tests/* | benches/* | examples/*) ;;
    *) echo "$path, which the server is built from" ;;
    esac
    return
  fi
  elsewhere "$path" || echo "$path, which may reach the server"
}

# perf_decision: the perf and perf_reason outputs for the changed paths on
# stdin.
perf_decision() {
  local path why="" count=0
  while IFS= read -r path; do
    [[ -n "$path" ]] || continue
    count=$((count + 1))
    [[ -n "$why" ]] || why="$(perf_input "$path")"
  done
  if [[ -n "$why" ]]; then
    echo "perf=true"
    echo "perf_reason=the change touches $why"
  else
    echo "perf=false"
    echo "perf_reason=the server is neither built nor measured from any changed file ($count in all)"
  fi
}

# decide: every output for the changed paths on stdin.
decide() {
  local paths
  paths="$(cat)"
  classify <<< "$paths"
  perf_decision <<< "$paths"
}

emit_all() {
  local everyone
  everyone="$(members)"
  cat << EOF
all=true
build=$everyone
test=$everyone
build_args=--workspace
test_args=--workspace
doc_args=--workspace
rust=true
tests=true
server=true
conformance=true
quickstart=true
console=true
library=true
dependencies=true
packages=true
EOF
}

# classify: the outputs for the changed paths on stdin.
classify() {
  local path member kind changed=() code=() data=() conformance=false dependencies=false
  local packages=false container=false pins quickstart=false
  local reads="" conformances="" quickstarts="" tabled=false
  while IFS= read -r path; do
    [[ -n "$path" ]] && changed+=("$path")
  done
  for path in ${changed[@]+"${changed[@]}"}; do
    case "$path" in
    */Cargo.toml | Cargo.lock) dependencies=true ;;
    */package.json | */package-lock.json) packages=true ;;
    esac
    member="$(owner "$path")"
    if [[ -n "$member" ]]; then
      code+=("$member")
      continue
    fi
    if [[ "$path" == docs/VERSIONS.md ]]; then
      pins="$(pin_members <<< "$PIN_LINES")"
      if [[ -z "$pins" ]] || grep -Fxq all <<< "$pins"; then
        emit_all
        return
      fi
      while IFS= read -r member; do
        code+=("$member")
      done <<< "$pins"
      continue
    fi
    # The selection itself: a change to it runs everything it selects.
    if [[ "$path" == scripts/checks/affected.sh ]]; then
      emit_all
      return
    fi
    if [[ "$path" == scripts/checks/*.sh && "$path" != scripts/checks/*/* ]] && guard_only "$path"; then
      continue
    fi
    if ! documentation "$path"; then
      emit_all
      return
    fi
    if [[ "$tabled" == false ]]; then
      reads="$(read_table)"
      conformances="$(lane_table conformance)"
      quickstarts="$(lane_table quickstart)"
      tabled=true
    fi
    while IFS=: read -r member kind; do
      [[ -n "$member" ]] || continue
      case "$kind" in
      build) code+=("$member") ;;
      e2e)
        data+=("$member")
        container=true
        ;;
      *) data+=("$member") ;;
      esac
    done < <(matching "$path" <<< "$reads")
    [[ -n "$(matching "$path" <<< "$conformances")" ]] && conformance=true
    [[ -n "$(matching "$path" <<< "$quickstarts")" ]] && quickstart=true
  done
  local build tested test_set
  build="$(printf '%s\n' ${code[@]+"${code[@]}"} | close | ordered)"
  tested="$(printf '%s\n' ${code[@]+"${code[@]}"} | close | with_dev | ordered)"
  test_set="$( {
    tr ' ' '\n' <<< "$tested"
    printf '%s\n' ${data[@]+"${data[@]}"}
  } | ordered)"
  local rust=false tests=false server=false console=false library=false name dir _
  [[ -n "$build" ]] && rust=true
  [[ -n "$test_set" ]] && tests=true
  has "$test_set" ferropix-console && console=true
  has "$build" ferropix-server && conformance=true
  if has "$build" ferropix-server || has "$build" ferropix-console; then
    quickstart=true
  fi
  if has "$tested" ferropix-server || [[ "$container" == true ]]; then
    server=true
  fi
  while IFS=$'\t' read -r name dir _; do
    [[ "$dir" == crates/* ]] && has "$build" "$name" && library=true
  done <<< "$GRAPH"
  cat << EOF
all=false
build=$build
test=$test_set
build_args=$(args "$build")
test_args=$(args "$test_set")
doc_args=$(if [[ "$test_set" == "$(members)" ]]; then echo --workspace; else args "$(libraries "$test_set")"; fi)
rust=$rust
tests=$tests
server=$server
conformance=$conformance
quickstart=$quickstart
console=$console
library=$library
dependencies=$dependencies
packages=$packages
EOF
}

# shellcheck disable=SC2016 # the backticks of the pin rows' Markdown code spans
self_test() {
  local failed=0
  # expect NAME KEY=VALUE... -- PATH...: the classification of the paths
  # holds every KEY=VALUE.
  expect() {
    local name="$1" want=() got pair
    shift
    while [[ "$1" != -- ]]; do
      want+=("$1")
      shift
    done
    shift
    got="$(printf '%s\n' "$@" | decide)"
    for pair in ${want[@]+"${want[@]}"}; do
      if ! grep -Fxq -- "$pair" <<< "$got"; then
        echo "affected: self-test failed: $name: wanted $pair, got:" >&2
        printf '  %s\n' "${got//$'\n'/$'\n'  }" >&2
        failed=1
      fi
    done
  }
  expect "a console-only change" \
    all=false build=ferropix-console "test=ferropix-console ferropix-server" rust=true server=true \
    conformance=false quickstart=true console=true library=false dependencies=false \
    -- app/ferropix-console/resources/js/pages/Overview.tsx
  expect "a console page and its locked npm dependencies" \
    console=true conformance=false dependencies=false packages=true \
    -- app/ferropix-console/resources/js/pages/Overview.tsx app/ferropix-console/package-lock.json
  expect "an image of the book the testkit's tests read" \
    all=false build= test=ferropix-testkit rust=false server=false console=false conformance=false \
    quickstart=true \
    -- website/book/src/operate/img/console/overview.png
  expect "the README the conformance lane renders" \
    all=false rust=false conformance=true console=false \
    -- README.md
  expect "a Markdown file at the root no test reads" \
    all=false build= test= rust=false tests=false conformance=false quickstart=false \
    -- CODE_OF_CONDUCT.md
  expect "a server source" \
    all=false server=true conformance=true console=false library=false \
    -- app/ferropix-server/src/main.rs
  expect "the operator API both apps read" \
    server=true conformance=true console=true library=false \
    -- app/ferropix-operator-api/src/candidate.rs
  expect "the testkit the container tests start from" \
    server=true conformance=false quickstart=false console=true \
    -- tools/ferropix-testkit/src/containers.rs
  expect "a container test of the server" \
    server=true console=false \
    -- app/ferropix-server/tests/it/e2e/quickstart.rs
  expect "a library crate" \
    "build=ihe-iti nl-generic-functions ferropix-testkit ferropix-server" server=true conformance=true \
    library=true console=true \
    -- crates/ihe-iti/src/lib.rs
  expect "a console page and a server source" \
    server=true conformance=true console=true \
    -- app/ferropix-console/resources/js/pages/Overview.tsx app/ferropix-server/src/main.rs
  expect "the CI workflow" all=true build_args=--workspace -- .github/workflows/ci.yml
  expect "the lockfile" all=true -- Cargo.lock
  expect "the toolchain" all=true -- rust-toolchain.toml
  expect "the compose file" all=true -- compose.yaml
  expect "a vendored specification" all=true -- docs/specs/ihe-pixm/PROVENANCE.md
  PIN_LINES="$(printf '%s\n' \
    '-| FerroUI (`@ferrohealth/ui`) | `0.25.0` | `app/ferropix-console/package.json` |' \
    '+| FerroUI (`@ferrohealth/ui`) | `0.26.0` | `app/ferropix-console/package.json` |')"
  expect "the console's pin in the pin matrix" \
    all=false build=ferropix-console console=true conformance=false library=false \
    -- docs/VERSIONS.md
  PIN_LINES='+| Rust toolchain | `1.95.0` | `rust-toolchain.toml` |'
  expect "the toolchain's pin in the pin matrix" all=true -- docs/VERSIONS.md
  PIN_LINES='+The pins below are read by the release lane.'
  expect "the prose of the pin matrix" all=true -- docs/VERSIONS.md
  PIN_LINES=""
  expect "a change of the pin matrix with no changed line" all=true -- docs/VERSIONS.md
  expect "a script a Rust lane runs" all=true -- scripts/checks/conformance.sh
  expect "the selection itself" all=true -- scripts/checks/affected.sh
  expect "an agent rule" all=false rust=false tests=false -- .claude/rules/ci-cd.md
  expect "a tool with no library target" \
    all=false test=forwarders "test_args=-p forwarders" doc_args= \
    -- tools/forwarders/src/main.rs
  expect "a guard only the guards job runs" \
    all=false build= test= rust=false tests=false server=false console=false \
    -- scripts/checks/conflict-markers.sh
  expect "no change" all=false rust=false tests=false perf=false --

  # The performance gate: what the server is built or measured from.
  PIN_LINES=""
  local path
  for path in app/ferropix-server/src/matching/scorer.rs app/ferropix-server/build.rs \
    app/ferropix-server/Cargo.toml app/ferropix-server/migrations/new.sql \
    app/ferropix-operator-api/src/candidate.rs crates/ihe-iti/src/lib.rs \
    crates/nl-generic-functions/src/lib.rs Cargo.toml Cargo.lock rust-toolchain.toml \
    .cargo/config.toml docker/Dockerfile compose.yaml perf/ferropix.toml perf/plan.toml \
    tools/ferropix-testkit/fixtures/fhir/iti-104/patient-new.json \
    scripts/perf/gate.sh scripts/lib/new.sh .github/workflows/perf.yml \
    .github/actions/perf-attempt/action.yml .github/actions/setup-rust/action.yml \
    scripts/checks/affected.sh .gitattributes docs/VERSIONS.md an-unknown-file unknown/file; do
    expect "the gate runs for $path" perf=true -- "$path"
  done
  for path in app/ferropix-server/tests/it/e2e/twins.rs crates/ihe-iti/tests/it/main.rs \
    app/ferropix-console/src/main.rs app/ferropix-console/resources/js/pages/Overview.tsx \
    tools/ferropix-testkit/src/containers.rs deploy/helm/validate.sh \
    deploy/helm/ferropix/values.yaml website/book/src/operate/matching.md docs/architecture.md \
    changelog.d/1.fixed.md README.md .claude/rules/testing.md scripts/checks/pin-freshness.sh \
    scripts/checks/conformance.sh scripts/vendor/ch.sh .github/workflows/build-chart.yml \
    docs/specs/ihe-pixm/PROVENANCE.md; do
    expect "the gate is skipped for $path" perf=false -- "$path"
  done
  expect "tests with the source they test" perf=true \
    "perf_reason=the change touches app/ferropix-server/src/feed/pair.rs, which the server is built from" \
    -- app/ferropix-server/tests/it/e2e/twins.rs app/ferropix-server/src/feed/pair.rs
  PIN_LINES='+| PostgreSQL test image | `postgres:19` | `compose.yaml` |'
  expect "a pin the gate reads" perf=true -- docs/VERSIONS.md
  PIN_LINES="$(printf '%s\n' '+## The chart' '+| Kubernetes JSON schemas | `1` | `scripts/vendor/x.sh` |')"
  expect "a pin and prose the gate does not read" perf=false -- docs/VERSIONS.md
  PIN_LINES=""
  expect "the workflow, its detect or perf job changed" perf=true -- .github/workflows/ci.yml
  GATE_JOBS_CHANGED=false
  expect "the workflow, only its other jobs changed" all=true perf=false -- .github/workflows/ci.yml
  GATE_JOBS_CHANGED=true
  # jobs NAME same|different EXPRESSION: what the gate reads of ci.yml after
  # the yq edit.
  jobs() {
    local got=different
    [[ "$(gate_jobs < "$CI")" == "$(yq "$3" "$CI" | gate_jobs)" ]] && got=same
    if [[ "$got" != "$2" ]]; then
      echo "affected: self-test failed: $1: wanted $2, got $got" >&2
      failed=1
    fi
  }
  jobs "a guard step" same '.jobs.guards.steps[0].name = "changed"'
  jobs "the perf job" different '.jobs.perf.uses = "./other.yml"'
  jobs "the detect job" different '.jobs.detect.timeout-minutes = 1'
  jobs "the triggers" different '.on.push.branches = ["other"]'
  if ((failed)); then
    exit 1
  fi
  echo "affected: self-test passed."
}

cd "$(git rev-parse --show-toplevel)"
base="" head=HEAD mode="" worktree=false
while (($# > 0)); do
  case "$1" in
  --base)
    base="${2:?}"
    mode="diff"
    shift 2
    ;;
  --head)
    head="${2:?}"
    shift 2
    ;;
  --worktree)
    worktree=true
    shift
    ;;
  --all)
    mode=all
    shift
    ;;
  --self-test)
    mode=self-test
    shift
    ;;
  *) usage ;;
  esac
done
# pin_lines: the changed lines of the pin matrix from $1 to $2, or to the
# working tree when $2 is empty.
pin_lines() {
  { git diff -U0 "$1" ${2:+"$2"} -- docs/VERSIONS.md || true; } |
    grep -E '^[-+]' | grep -v -E '^(\+\+\+|---) ' || true
}
# gate_jobs_changed: whether ci.yml changed for the performance gate from $1
# to $2, or to the working tree when $2 is empty.
gate_jobs_changed() {
  local old new
  if ! old="$(git show "$1:$CI" | gate_jobs)"; then
    echo true
  elif ! new="$(if [[ -n "$2" ]]; then git show "$2:$CI"; else cat "$CI"; fi | gate_jobs)"; then
    echo true
  elif [[ "$old" == "$new" ]]; then
    echo false
  else
    echo true
  fi
}
PIN_LINES=""
GATE_JOBS_CHANGED=true
GRAPH="$(graph)"
[[ -n "$GRAPH" ]] || die "the workspace has no member"
readonly GRAPH
SERVER_MEMBERS="$(server_members)"
server_dirs=()
while IFS= read -r member; do
  dir="$(dir_of "$member")"
  [[ -n "$dir" ]] || die "$member is no workspace member"
  server_dirs+=("$dir")
done <<< "$SERVER_MEMBERS"
SOURCE_READS="$(source_reads ${server_dirs[@]+"${server_dirs[@]}"})"
GATE_READS="$(gate_reads)"
readonly SERVER_MEMBERS SOURCE_READS GATE_READS
case "$mode" in
all)
  emit_all
  echo "perf=true"
  echo "perf_reason=a push to main and a dispatch measure every time"
  ;;
diff)
  if [[ "$worktree" == true ]]; then
    PIN_LINES="$(pin_lines "$base" "")"
    GATE_JOBS_CHANGED="$(gate_jobs_changed "$base" "")"
    {
      git diff --no-renames --name-only "$base" --
      git ls-files --others --exclude-standard
    } | sort -u | decide
  else
    PIN_LINES="$(pin_lines "$base" "$head")"
    GATE_JOBS_CHANGED="$(gate_jobs_changed "$base" "$head")"
    git diff --no-renames --name-only "$base" "$head" | decide
  fi
  ;;
self-test) self_test ;;
*) usage ;;
esac
