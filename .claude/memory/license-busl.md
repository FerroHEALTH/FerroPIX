---
name: license-busl
description: "FerroPIX is under the Business Source License 1.1 on the FerroHEALTH terms, Cadasto B.V. the Licensor, Apache 2.0 the Change License; its crates ihe-iti and nl-generic-functions are MIT OR Apache-2.0 from 0.42.1 (owner 2026-12-12); every first-party file carries the SPDX header"
metadata:
  type: project
---

<!-- SPDX-FileCopyrightText: Cadasto B.V. -->
<!-- SPDX-License-Identifier: BUSL-1.1 -->

FerroPIX's own code and text are under the Business Source License 1.1, the
terms every FerroHEALTH product uses. Cadasto B.V. is the Licensor and
handles the business side (info@cadasto.com); the maintainer handles the
technical side.

The owner decided on 2026-12-12 that the crates FerroPIX publishes
(`ihe-iti`, `nl-generic-functions`) move to the dual licence MIT OR
Apache-2.0 for every version from 0.42.1 on; the versions published before
it stay BUSL-1.1 as published. The same decision moves the family's other
published library crates (FerroAUDIT, FerroBRIDGE, FerroEHR, FerroTERM) to
the same form, and keeps the servers, the consoles and the
`ferrohealth-*` platform crates on BUSL-1.1.

**How to apply:**

- Every first-party file carries `SPDX-FileCopyrightText: Cadasto B.V.`; a
  file under `crates/ihe-iti/` or `crates/nl-generic-functions/` carries
  `SPDX-License-Identifier: MIT OR Apache-2.0` and every other one
  `SPDX-License-Identifier: BUSL-1.1`. `scripts/checks/versions.sh` fails on
  a missing header, another claim, an open crate manifest that does not
  name the dual licence or package both texts, and any other manifest that
  leaves BUSL-1.1.
- `LICENSE` names Apache 2.0 as the Change License; the crates'
  `LICENSE-APACHE` and `LICENSE-MIT` are their own licence texts.
- Vendored material keeps its upstream terms, recorded in each
  `PROVENANCE.md`; `deny.toml` admits the dependency licences.
- A contribution is licensed under the terms of the tree it lands in, MIT OR
  Apache-2.0 in the two crates and BUSL-1.1 elsewhere, with the relicensing
  grant to the Licensor in both (CONTRIBUTING.md § Licensing of
  contributions); opening the pull request accepts them.
