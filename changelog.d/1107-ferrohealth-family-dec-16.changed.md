- The server and the console move to `ferrohealth-smart` 0.45.0,
  `ferrohealth-session` 0.43.0, `ihe-atna` 0.50.0, FerroUI 0.6.12,
  `ferrobridge-hl7v2` 0.58.0, `ferrobridge-term` 0.38.0 and
  `ferrobridge-validator` 0.39.0, one copy of each. The console's `[oidc]`
  section takes `private_key` or `private_key_file` with `kid`, so it can
  authenticate at the token endpoint by `private_key_jwt` (SMART App Launch
  2.2.0) in place of a client secret. A code the token endpoint refuses
  with `invalid_grant` ends the sign-in with `401` and asks the steward to
  sign in again, where it answered `502` (RFC 6749 §5.2).
- `ihe-iti` 0.45.1 takes `ihe-atna` on any line from 0.48 to 0.50
  (`>=0.48.0, <0.51`), so a product on `ihe-atna` 0.50 carries one copy of
  it. `nl-generic-functions` 0.45.1 is rebuilt against the same pins.
  Nothing a caller uses changes.
