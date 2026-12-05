- The post-quantum inventory lists how the store's PostgreSQL connection
  verifies the server: under `sslmode=verify-full` a test shows sqlx
  verifying an ML-DSA-65 chain to `sslrootcert`, and the row names that
  `prefer`, the driver's default, and `require` verify no certificate. The
  configuration page says the same, and the badge reads 15/15.
