<!-- SPDX-FileCopyrightText: Cadasto B.V. -->
<!-- SPDX-License-Identifier: BUSL-1.1 -->

# ferropix-console

The FerroPIX console, the data steward's operator console: a Laravel for
Rust app whose pages are React components drawn with FerroUI
(`@ferrohealth/ui`) in the FerroPIX brand, in front of the FerroPIX
server. This crate is never published.

The console keeps no patient data. Stewards sign in at an OpenID Provider
(authorization code with PKCE); the session lives on the console's server
behind an opaque cookie, and the console calls the FerroPIX server with
the steward's own token.

The binary serves the pages' bundle from `public/build/` and the root view
from `resources/views/` beside it. Build both, from this directory:

```sh
npm ci && npm run build
cargo build --release -p ferropix-console
```

The commands, the image and the configuration are the book's
[Running the console](https://ferropix.eu/docs/operate/console-deployment.html)
page, and what a steward does with it is the
[operator console page](https://ferropix.eu/docs/operate/console.html).
