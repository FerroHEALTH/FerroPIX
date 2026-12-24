#!/usr/bin/env bash
# SPDX-FileCopyrightText: Cadasto B.V.
# SPDX-License-Identifier: BUSL-1.1
#
# https.sh: the compose quickstart behind Caddy (compose.caddy.yaml), on
# localhost with Caddy's own CA (no specification governs this: our own
# design).
#
#   scripts/quickstart/https.sh
#
# The `quickstart` job of ci.yml runs it after scripts/quickstart/tour.sh,
# whose secrets it uses, and it starts from empty volumes. It holds what the
# book's page "Serve it over HTTPS" promises:
# a steward signs in over HTTPS and reads the overview, a source feeds a
# patient with a token for the address it calls, the FHIR face answers, no
# port but Caddy's is open, plain http goes to https, Caddy runs as an
# ordinary user, and its log names no address. It needs docker compose, curl
# and jq. It removes nothing: `docker compose -f compose.yaml -f
# compose.caddy.yaml --profile console down --volumes` does.

set -euo pipefail

cd "$(dirname "${BASH_SOURCE[0]}")/../.."

# A throwaway run on synthetic data sends no usage report.
export FERROPIX__USAGE_REPORT__ENABLED=false

readonly BASE=https://localhost
readonly compose=(docker compose -f compose.yaml -f compose.caddy.yaml --profile console)
work="$(mktemp -d)"
trap 'rm -r "$work"' EXIT

fail() {
  echo "https: $*" >&2
  exit 1
}

docker compose --profile console down --volumes --remove-orphans
"${compose[@]}" up --wait
"${compose[@]}" cp caddy:/data/caddy/pki/authorities/local/root.crt "$work/root.crt"
export CURL_CA_BUNDLE="$work/root.crt"

curl --fail-with-body -s -o /dev/null "$BASE/up"
curl --fail-with-body -s "$BASE/fhir/metadata" -H 'Accept: application/fhir+json' \
  | jq -e '.resourceType == "CapabilityStatement"' > /dev/null || fail "the FHIR face did not answer"

# A source's token names the FHIR base the source calls as its audience. A
# refusal below says what came back, never the token.
status="$(curl -s -o "$work/token.json" -w '%{http_code}' "$BASE/ferropix/token" \
  -d grant_type=client_credentials -d client_id=quickstart-source -d client_secret=any \
  -d 'scope=system/Patient.cud')"
token="$(jq -r '.access_token // empty' "$work/token.json")" || token=""
[[ "$status" == 200 && -n "$token" ]] || fail "the provider answered $status and gave a source no token"
# NOTE: RFC 7519 section 4.1.3: `aud` is an array of strings, or one string for a single audience.
audience="$(cut -d. -f2 <<< "$token" | tr '_-' '/+' | jq -Rr '@base64d | fromjson | [.aud] | flatten | join(" ")')" ||
  fail "the claims of a source's token do not read as JSON"
[[ "$audience" == "$BASE/fhir" ]] || fail "a source's token names the audience '$audience' and not '$BASE/fhir'"
status="$(curl -s -o "$work/fed.json" -w '%{http_code}' -X PUT \
  "$BASE/fhir/Patient?identifier=urn:oid:2.999.1.1|H-100002" \
  -H "Authorization: Bearer $token" -H 'Content-Type: application/fhir+json' --data-binary '{
    "resourceType": "Patient",
    "identifier": [{ "system": "urn:oid:2.999.1.1", "value": "H-100002" }],
    "name": [{ "family": "Proefsma", "given": ["Bram"] }],
    "birthDate": "1972-05-06"
  }')"
if [[ "$status" != 20[01] ]] ||
  ! jq -e '.issue[0].severity == "information"' "$work/fed.json" > /dev/null; then
  fail "a source's feed was answered $status: $(head -c 600 "$work/fed.json")"
fi

for closed in 3000 8080 8180 2575 5432; do
  status=0
  curl -s -o /dev/null --max-time 5 "http://localhost:$closed/" || status=$?
  # NOTE: curl's manual, EXIT CODES: 7, "Failed to connect to host".
  [[ "$status" -eq 7 ]] || fail "port $closed is open beside Caddy (curl exit $status)"
done
[[ "$(curl -s -o /dev/null -w '%{redirect_url}' http://localhost/sign-in)" == "$BASE/sign-in" ]] ||
  fail "Caddy does not send http to https"
# The operator API and the health routes are the server's own, for the
# console and the healthcheck.
[[ "$(curl -s -o /dev/null -w '%{http_code}' "$BASE/operator/overview")" == 404 ]] ||
  fail "the operator API is reachable through Caddy"

# The steward's sign-in, as a browser does it.
visit() { curl -s -o /dev/null -w '%{redirect_url}' -b "$work/jar" -c "$work/jar" "$@"; }
authorize="$(visit "$BASE/login?return=%2F")"
[[ "$authorize" == "$BASE/ferropix/authorize?"* ]] || fail "the console sent the steward to ${authorize%%\?*}"
callback="$(visit --data-urlencode username=quickstart-steward -d claims= "$authorize")"
[[ "$callback" == "$BASE/auth/callback?"* ]] || fail "the provider sent the steward to ${callback%%\?*}"
[[ "$(visit "$callback")" == "$BASE/" ]] || fail "the console began no session"
answer="$(curl -s -o "$work/overview.html" -w '%{http_code}, %{content_type}, %{size_download} bytes' \
  -b "$work/jar" "$BASE/")"
# The page object of an Inertia page stands in one script element.
page="$(sed -n 's#.*<script data-page="app" type="application/json">\(.*\)</script><div.*#\1#p' "$work/overview.html" \
  | jq -r .component)"
[[ "$page" == Overview ]] || fail "the steward read the page '$page' and not the overview ($answer)"
# A cookie jar's fourth column says whether the cookie is Secure.
awk '!/^# / && NF && $4 != "TRUE" { exit 1 }' "$work/jar" || fail "a cookie is not Secure"

[[ "$("${compose[@]}" exec -T caddy id -u)" == 65532 ]] || fail "Caddy does not run as an ordinary user"
"${compose[@]}" logs --no-color --no-log-prefix caddy > "$work/caddy.log" 2>&1
if grep -qE '[?&](code|state)=|"uri"' "$work/caddy.log"; then
  fail "Caddy's log names a request's address"
fi
echo "https: a steward signs in over HTTPS, and no port but Caddy's is open."
