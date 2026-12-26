<!-- SPDX-FileCopyrightText: Cadasto B.V. -->
<!-- SPDX-License-Identifier: BUSL-1.1 -->

# Provenance: the Kubernetes JSON schemas

Vendored verbatim by `scripts/vendor/kubernetes-schemas.sh`. Never edit a
file here: change the pin in docs/VERSIONS.md and re-run the script. The
files keep their upstream terms and are not covered by the project's licence.

- Source: <https://github.com/yannh/kubernetes-json-schema>, made from the OpenAPI document of each
  Kubernetes release
- Pin: commit `d1c4696e4196b30341bd6831f1eaead0585ce936`
- Kubernetes: 1.31.0 1.34.0, the versions `deploy/helm/validate.sh` names
- Fetched: 2026-12-26
- Upstream licence: the Apache License 2.0 (`LICENSE`)
- Layout: the upstream paths, unchanged; the kinds the chart renders
- Files: 13
- Tree digest (sha256 over the sorted per-file `sha256  path` listing,
  `PROVENANCE.md` excluded): `a191fb1c691b3eda7b0a5764b554acb0b81673265833b9a0b26d2a583e9ac809`
- Read by: `deploy/helm/validate.sh`, which checks the digest on every run
