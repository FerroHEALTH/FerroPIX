- Under `profile = "production"` the server judges a database URL's
  `hostaddr` in place of its `host`: a URL naming `host=localhost` with a
  `hostaddr` on the network is refused unless it names
  `sslmode=verify-full`. Before, the loopback host let it connect over the
  network with any `sslmode`. The check is now the family's shared rule,
  `ferrohealth_config::libpq::judge_transport`, and its refusal cites
  PostgreSQL 19 documentation, section 32.19, Table 32.1.
- `ihe-iti` and `nl-generic-functions` 0.38.1 require `ferrohealth-config`
  `=0.5.1`, the workspace pin this change moves.
