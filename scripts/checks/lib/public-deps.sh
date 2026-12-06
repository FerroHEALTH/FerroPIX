# SPDX-FileCopyrightText: Cadasto B.V.
# SPDX-License-Identifier: BUSL-1.1
# shellcheck shell=bash
# The public dependencies of a published crate and the compatibility line each
# is required on, shared by crate-version-guard.sh and semver.sh (#586).
#
# Moving a public dependency to an incompatible version breaks the crate: a
# type of the dependency that the crate exposes becomes another type, so a
# consumer that built before fails to build, which is the breaking change
# The Cargo Book, "SemVer Compatibility" (introduction), defines
# (<https://doc.rust-lang.org/cargo/reference/semver.html>). cargo-semver-checks
# lists "breaking type changes" among what it does not catch (its README,
# <https://github.com/obi1kenobi/cargo-semver-checks>),
# so the two scripts compare these lines themselves. A public dependency is one
# of the families whose types `ihe-iti` and `nl-generic-functions` expose
# (`ihe-atna`, `ferrohealth-*`, `fhir-types`, `fhir-search`, `hl7v2-types`,
# `ferrobridge-*`) or a sibling of this workspace. Every normal dependency of
# those names counts, optional ones included: no specification says which
# items a crate exposes, so the rule assumes it exposes them all, our own
# design.

# Whether crate $1 is a public dependency of the crates of this line.
public_dependency() {
  local crate="$1"
  case "$crate" in
    ihe-atna | ferrohealth-* | fhir-types | fhir-search | hl7v2-types | ferrobridge-*) return 0 ;;
    *) ;;
  esac
  [[ -f "crates/$crate/Cargo.toml" ]]
}

# The compatibility line of requirement $1, as Cargo reads a caret or an exact
# requirement: the major, `0.Y` while the major is 0, and `0.0.Z` while the
# minor is 0 too.
compat_line() {
  local version="${1#[=^~]}" major minor patch
  IFS=. read -r major minor patch <<<"$version"
  if [[ "$major" != "0" ]]; then
    echo "$major"
  elif [[ "${minor:-0}" != "0" ]]; then
    echo "0.$minor"
  else
    echo "0.0.${patch:-0}"
  fi
}

# The `name requirement` pairs of the normal dependencies (target-specific
# ones included) of the member manifest $2, a `workspace = true` entry read
# from the `[workspace.dependencies]` table of the root manifest $1. An entry
# without a version (path-only) is left out.
manifest_requirements() {
  local root="$1" member="$2"
  awk '
    function requirement(line, s) {
      if (match(line, /version[[:space:]]*=[[:space:]]*"[^"]*"/) ||
          match(line, /^[A-Za-z0-9_-]+[[:space:]]*=[[:space:]]*"[^"]*"/)) {
        s = substr(line, RSTART, RLENGTH)
        sub(/^[^"]*"/, "", s)
        sub(/"$/, "", s)
        return s
      }
      return ""
    }
    FNR == 1 { file++ }
    /^\[/ { table = $0; next }
    !match($0, /^[A-Za-z0-9_-]+/) { next }
    { name = substr($0, 1, RLENGTH) }
    file == 1 && table == "[workspace.dependencies]" { root[name] = requirement($0) }
    file == 2 && (table == "[dependencies]" || table ~ /^\[target\..*\.dependencies\]$/) {
      if ($0 ~ /^[A-Za-z0-9_-]+\.workspace[[:space:]]*=[[:space:]]*true/ ||
          $0 ~ /^[A-Za-z0-9_-]+[[:space:]]*=[[:space:]]*\{.*workspace[[:space:]]*=[[:space:]]*true/) {
        used[name] = root[name]
      } else {
        used[name] = requirement($0)
      }
    }
    END { for (n in used) if (used[n] != "") print n, used[n] }
  ' "$root" "$member"
}

# The sorted `name line` pairs of the public dependencies among the
# `name requirement` pairs on stdin.
public_lines() {
  local name requirement
  while read -r name requirement; do
    public_dependency "$name" || continue
    echo "$name $(compat_line "$requirement")"
  done | LC_ALL=C sort
}

# The public dependencies both `name line` lists $1 (before) and $2 (after)
# name with a different line, as `name before->after` words. A dependency
# added or removed is left out: an added one breaks nothing, and a removed
# one leaves items cargo-semver-checks sees go.
moved_lines() {
  local before="$1" after="$2"
  LC_ALL=C join <(printf '%s\n' "$before") <(printf '%s\n' "$after") |
    awk '$2 != $3 { printf "%s%s %s->%s", sep, $1, $2, $3; sep = ", " }'
}
