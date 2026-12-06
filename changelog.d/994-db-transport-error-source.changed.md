- The refusal of a database transport under `profile = "production"` reads
  `profile = "production" refuses the database transport;
  db.unverified_transport = true accepts it with a warning at the start`,
  followed by the family's shared refusal from `ferrohealth-config` 0.5.2,
  which names the key, the `sslmode` and the `verify-full` rule. A URL that
  names no `sslmode` is reported as naming none, where it was reported as
  `prefer`. `Error::UnverifiedDatabase` carries that shared
  `TransportError` as its source in place of its own key and mode.
- `ihe-iti` and `nl-generic-functions` 0.38.2 require `ferrohealth-config`
  `=0.5.2`, the workspace pin this change moves.
