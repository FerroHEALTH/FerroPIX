- `nl-generic-functions` 0.31.2 and the server's and console's tests verify
  and sign their synthetic tokens with `jsonwebtoken` 12, which refuses an
  empty HMAC key and an unknown critical header extension.
