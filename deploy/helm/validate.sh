#!/usr/bin/env bash
# SPDX-FileCopyrightText: Cadasto B.V.
# SPDX-License-Identifier: BUSL-1.1
#
# Validates the ferropix chart with no cluster:
#   1. helm lint over every value set under ci/;
#   2. helm template of each, every manifest held by kubeconform to the
#      vendored Kubernetes schemas (schemas/PROVENANCE.md) of the chart's
#      floor and of a newer release, with no download; a kind without a
#      vendored schema fails, and so do schemas that differ from their pin;
#   3. every FerroPIX container of every workload holds the Pod Security Standards
#      "Restricted" fields (runAsNonRoot, allowPrivilegeEscalation false,
#      drop ALL, seccomp RuntimeDefault) and a read-only root filesystem
#      (https://kubernetes.io/docs/concepts/security/pod-security-standards/);
#   4. every pod spec turns the Service environment variables off and, by
#      default, runs in its own user namespace with the Strict supplemental
#      groups policy; hostUsers true renders no field, and a value outside
#      each field's set refuses to render;
#   5. no Secret is rendered and no credential is a plain value: the
#      configuration names every secret by a `_file` path, judged leaf by
#      leaf, so `[db] url` is a credential, an endpoint table's `url` is one
#      only when it carries userinfo, and a password, client secret, client
#      identity or data key is one under any table;
#   6. the chart refuses to render without the Secrets it needs;
#   7. every FerroPIX container sets a memory and an ephemeral-storage limit,
#      so one pod cannot take its node's memory or disk.
#   8. the chart refuses to render without an issuer.
# deploy/helm/kind-check.sh installs the chart on a cluster for real, and
# deploy/helm/config-check.sh runs the images' config check over the renders.
# No specification governs this: our own design, after FerroEHR's.
#
#   deploy/helm/validate.sh [--self-test]
set -euo pipefail

here="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
chart="$here/ferropix"
versions=(1.31.0 1.34.0)

for tool in helm kubeconform; do
  command -v "$tool" > /dev/null || { echo "validate: $tool is not on PATH" >&2; exit 2; }
done

# shellcheck source=scripts/vendor/lib/corpus.sh
# shellcheck disable=SC1091 # shellcheck is not run with -x; the library is checked on its own
. "$here/../../scripts/vendor/lib/corpus.sh"
# shellcheck disable=SC2034 # corpus_pin_cell reads it
corpus_matrix="$here/../../docs/VERSIONS.md"
schemas="$here/schemas"

# Holds the schemas at `$1` to the digest docs/VERSIONS.md pins.
schemas_pinned() {
  local pin want got
  pin="$(corpus_pin_cell "Kubernetes JSON schemas")" || return 1
  want="$(corpus_pin_sha256 "$pin")" || return 1
  got="$(corpus_tree_digest "$1")" || return 1
  [[ "$got" == "$want" ]] ||
    { echo "validate: $1 has tree digest $got, docs/VERSIONS.md pins $want; run scripts/vendor/kubernetes-schemas.sh"; return 1; }
}

# Holds the manifests on standard input to the schemas of Kubernetes `$1`.
conforms() {
  local report
  report="$(kubeconform -strict -summary=false -kubernetes-version "$1" \
    -schema-location "$schemas/{{.NormalizedKubernetesVersion}}-standalone{{.StrictSuffix}}/{{.ResourceKind}}{{.KindSuffix}}.json" 2>&1)" && return 0
  echo "$report"
  if [[ "$report" == *"could not find schema"* ]]; then
    echo "validate: a kind has no vendored schema: name it in scripts/vendor/kubernetes-schemas.sh and run that"
  fi
  return 1
}

# Renders `chart` with the values file `values`.
render() {
  local chart="$1" values="$2"
  helm template ferropix "$chart" --namespace ferropix -f "$values"
}

# Prints each credential the rendered configuration on standard input sets
# as a plain value, as its dotted key: judged by the leaf and its table.
plain_credentials() {
  awk '
    match($0, /^[[:space:]]*\[+[^]]+\]+[[:space:]]*$/) {
      table = $0; gsub(/[][[:space:]]/, "", table); next
    }
    match($0, /^[[:space:]]*[a-z_]+ = "/) {
      key = $1; value = $0; sub(/^[^"]*"/, "", value)
      if (key ~ /^(password|password_hash|client_secret|client_identity|data_key)$/ ||
          (key == "url" && table == "db") ||
          (key == "url" && value ~ /^[a-z][a-z0-9+.-]*:\/\/[^\/@"]+@/)) {
        print (table == "" ? key : table "." key)
      }
    }
  '
}

# Checks the chart at `$1`; prints each fault and returns 1 on any.
check() {
  local target=$1 values rendered faults=0
  for values in "$here"/ci/*-values.yaml; do
    helm lint --quiet "$target" -f "$values" > /dev/null || { echo "validate: helm lint refuses $(basename "$values")"; faults=1; continue; }
    rendered="$(render "$target" "$values")"
    for version in "${versions[@]}"; do
      conforms "$version" <<< "$rendered" \
        || { echo "validate: kubeconform $version refuses $(basename "$values")"; faults=1; }
    done
    local containers restricted
    containers="$(grep -c 'image: "ghcr.io/ferrohealth/' <<< "$rendered" || true)"
    for field in 'allowPrivilegeEscalation: false' 'readOnlyRootFilesystem: true' 'runAsNonRoot: true' 'drop: \["ALL"\]' 'type: RuntimeDefault'; do
      restricted="$(grep -cE "^ {12}${field}|^ {14}${field}" <<< "$rendered" || true)"
      if [[ "$restricted" -lt "$containers" ]]; then
        echo "validate: $(basename "$values") renders a container without '$field'"
        faults=1
      fi
    done
    [[ "$containers" -ge 1 ]] || { echo "validate: $(basename "$values") renders no FerroPIX container"; faults=1; }
    local bounded
    bounded="$(awk '
      /^ +limits:$/ { depth = index($0, "l"); memory = 0; storage = 0; open = 1; next }
      open && match($0, /^ +/) && RLENGTH >= depth {
        if ($1 == "memory:") memory = 1
        if ($1 == "ephemeral-storage:") storage = 1
        next
      }
      open { if (memory && storage) n++; open = 0 }
      END { if (open && memory && storage) n++; print n + 0 }
    ' <<< "$rendered")"
    if [[ "$bounded" -lt "$containers" ]]; then
      echo "validate: $(basename "$values") renders a container without a memory and an ephemeral-storage limit"
      faults=1
    fi
    # The user namespace and the groups policy are held at their defaults in
    # every value set that leaves them alone; the kind check's sets hostUsers.
    local pods isolated fields=('enableServiceLinks: false')
    if ! grep -qE '^(hostUsers|supplementalGroupsPolicy):' "$values"; then
      fields+=('hostUsers: false' '  supplementalGroupsPolicy: Strict')
    fi
    pods="$(grep -c '^kind: Deployment$' <<< "$rendered" || true)"
    for field in "${fields[@]}"; do
      isolated="$(grep -cE "^ {6}${field}$" <<< "$rendered" || true)"
      if [[ "$isolated" -lt "$pods" ]]; then
        echo "validate: $(basename "$values") renders a pod without '${field#"${field%%[! ]*}"}'"
        faults=1
      fi
    done
    if grep -qE '^kind: Secret$' <<< "$rendered"; then
      echo "validate: $(basename "$values") renders a Secret; a credential is the deployer's own Secret"
      faults=1
    fi
    local plain
    plain="$(plain_credentials <<< "$rendered")"
    if [[ -n "$plain" ]]; then
      echo "validate: $(basename "$values") renders a credential as a plain value: ${plain//$'\n'/, }"
      faults=1
    fi
  done
  if helm template ferropix "$target" > /dev/null 2>&1; then
    echo "validate: the chart renders without the Secrets it needs"
    faults=1
  fi
  local defaults="$here/ci/default-values.yaml"
  if helm template ferropix "$target" -f "$defaults" --set-json 'config.auth.issuer=null' > /dev/null 2>&1; then
    echo "validate: the chart renders without an issuer"
    faults=1
  fi
  if grep -q 'hostUsers:' < <(helm template ferropix "$target" -f "$defaults" --set hostUsers=true); then
    echo "validate: hostUsers=true renders the field, which is the API default"
    faults=1
  fi
  if helm template ferropix "$target" -f "$defaults" --set-string hostUsers=no > /dev/null 2>&1; then
    echo "validate: the chart renders with hostUsers=no"
    faults=1
  fi
  if helm template ferropix "$target" -f "$defaults" --set supplementalGroupsPolicy=Loose > /dev/null 2>&1; then
    echo "validate: the chart renders with supplementalGroupsPolicy=Loose"
    faults=1
  fi
  if grep -q 'supplementalGroupsPolicy:' < <(helm template ferropix "$target" -f "$defaults" --set supplementalGroupsPolicy=); then
    echo "validate: an empty supplementalGroupsPolicy renders the field"
    faults=1
  fi
  return "$faults"
}

if [[ "${1:-}" = "--self-test" ]]; then
  work="$(mktemp -d)"
  trap 'rm -rf -- "$work"' EXIT
  # The schemas: a valid manifest passes; an unknown field, a wrong type and a
  # kind without a vendored schema are refused, on each version by name.
  service="$(printf '%s\n' 'apiVersion: v1' 'kind: Service' 'metadata:' '  name: probe' 'spec:' '  ports:' '    - port: 80')"
  for version in "${versions[@]}"; do
    conforms "$version" <<< "$service" > "$work/out" ||
      { echo "validate: self-test failed: $version refuses a valid Service" >&2; cat "$work/out" >&2; exit 1; }
    for case in 's/^spec:/specification: {}\nspec:/|additional properties' 's/80/eighty/|got string, want integer' \
      's/Service/Endpoints/|name it in scripts/vendor/kubernetes-schemas.sh'; do
      if perl -pe "${case%|*}" <<< "$service" | conforms "$version" > "$work/out"; then
        echo "validate: self-test failed: $version passed a manifest to refuse for '${case##*|}'" >&2
        exit 1
      fi
      grep -q -- "${case##*|}" "$work/out" || { echo "validate: self-test failed: the refusal did not say why" >&2; cat "$work/out" >&2; exit 1; }
    done
  done
  # A changed and a missing schema file each break the pin.
  schemas_pinned "$schemas" || exit 1
  for file in "v${versions[0]}" "v${versions[1]}"; do
    rm -rf "$work/schemas"
    cp -R "$schemas" "$work/schemas"
    file="$work/schemas/$file-standalone-strict/service-v1.json"
    echo >> "$file"
    if schemas_pinned "$work/schemas" > /dev/null; then echo "validate: self-test failed: an edited schema passed" >&2; exit 1; fi
    rm "$file"
    if schemas_pinned "$work/schemas" > /dev/null; then echo "validate: self-test failed: a missing schema passed" >&2; exit 1; fi
  done
  cp -R "$chart" "$work/ferropix"
  perl -0pi -e 's/readOnlyRootFilesystem: true/readOnlyRootFilesystem: false/g' "$work/ferropix/templates/_helpers.tpl"
  if check "$work/ferropix" > "$work/out" 2>&1; then
    echo "validate: self-test failed: a writable root filesystem passed" >&2
    exit 1
  fi
  grep -q "readOnlyRootFilesystem: true" "$work/out" || { echo "validate: self-test failed: the refusal did not say why" >&2; cat "$work/out" >&2; exit 1; }
  cp -R "$chart/." "$work/ferropix"
  perl -0pi -e 's/^enableServiceLinks: false\n//m' "$work/ferropix/templates/_helpers.tpl"
  if check "$work/ferropix" > "$work/out" 2>&1; then
    echo "validate: self-test failed: a pod with Service links passed" >&2
    exit 1
  fi
  grep -q "enableServiceLinks: false" "$work/out" || { echo "validate: self-test failed: the refusal did not say why" >&2; cat "$work/out" >&2; exit 1; }
  cp -R "$chart/." "$work/ferropix"
  perl -0pi -e 's/^(    memory: 512Mi\n)    ephemeral-storage: 256Mi\n/$1/m' "$work/ferropix/values.yaml"
  if check "$work/ferropix" > "$work/out" 2>&1; then
    echo "validate: self-test failed: a container without an ephemeral-storage limit passed" >&2
    exit 1
  fi
  grep -q "ephemeral-storage limit" "$work/out" || { echo "validate: self-test failed: the refusal did not say why" >&2; cat "$work/out" >&2; exit 1; }
  for case in '[db]|url = "postgresql://pix@db/pix"|db.url' \
    '[terminology.endpoint.credentials]|password = "s3cret"|terminology.endpoint.credentials.password' \
    '[audit.endpoint]|url = "https://user:pw@arr.example.org/fhir"|audit.endpoint.url'; do
    IFS='|' read -r table line want <<< "$case"
    got="$(printf '%s\n  %s\n' "$table" "$line" | plain_credentials)"
    [[ "$got" == "$want" ]] || { echo "validate: self-test failed: $want passed as no credential ($got)" >&2; exit 1; }
  done
  for case in '[terminology.endpoint]|url = "https://tx.example.org/fhir/r4"' '[audit.endpoint]|url = ""' \
    '[db]|url_file = "/run/secrets/ferropix/db-url"'; do
    IFS='|' read -r table line <<< "$case"
    got="$(printf '%s\n  %s\n' "$table" "$line" | plain_credentials)"
    [[ -z "$got" ]] || { echo "validate: self-test failed: $table $line was judged a credential" >&2; exit 1; }
  done
  echo "validate: self-test passed."
  exit 0
fi

schemas_pinned "$schemas"
check "$chart"
echo "validate: the chart lints, renders valid manifests on Kubernetes ${versions[*]}, holds the Restricted fields, bounds every container and renders no credential."
