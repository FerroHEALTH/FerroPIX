- The compose quickstart's PostgreSQL serves TLS 1.3 alone and refuses a
  connection over the network without TLS, and the server verifies its
  certificate and name under `sslmode=verify-full`. Before, the quickstart
  set `[db] unverified_transport = true` and the server reached the database
  in plain text. The one-shot `dev-tls` service (formerly `audit-sink-tls`)
  makes the development CA and the certificates of the audit sink and of
  PostgreSQL, and the server reads the CA at `/etc/dev-ca/ca.pem`. The URL
  in `secrets/ferropix-db-url` now ends in
  `?sslmode=verify-full&sslrootcert=/etc/dev-ca/ca.pem`: write it again
  before you start an existing quickstart, which the server otherwise
  refuses.
- The chart takes `database.caConfigMap` and `database.caConfigMapKey`
  (default `ca.crt`), an existing ConfigMap holding the PEM CA certificate
  PostgreSQL's certificate chains to, and mounts it read-only at
  `/etc/ferropix-db-ca/ca.crt` for the URL's `sslrootcert`, so a pod can
  verify a database under a private CA; `extraVolumes` and
  `extraVolumeMounts` add volumes to the server's pod. The
  cluster check's PostgreSQL serves TLS 1.3 under a development CA and no
  longer needs `config.db.unverified_transport`, which no file FerroPIX
  ships sets; `scripts/checks/post-quantum.sh` refuses a committed
  configuration that sets it.
