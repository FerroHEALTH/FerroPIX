<!-- SPDX-FileCopyrightText: Cadasto B.V. -->
<!-- SPDX-License-Identifier: BUSL-1.1 -->

# Running the console

**Audience:** operators who build, deploy and configure the operator
console. [The operator console](console.md) shows what a data steward does
with it.

## Build and run it

The console is a Laravel for Rust app with React pages. It is one binary
that reads two directories beside it: `public/build/`, the pages' bundle
Vite builds, and `resources/views/`, the root view. The pages render in the
browser, so the console runs no Node.js. Build both and serve:

```sh
cd app/ferropix-console
npm ci && npm run build
cargo build --release -p ferropix-console
APP_KEY="base64:$(openssl rand -base64 32)" APP_URL=https://console.example.org \
  FERROPIX_CONSOLE_CONFIG=console.toml ../../target/release/ferropix-console
```

| Command | What it does |
|---|---|
| `ferropix-console` | Signs in at the provider `[oidc]` names and serves the console until the process is asked to stop. |
| `ferropix-console config check` | Reads and resolves the console's file, secrets included, and exits 0, or names the refusal and exits 1. It calls no provider. |
| `ferropix-console healthcheck` | Asks `GET /up` of the console on this host over loopback, for a container runtime, and exits 0 only on `200`. |

## The image

`ghcr.io/ferrohealth/ferropix-console`, for `linux/amd64` and
`linux/arm64`, carries the static binary, the pages' bundle and the root
view on `gcr.io/distroless/static-debian13:nonroot`, pinned by digest;
nothing is compiled inside it.

| Property | Value |
|---|---|
| Entrypoint | `/usr/local/bin/ferropix-console` |
| Working directory | `/app`, holding `public/` and `resources/`, read-only |
| User | `65532:65532` |
| Port | `3000/tcp` (`SERVER_HOST=0.0.0.0`, `SERVER_PORT=3000`) |
| Health | `HEALTHCHECK` runs `ferropix-console healthcheck`, which asks `GET /up` over loopback |

The console keeps its sessions in memory and writes no file, so run it with
a read-only root filesystem and one replica. It speaks plain HTTP: put it
behind [a proxy that ends TLS](proxy.md), and never expose it to a
network without one. Its tags follow the server's: `<version>`, and
`<major>.<minor>` and `latest` for a release that is not a pre-release,
applied only after the image passed the release's vulnerability gate.
Verify an image against the workflow that built it:

```sh
gh attestation verify oci://ghcr.io/ferrohealth/ferropix-console:<version> \
  --repo FerroHEALTH/FerroPIX \
  --signer-workflow FerroHEALTH/FerroPIX/.github/workflows/release-console.yml
```

The compose quickstart runs it beside the server under the `console`
profile, signed in through the development issuer
([Deployment](deployment.md#the-compose-quickstart)):

```sh
openssl rand -hex 16 > secrets/console-oidc-client-secret
printf 'APP_KEY=base64:%s\n' "$(openssl rand -base64 32)" > secrets/console.env
chmod 644 secrets/*
docker compose --profile console up --wait --no-recreate
```

## The app's variables

Laravel for Rust reads its own settings from the environment:

| Variable | What it sets |
|---|---|
| `APP_KEY` | The key the console seals its cookies with: `base64:` and 32 random bytes. Required; keep it in a secret. |
| `APP_URL` | The console's address, such as `https://console.example.org`. The OIDC redirect URI lies under it. |
| `APP_ENV`, `APP_DEBUG` | `production` and `false` in the image. With `APP_DEBUG=true` the Content-Security-Policy only reports. |
| `SERVER_HOST`, `SERVER_PORT` | The listening address. |
| `LOG_LEVEL`, `LOG_FORMAT` | The log's level (`info`; `RUST_LOG` sets it too) and its format: `json` in the image, `text` elsewhere. |

The log goes to standard output. It has one line for each request, with the
method, the route's template, the status, the duration and the request's id.
No line names a path, a query or a value the steward saw. The console exports
no traces and no metrics.

## The console's file

The console reads its own file through `ferrohealth-config`, the FerroHEALTH
configuration loader. The file is the TOML file `FERROPIX_CONSOLE_CONFIG`
names. Every key can be set from the environment as
`FERROPIX_CONSOLE__<SECTION>__<KEY>`, so `FERROPIX_CONSOLE__PIX__BASE_URL`
sets `[pix] base_url`. A secret can be read from a file with the `_file`
form of its key, the shape a container runtime mounts a secret in; the
file's trailing line ending is removed. An unknown key, in the file or a
variable, is refused, and a refusal names the key, never its value.

```toml,console
[site]
organisation = "Acme Hospital"
profile_url = "https://smart.example.org/profile"
products = [{ id = "ferroterm", name = "FerroTERM", url = "https://term.example.org/" }]

[pix]
base_url = "https://pix.example.org/"
timeout = "30s"

[oidc]
issuer = "https://idp.example.org/realms/ferropix"
client_id = "ferropix-console"
client_secret_file = "/run/secrets/console-client-secret"
redirect_uri = "https://console.example.org/auth/callback"
post_logout_redirect_uri = "https://console.example.org/signed-out"
```

| Section | What it sets |
|---|---|
| `[server]` | `trusted_proxies`, the proxies whose `X-Forwarded-For` and `X-Forwarded-Proto` headers the console believes, each an address or a CIDR block (default none). [Serve it over HTTPS](proxy.md) says what they are for. |
| `[site]` | What the sidebar shows: the organisation under the product, the steward's profile page (the user menu's **Profile**; **Preferences** when unset) and the other FerroHEALTH products the site runs, for the product switcher. Each address is an absolute `http` or `https` URL with no userinfo, query or fragment. |
| `[pix]` | The FerroPIX server's base URL, how long one call to it may take, and `admin_scope`, the scope the server's `[operator] admin_scope` names (default `__ferropix.admin`). |
| `[session]` | Whether the cookies are `Secure`, and the sign-in and session timeouts and bounds. `secure_cookie = false` is for plain HTTP on loopback alone. |
| `[oidc]` | The OpenID Provider stewards sign in at. Without it the console offers no sign-in. |

`[oidc]` and `[session]` are the sections of `ferrohealth-session`, the
FerroHEALTH console sign-in crate. With `issuer` alone the console discovers
the provider's endpoints when it starts (RFC 8414, OpenID Connect Discovery
1.0); `authorization_endpoint`, `token_endpoint`, `jwks_uri`,
`end_session_endpoint` and `revocation_endpoint` each take the place of the
discovered one. `resolve` reaches a provider host at a fixed address (each
entry `host=ip:port`) for a provider whose name resolves only inside a
private network, `[oidc.tls]` holds the provider connection's TLS, and
`timeout` (default `"10s"`) bounds one call to the provider. `algorithms`
narrows the signature algorithms an ID Token may carry, ML-DSA-44,
ML-DSA-65 and ML-DSA-87 among them (RFC 9964).

A confidential console authenticates at the token endpoint with
`client_secret` or `client_secret_file`, or by `private_key_jwt` (SMART App
Launch 2.2.0, Client Authentication: Asymmetric) with `private_key` or
`private_key_file` and the `kid` its public key is registered under, never
both. `issuer`, `redirect_uri` and `post_logout_redirect_uri` take no
userinfo: the console refuses one written as `https://user:password@…` and
does not start, and the refusal names the key, never the URL (RFC 3986
§3.2.1).

`[session] store` is `memory`, which keeps the sessions in the console's
process with an opaque id in the cookie. Its spans of time are strings of a
whole number and a unit: `sign_in_timeout` (default `"5min"`),
`idle_timeout` (default `"30min"`) and `absolute_timeout` (default
`"12h"`), which may not be shorter than `idle_timeout`.

## Sign-in and the session

Stewards sign in at an OpenID Provider with the authorization code grant and
PKCE, through `ferrohealth-session` and the OpenID Connect client of
`ferrohealth-smart`, the FerroHEALTH authorization crate. The console checks
the ID Token against the provider's keys, its issuer, its audience and the
sign-in's nonce before a session begins. The session lives on the console's
server; the browser holds an opaque `HttpOnly`, `SameSite=Lax` cookie and
never a token, and no answer the console sends carries one. The console
calls the FerroPIX server with the steward's own access token, so the
server records the steward as the actor of every call, and renews it
before it expires. The console offers an administrator's actions, such as
adding an identifier domain, only when the provider granted the token
`[pix] admin_scope`; ask for the scope in `[oidc] scopes`. The server checks
the scope again on every write.

When the sign-in cannot complete (the provider refused the code, the
redirect came back without a sign-in pending, or the provider could not be
reached), the console shows a page that says why and offers to sign in
again. Sign out ends the session, revokes its token when the provider has a
revocation endpoint (RFC 7009), and, when the provider publishes one, signs
the steward out there too.

A session ends after `[session] idle_timeout` without a request from you,
and after `absolute_timeout` whatever you do. Every signed-in page watches
the time left and warns before the end, with **Stay signed in** and **Sign
out**; when the session ends, the page you are on loads the page that says
your session ended, and signing in again starts a new session.

Every answer carries `Cache-Control: no-store`, so no page of patient data
stays in a browser or proxy cache. The page state the browser keeps for
the back button is encrypted, and the sign-in pages discard its key, so
after a sign-out the back button shows no page of the session.
