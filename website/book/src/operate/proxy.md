<!-- SPDX-FileCopyrightText: Cadasto B.V. -->
<!-- SPDX-License-Identifier: BUSL-1.1 -->

# Serve it over HTTPS

**Audience:** operators who make FerroPIX and its console reachable from
other machines.

A proxy in front of the console ends TLS. The console serves plain HTTP and
has no TLS setting of its own. The server can end TLS itself
([`[server.tls]`](configuration.md)), and behind the proxy it does not have
to.

## With Docker: the Caddy overlay

Download `compose.caddy.yaml` and `Caddyfile` from the release beside your
`compose.yaml`, create the secrets of
[the quickstart](deployment.md#the-compose-quickstart), and start both files:

```sh
docker compose -f compose.yaml -f compose.caddy.yaml --profile console up --wait
```

The console is at `https://localhost/` and the FHIR face at
`https://localhost/fhir`. Caddy signs for localhost with a CA of its own,
which your browser does not know. Export its certificate to trust it:

```sh
docker compose -f compose.yaml -f compose.caddy.yaml \
  cp caddy:/data/caddy/pki/authorities/local/root.crt caddy-root.crt
```

### From the plain quickstart

The overlay uses the secrets and the volumes of the plain quickstart, so your
data should stay. The change-over has not been tested with data in the store,
so do not skip the backup:

1. Take a backup, as [Upgrading the server](upgrades.md) describes.
2. Put `compose.caddy.yaml` and `Caddyfile` beside the `compose.yaml` of the
   same release.
3. Start both files with the command above. The services restart.
4. Give each source its new addresses: the FHIR face at
   `https://localhost/fhir`, and its token from `https://localhost/ferropix`,
   whose audience is that FHIR address.
   The ports 3000, 8080 and 8180 are closed.

Name both files in every later `docker compose` command. The HL7 v2 port is
closed as well, so stay with the plain quickstart while a system sends HL7 v2
messages to this machine. To go back, run
`docker compose --profile console up --wait --remove-orphans` with
`compose.yaml` alone.

### On a public name

Put these lines in a `.env` file beside the files. Caddy then obtains the
certificate and renews it. The name has to resolve to the machine, and ports
80 and 443 have to be reachable from the internet.

```sh
FERROPIX_HOST=pix.example.org
FERROPIX_BIND_HOST=0.0.0.0
FERROPIX_ISSUER=https://idp.example.org/realms/ferropix
```

`FERROPIX_ISSUER` is your own OpenID Provider. The quickstart's development
provider lets anyone sign in as a steward, so Caddy serves it on localhost
alone. With a public name, nobody can sign in until you name a provider of
your own. Your provider issues a source's access token for the audience
`https://pix.example.org/fhir`, the address the source calls (RFC 9068, section
4), and a login's token for that audience or for the console's client id,
`ferropix-console`. [Running the console](console-deployment.md#the-consoles-file)
lists what the provider has to know of the console.

### What the overlay sets

- **Ports.** Caddy publishes 80 and 443, and no other service publishes a
  port. The server and the console listen on `127.0.0.1` inside Caddy's
  network namespace. The operator API, the health routes, the metrics and
  the HL7 v2 port are not reachable from outside.
- **Forwarded headers.** Caddy replaces the `X-Forwarded-*` headers a client
  sends with its own. The server and the console believe them from
  `127.0.0.1` alone.
- **Cookies.** The console's cookies are `Secure`.
- **The log.** Caddy writes no access log and no line of a failed request,
  because both name the address of a page.
- **Its user.** Caddy runs as an ordinary user without a capability, on a
  read-only file system, and writes to its certificate volume alone.

## With another proxy

An nginx, a load balancer or a Kubernetes ingress has to do the same:

- End TLS, and send `http` on to `https`.
- Pass the `Host` header on unchanged.
- Set `X-Forwarded-For` and `X-Forwarded-Proto`, and drop what the client
  sent under those names. The console reads no other
  forwarded header.
- Be the only way in. Keep the console's port and the server's port off every
  network a client can reach, because the hop behind the proxy is plain HTTP
  and carries session cookies and access tokens.
- Keep the address of a request out of its log. It can name a person's record
  or carry an authorization code.

Then name the proxy in both files, by its address or its network:

```toml,console
[server]
trusted_proxies = ["10.0.0.5"]
```

```toml
# the server's file
[server]
trusted_proxies = ["10.0.0.5"]
forwarded_header = "x-forwarded-for"
```

Both lists are empty by default, and a forwarded header from any other
address is ignored. Without the console's entry the console takes every
request for plain `http`, and a refused form does not go back to its own
page. Never name a network that clients are in: whoever is in the list can
claim any address.

Set `APP_URL` to the console's `https` address, and keep
`[session] secure_cookie` at its default, `true`.

## Upgrading from v0.0.62 or earlier

The console of those releases could end TLS itself and export its own
telemetry. It reads its file strictly, so an old key stops the start with the
name of the key. Take these out of the console's file:

- **`[server.tls]`, and `listen` and `locale` under `[server]`.** End TLS in
  the proxy, and set the listening address with `SERVER_HOST` and
  `SERVER_PORT`. A steward picks the language in the console.
- **`[telemetry]`.** `LOG_LEVEL` and `LOG_FORMAT` set
  [the log](console-deployment.md#the-apps-variables). The console exports no
  traces and no metrics.
