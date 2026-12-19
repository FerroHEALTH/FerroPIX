- `GET /operator/configuration` answers the server's running settings as
  `ferropix config check` renders them, grouped by top-level table, each key
  with its TOML value and where it came from, every secret shown as `***`.
  Breaking: the document drops `mode`, its sections are named by `table`,
  the matching settings and the built-in rules leave it (the matching
  settings are `GET /operator/matching`), and `built_in` is no longer an
  origin.
