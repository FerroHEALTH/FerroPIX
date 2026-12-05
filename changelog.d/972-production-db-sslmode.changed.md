- Under `profile = "production"` the server refuses a `[db]` URL to a host
  on the network whose `sslmode` does not verify the server's certificate
  and host name: `disable`, `allow`, `prefer` (also when the URL names no
  `sslmode`), `require` and `verify-ca`. Name `sslmode=verify-full`, with
  `sslrootcert` for a private authority. A loopback host or a Unix socket is
  accepted with any mode. `[db] unverified_transport = true` accepts a
  weaker mode, and the start then warns naming it; the compose quickstart,
  whose PostgreSQL serves no TLS, sets it.
