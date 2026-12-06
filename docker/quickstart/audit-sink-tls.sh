#!/bin/sh
# SPDX-FileCopyrightText: Cadasto B.V.
# SPDX-License-Identifier: BUSL-1.1
#
# The quickstart audit sink's TLS (compose.yaml, the `audit-sink-tls`
# service), run once by each `docker compose up`. The quickstart's server runs
# the production profile, which sends audit records over https alone, so this
# makes a development CA, NOT for anything real, and with it a certificate
# for the name `audit-sink`: the certificate and its key go onto the
# audit-sink-tls volume the sink mounts, the CA's certificate onto the
# audit-ca volume the server trusts, and the CA's key is discarded. A pair
# already on the volumes is kept. No specification governs this: our own
# design.
set -eu

if [ -f /tls/sink.pem ] && [ -f /tls/sink-key.pem ] && [ -f /ca/ca.pem ]; then
  exit 0
fi
work="$(mktemp -d)"
trap 'rm -rf "$work"' EXIT
openssl req -x509 -newkey ec -pkeyopt ec_paramgen_curve:prime256v1 -nodes -days 3650 \
  -subj /CN=ferropix-quickstart-audit-ca -keyout "$work/ca-key.pem" -out "$work/ca.pem" 2> /dev/null
openssl req -new -newkey ec -pkeyopt ec_paramgen_curve:prime256v1 -nodes \
  -subj /CN=audit-sink -keyout "$work/sink-key.pem" -out "$work/sink.csr" 2> /dev/null
printf '%s\n' 'subjectAltName = DNS:audit-sink' 'basicConstraints = critical, CA:FALSE' \
  'keyUsage = critical, digitalSignature' 'extendedKeyUsage = serverAuth' > "$work/sink.ext"
openssl x509 -req -in "$work/sink.csr" -CA "$work/ca.pem" -CAkey "$work/ca-key.pem" \
  -set_serial 1 -days 3650 -extfile "$work/sink.ext" -out "$work/sink.pem" 2> /dev/null
# The sink runs as the nginx user and the server as uid 65532; neither can
# take ownership here, so the files are readable by every user of the volume.
chmod 0444 "$work/sink.pem" "$work/sink-key.pem" "$work/ca.pem"
cp -f "$work/sink.pem" "$work/sink-key.pem" /tls/
cp -f "$work/ca.pem" /ca/
