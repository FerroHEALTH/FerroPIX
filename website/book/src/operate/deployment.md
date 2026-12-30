<!-- SPDX-FileCopyrightText: Cadasto B.V. -->
<!-- SPDX-License-Identifier: BUSL-1.1 -->

# Deployment

**Audience:** operators who run the server from its image or the compose
quickstart. [The Helm chart](helm-chart.md) covers Kubernetes.

The server ships as a container image, `ghcr.io/ferrohealth/ferropix`, for
`linux/amd64` and `linux/arm64`, and as a static Linux binary per
architecture attached to each GitHub release. The operator console has an
image of its own, `ghcr.io/ferrohealth/ferropix-console`, published by the
same release ([Running the console](console-deployment.md#the-image)), and the Helm
chart, `oci://ghcr.io/ferrohealth/charts/ferropix`, runs both on Kubernetes
([The Helm chart](helm-chart.md)). Every release publishes all of them,
built at SLSA Build Level 3 ([Verifying an image](#verifying-an-image)).

The two crates deploy inside your own application: they build with the
Rust toolchain your application uses, at or above the minimum supported
Rust version in
[Conformance and specification pins](../evaluate/conformance.md#the-toolchain),
and need nothing at run time beyond the servers they call.

## What the server runs beside

- **the clinical systems that feed and ask it,** FerroEHR and FerroFED
  among them ([What FerroPIX is](../evaluate/what-ferropix-is.md));
- **a PostgreSQL 19 or 18 database** that holds the cross-reference, reached as a
  role that is no superuser (the server refuses one at boot, because a
  superuser reads every schema);
- **an authorization server** whose access tokens it reads, and whose
  metadata it reads once at start;
- **an ATNA audit repository** that receives its BALP records; until one is
  configured the records wait in the spool;
- **a FHIR R4 terminology server**, such as FerroTERM, when the HL7 v2
  face is on: it translates every v2 table value
  ([The HL7 v2 face](../integrate/hl7v2-face.md#the-terminology-server));
- **the operator console**, its own image, which reads the server's
  operator API with a signed-in steward's token.

## The image

| Property | Value |
|---|---|
| Base | `gcr.io/distroless/static-debian13:nonroot`, pinned by digest: no shell, no package manager |
| Entrypoint | `/usr/local/bin/ferropix`, default job `serve` |
| User | `65532:65532` |
| Ports | `8080/tcp` (HTTP, `FERROPIX__SERVER__LISTEN=0.0.0.0:8080`), `2575/tcp` (the MLLP listener of `[hl7v2]`, when you turn it on) |
| State | `/var/lib/ferropix`, owned by `65532`: the audit spool under `audit/` (mode `0700`) and the usage report's instance id |
| Health | `HEALTHCHECK` runs `ferropix healthcheck`, which asks `GET /health/readiness` over loopback and exits 0 on `200` |

Nothing is compiled inside the image: the release lane builds the binary
and the image copies it. Configure the server with a mounted TOML file
named by `FERROPIX_CONFIG` and with `FERROPIX__<SECTION>__<KEY>` variables
([Configuration](configuration.md)); every secret is a file its `_file`
sibling names. Run the root filesystem read-only and mount a volume at
`/var/lib/ferropix`. A Kubernetes Job runs `db migrate` by setting `args:`
alone.

Tags: `<version>` for every release, and `<major>.<minor>` and `latest`
for a release that is not a pre-release. A tag is applied only after the
image passed the release's vulnerability gate, and tags move, so pin the
digest the release names.

## Disk latency

Every audited request answers only once its BALP record is on disk. A
request that changes the cross-reference keeps its record in PostgreSQL,
in its own transaction, so it waits for one flush: PostgreSQL's commit. A
read keeps its record in the spool, which writes the records that arrive
together to one segment file, flushes it with `fsync`, renames it and
flushes the directory. So a write's latency follows PostgreSQL's disk and a
read's the volume that holds the spool (`/var/lib/ferropix/audit`,
`[audit] spool_dir`). A flush that takes 100 ms holds every read whose
record is queued behind it, while the median stays where it was. A read
whose record is not stored within `[audit] spool_write_timeout` (2 seconds)
is recorded as refused and answers `503`.

Put the spool on a disk whose flushes are short and steady, such as a local
SSD. A network disk whose flush latency spikes shows up as a long tail on
every route at the same moment.
Do not put the spool on `tmpfs`: a record must survive a restart until the
repository has it (ITI TF-2 §3.20.4.1.1).

## What FerroPIX stores

The server keeps its state in the places below, and the console keeps none.

| Store | What it holds | How you keep it |
|---|---|---|
| PostgreSQL, schema `pix` | The cross-reference and its history: identifier domains, source records and their versions, the identifiers each version carries, persons, links, candidates, merges, pseudonymisation domains and pseudonyms, the numbers many persons hold, the steward actions, the PMIR subscriptions, the HL7 v2 receipts, the outbox of ITI-93, ITI-10 and XCPD messages, the write audit records waiting in `audit_outbox` and the refused ones in `audit_quarantine`, and the id of the sealing key | [Back it up](backup.md) as a whole database, or with its two extensions. The identifiers of a sensitive domain, the messages and the audit records in it are sealed and open only with the sealing key; names, birth dates and addresses are plain ([The store](configuration.md#the-store)). |
| The sealing key, the file `db.data_key_file` names | The key the identifiers and the sealed rows are written under | Keep it in your secret store, apart from the dumps. Losing it loses every sealed identifier; `db reseal` rotates it. |
| The journal of erasures, the directory `erasure.journal` names, and its key | One sealed line for each erasure, when you keep one | A volume of its own, never in one snapshot with the database ([Back up and restore](backup.md)). |
| `/var/lib/ferropix` (`[audit] spool_dir` and `[usage_report] state_dir`) | The audit records of reads waiting for the repository, and the usage report's instance id | A persistent volume on a disk with short flushes, never `tmpfs` ([Disk latency](#disk-latency)). It carries across a restart and an upgrade. |

The console keeps its sessions in its own memory and writes no file
([Running the console](console-deployment.md)).

## Verifying an image

Each image index and both platform manifests carry SLSA provenance, and
each manifest an SPDX SBOM, as attestations signed through Sigstore by the
reusable release workflow. Verify an image against that workflow:

```sh
gh attestation verify oci://ghcr.io/ferrohealth/ferropix:<version> \
  --repo FerroHEALTH/FerroPIX \
  --signer-workflow FerroHEALTH/FerroPIX/.github/workflows/release-image.yml
```

A release tarball verifies the same way against `release-build.yml`, and
the `.sha256sum` beside it detects a damaged download. Each release also
attaches its vulnerability record: every finding of a scan of the image and
the binaries, at every severity, with the OpenVEX statement that judges it.

## The compose quickstart

`compose.yaml` runs the published image beside PostgreSQL and a
development OpenID Provider. It is one self-contained file: the server's
configuration and the database role are inlined as Compose configs, so it
needs Docker Compose 2.23.1 or newer and no checkout, and every release
attaches it with its `.sha256sum`. The
[quickstart](../integrate/getting-started.md) walks through it, from the
download and the secret files to a first feed and query; CI runs those
steps over the repository's `compose.yaml`, the file a release attaches, on
every change. `FERROPIX_VERSION` picks the image tag, the release the file
names by default.

| Profile | What it adds |
|---|---|
| none | the server, PostgreSQL 19, the development issuer and the audit sink |
| `console` | the operator console on `http://localhost:3000/` |
| `hl7v2` | FerroTERM, the terminology server the HL7 v2 face needs, reading the three packages under `./terminology` (`FERROPIX_TERMINOLOGY_DIR`), which the header of `compose.yaml` fetches; set `FERROPIX__HL7V2__ENABLED=true` and `FERROPIX__TERMINOLOGY__ENDPOINT__URL=http://localhost:8280/r4` to switch the face on |

- **Hardening.** The server runs with a read-only root filesystem, every
  capability dropped, `no-new-privileges`, a `tmpfs` for `/tmp`, and its
  state on a named volume.
- **HTTPS.** To serve another machine, run the
  [Caddy overlay](proxy.md) on this file.
- **Health.** `compose.yaml` declares the healthcheck of the server and of
  the console on the service, the same check their images carry, so
  `podman compose up --wait` waits for the same readiness `docker compose`
  does: Podman runs the published images without their own healthcheck.
- **Secrets.** All four are files under `./secrets`, mounted under
  `/run/secrets/`, never environment variables. Compose ignores
  `uid`, `gid` and `mode` on a secret that comes from a file and mounts the
  file as it is, so each file is `0644` for the server (uid 65532) to read,
  and `./secrets` is `0700`, which keeps other users of the machine out. The
  database URL names
  `sslmode=verify-full` and `sslrootcert=/etc/dev-ca/ca.pem`. PostgreSQL creates the
  `ferropix` role from `ferropix-db-password` on its first start
  (the `ferropix-role` config, a copy of `docker/postgres/10-ferropix-role.sh`).
- **Ports.** Every port binds `127.0.0.1`; set `FERROPIX_BIND_HOST` to
  publish on another interface.
- **The issuer.** The server accepts a plain `http` issuer only on
  loopback, so the development provider owns the network namespace and the
  server joins it. The server, your shell and your browser all reach it at
  `http://localhost:8180/ferropix`. It signs any client credentials
  request, and its login form signs in any user name you type as a data
  steward: a development issuer, never for real data. For a deployment,
  name your own `https` issuer in an `[auth.issuer.<name>]` table.
- **The audit sink.** The server writes a BALP `AuditEvent` for every
  transaction and keeps it in its spool until an Audit Record Repository
  takes it. Once the spool is full (`audit.spool_max_size`, 64 MiB by
  default) it refuses every request with `503`, so without a repository a
  quickstart left running stops answering after about 30 000 audited
  requests ([#986](https://github.com/FerroHEALTH/FerroPIX/issues/986)).
  The `audit-sink` service is nginx, answering each record `201 Created` over
  the ATX: FHIR Feed of ITI-20 and keeping none
  (`docker/quickstart/audit-sink.conf`), over TLS 1.3 alone under the
  development CA below. The server trusts that CA through
  `audit.endpoint.tls.trust_roots_without_revocation_file`. For a deployment, point
  `[audit.endpoint]` at your own repository
  ([Configuration](configuration.md#audit)).
- **The development CA.** The production profile sends audit records over
  `https` alone and reaches PostgreSQL only under `sslmode=verify-full`, so
  the one-shot `dev-tls` service, on the PostgreSQL image with no network,
  makes a development CA and two certificates from it, one for
  `audit-sink` and one for `postgres`, then discards the CA's key
  (`docker/quickstart/dev-tls.sh`). The server finds the CA at
  `/etc/dev-ca/ca.pem`. It is for synthetic data on your own machine.
- **The database's TLS.** PostgreSQL runs with `ssl=on` and
  `ssl_min_protocol_version=TLSv1.3`, its key owned by `postgres` at mode
  `0600`, and its client authentication
  (`docker/postgres/pg_hba.conf`) refuses a connection over the network
  without TLS. The server verifies the certificate chain and the name
  `postgres`. The tour checks that every connection of the server is TLS 1.3
  in `pg_stat_ssl`. For a deployment, give the URL your own database's name
  and root ([Configuration](configuration.md#db)).
- **The console.** The `console` profile runs the operator console beside
  the server on `http://localhost:3000/`, in the same network namespace,
  signed in through the development issuer; it needs a fifth secret,
  `secrets/console-oidc-client-secret`. The quickstart mounts the operator
  API the console reads.
- **The usage report** is on and states `compose`; set
  `FERROPIX__USAGE_REPORT__ENABLED=false` in your shell or a `.env` file to
  switch it off ([Configuration](configuration.md#usage_report)).

## Building the image locally

`scripts/release/stage-dist.sh <version>` downloads the musl binaries of a
published release, checks each against its published checksum and stages
them with the state tree under `dist/`. To package a build of your own,
stage its binary instead:

```sh
cargo build --release --locked -p ferropix-server --target x86_64-unknown-linux-musl
mkdir -p dist/linux_amd64
install -m 0555 target/x86_64-unknown-linux-musl/release/ferropix dist/linux_amd64/
scripts/release/stage-dist.sh tree
docker buildx build -f docker/Dockerfile --platform linux/amd64 \
  -t ghcr.io/ferrohealth/ferropix:<version> --load .
```
