---
name: ferroui-lockstep
description: "The operator console (owner 2026-10-21, the fifth FerroUI console) is built on FerroUI (@ferrohealth/ui on npm since 2026-12-18), pinned exactly, in the library's FerroPIX brand, and moves in lockstep with every other console on each FerroUI release; a gap is filed and built in FerroUI (owner 2026-10-18)"
metadata:
  type: project
---

<!-- SPDX-FileCopyrightText: Cadasto B.V. -->
<!-- SPDX-License-Identifier: BUSL-1.1 -->

FerroPIX gets an operator console (owner, 2026-10-21): `app/ferropix-console`
(named so by the family rollout, FerroHEALTH/FerroUI#161), its own binary and
image, the fifth FerroUI console beside FerroBRIDGE, FerroEHR, FerroFED and
FerroTERM, designed in `docs/architecture.md` §12 and built new on FerroUI
0.3.2 in v0.0.3 (#119). Every FerroHEALTH operator console is built on one shared
component library, FerroHEALTH/FerroUI (the npm package `@ferrohealth/ui`),
pinned exactly in `package.json` (owner, 2026-10-18: "i want to have an uniform
ui compoanats libary for all the different UI's so all the products look and
feel the same"), and the owner's bar for this one is the best user interface
and experience in the family.

**How to apply:**

- From 2026-12-18 (owner decision for every console, #1120) the console is a
  Laravel for Rust app with Inertia and React pages drawn with
  `@ferrohealth/ui`, FerroUI's React library on shadcn. It takes the shell,
  the common pages and every generic block from FerroUI, and draws in the
  library's FerroPIX theme, never by forking a component or keeping a theme
  of its own.
- A component or a pattern FerroUI lacks is filed on FerroUI and built
  there, never as a local copy; the FerroPIX issue that needs it says so in
  a sentence, since no native edge crosses repositories.
- Every FerroUI release moves every console in lockstep: a pin-bump pull
  request here beside the ones in the other products, merged together, with
  screenshots at 1440 and 390 px in light and dark reviewed before merge.
