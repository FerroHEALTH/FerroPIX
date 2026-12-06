#!/bin/sh
# SPDX-FileCopyrightText: Cadasto B.V.
# SPDX-License-Identifier: BUSL-1.1
#
# The quickstart's development TLS (compose.yaml, the `dev-tls` service), run
# once by each `docker compose up`. The quickstart's server runs the
# production profile, which sends audit records over https alone and reaches
# PostgreSQL only under sslmode=verify-full, so this makes a development CA,
# NOT for anything real, and with it two server certificates: one for the
# name `audit-sink`, onto the audit-sink directory the sink mounts, and one
# for the name `postgres`, onto the postgres directory the database mounts.
# The CA's certificate goes onto the ca directory the server trusts, and the
# CA's key is discarded. A full set already in place is kept; a partial one
# is made again from a new CA, since the old CA's key is gone.
#
#   dev-tls.sh [ROOT]   write under ROOT/audit-sink, ROOT/postgres, ROOT/ca
#
# Run as root (the compose service), it hands PostgreSQL's key to the
# postgres user at mode 0600, which the server requires of a key it owns
# (PostgreSQL 19 documentation, section 18.9.1). No specification governs
# the rest: our own design.
set -eu

root="${1:-}"
if [ -f "$root/audit-sink/sink.pem" ] && [ -f "$root/audit-sink/sink-key.pem" ] \
  && [ -f "$root/postgres/server.pem" ] && [ -f "$root/postgres/server-key.pem" ] \
  && [ -f "$root/ca/ca.pem" ]; then
  exit 0
fi
umask 077
work="$(mktemp -d)"
trap 'rm -rf "$work"' EXIT
openssl req -x509 -newkey ec -pkeyopt ec_paramgen_curve:prime256v1 -nodes -days 3650 \
  -subj /CN=ferropix-quickstart-dev-ca -keyout "$work/ca-key.pem" -out "$work/ca.pem" 2> /dev/null

# issue NAME FILE: a certificate for the DNS name NAME, as FILE.pem with its
# key FILE-key.pem, signed by the CA above.
serial=0
issue() {
  # POSIX sh has no local: the names hold the last call's arguments.
  cert_name="$1"
  cert_file="$2"
  serial=$((serial + 1))
  openssl req -new -newkey ec -pkeyopt ec_paramgen_curve:prime256v1 -nodes \
    -subj "/CN=$cert_name" -keyout "$work/$cert_file-key.pem" -out "$work/$cert_file.csr" 2> /dev/null
  printf '%s\n' "subjectAltName = DNS:$cert_name" 'basicConstraints = critical, CA:FALSE' \
    'keyUsage = critical, digitalSignature' 'extendedKeyUsage = serverAuth' > "$work/$cert_file.ext"
  openssl x509 -req -in "$work/$cert_file.csr" -CA "$work/ca.pem" -CAkey "$work/ca-key.pem" \
    -set_serial "$serial" -days 3650 -extfile "$work/$cert_file.ext" -out "$work/$cert_file.pem" 2> /dev/null
}
issue audit-sink sink
issue postgres server

# The sink runs as the nginx user and the server as uid 65532; neither can
# take ownership here, so their files are readable by every user of the volume.
for file in audit-sink/sink.pem audit-sink/sink-key.pem ca/ca.pem postgres/server.pem; do
  rm -f "$root/$file"
  cp "$work/${file#*/}" "$root/$file"
  chmod 0444 "$root/$file"
done
rm -f "$root/postgres/server-key.pem"
cp "$work/server-key.pem" "$root/postgres/server-key.pem"
chmod 0600 "$root/postgres/server-key.pem"
if [ "$(id -u)" = 0 ]; then
  chown postgres:postgres "$root/postgres/server-key.pem"
fi
