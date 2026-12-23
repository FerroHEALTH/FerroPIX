# syntax=docker/dockerfile:1
# SPDX-FileCopyrightText: Cadasto B.V.
# SPDX-License-Identifier: BUSL-1.1
# The FerroPIX operator console image: one static binary on distroless
# static, per platform, with the pages' bundle (public/) and the root view
# (resources/views/) it serves beside it under /app. Nothing is compiled
# here, and the image carries no Node runtime: the pages render in the
# browser. The release
# lane (.github/workflows/release-console.yml) builds and attests the musl
# binaries and stages them under dist/console/ before this file is built for
# linux/amd64 and linux/arm64. The root .dockerignore holds the build context
# to dist/.
#
# Build from a staged dist/console tree, at the repository root:
#   docker buildx build -f docker/console/Dockerfile --platform linux/arm64 .

# distroless static: ca-certificates, tzdata, an /etc/passwd carrying the
# nonroot user (uid 65532), a /tmp, no shell and no package manager. The same
# base and index digest as docker/Dockerfile: docs/VERSIONS.md pins it,
# scripts/checks/versions.sh holds both files to that row and
# scripts/checks/pin-freshness.sh reads the tag's digest every week.
# https://github.com/GoogleContainerTools/distroless
FROM gcr.io/distroless/static-debian13:nonroot@sha256:8ce6dd87e9823c5b48dcfb2c8604714ccb351ce59607327bcc4957448da279b5

# The platform of the manifest being built, set by buildx per platform.
# https://docs.docker.com/reference/dockerfile/#automatic-platform-args-in-the-global-scope
ARG TARGETOS
ARG TARGETARCH

# Root-owned, executable, and not writable by the runtime user.
COPY --chmod=0555 dist/console/${TARGETOS}_${TARGETARCH}/ferropix-console /usr/local/bin/ferropix-console

# The tree Laravel for Rust reads from its working directory, read-only.
COPY --chmod=0555 dist/console/${TARGETOS}_${TARGETARCH}/public /app/public
COPY --chmod=0555 dist/console/${TARGETOS}_${TARGETARCH}/resources /app/resources
WORKDIR /app

# The image listens on every interface on the documented port. Laravel for
# Rust reads APP_*, SERVER_* and LOG_*; the console's own file is the one
# FERROPIX_CONSOLE_CONFIG names, with FERROPIX_CONSOLE__<SECTION>__<KEY>
# overrides, and every secret is read from the file its `_file` sibling names.
# LOG_FORMAT=json writes one object per line.
ENV APP_ENV=production APP_DEBUG=false LOG_FORMAT=json SERVER_HOST=0.0.0.0 SERVER_PORT=3000
EXPOSE 3000/tcp

# Numeric on purpose: the kubelet cannot resolve a user name against an image
# it does not read, so `runAsNonRoot: true` refuses a named USER.
USER 65532:65532

# The base has no shell and no HTTP client, so the probe is the binary's own
# `healthcheck` job: it asks GET /up on SERVER_PORT over loopback and
# exits 0 on 200, 1 otherwise. Kubernetes ignores the instruction and keeps
# its own probes.
HEALTHCHECK --interval=30s --timeout=5s --start-period=15s --retries=3 \
    CMD ["/usr/local/bin/ferropix-console", "healthcheck"]

# Exec form: the binary is PID 1 and receives SIGTERM itself.
ENTRYPOINT ["/usr/local/bin/ferropix-console"]

# Build-independent labels only. The release lane sets the version, revision
# and created labels at build time and mirrors every label as an index
# annotation, which is what GHCR reads for the package page.
LABEL org.opencontainers.image.title="FerroPIX Console" \
      org.opencontainers.image.description="The FerroPIX operator console: the data steward's tool over the server's operator API" \
      org.opencontainers.image.url="https://ferropix.eu" \
      org.opencontainers.image.documentation="https://ferropix.eu/docs/operate/console.html" \
      org.opencontainers.image.source="https://github.com/FerroHEALTH/FerroPIX" \
      org.opencontainers.image.vendor="Cadasto B.V." \
      org.opencontainers.image.authors="Cadasto B.V. <info@cadasto.com>" \
      org.opencontainers.image.licenses="BUSL-1.1" \
      org.opencontainers.image.base.name="gcr.io/distroless/static-debian13:nonroot"
