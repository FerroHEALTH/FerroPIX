- The operator console is rebuilt as a Laravel for Rust app with Inertia and
  React pages drawn with FerroUI's `@ferrohealth/ui`, in the approved
  layout: the sidebar of Work, Patients, Registry, Trail and Console, the
  product switcher, the ⌘K search and the `?` shortcuts. Sign-in runs
  through `ferrohealth-session` 0.45.0, every answer is `no-store`, no
  answer carries a token, page history is encrypted, and a nonce-based
  Content-Security-Policy admits only the console's bundle. This release
  serves the sign-in pages and the overview; the other pages follow under
  #1120.
- Breaking: the console reads `APP_KEY` (required) and `APP_URL`, listens
  on `SERVER_HOST` and `SERVER_PORT` (3000 in the image), answers its
  health check at `GET /up`, and has no `serve` subcommand; `[server]`,
  `[server.tls]`, `[jose]` and `[telemetry]` are gone from its file, which
  gains `[site]`. TLS ends at the ingress. The Helm chart (0.6.0) takes
  `console.url` and `console.appKey.existingSecret`, and the compose
  quickstart reads `secrets/console.env`.
