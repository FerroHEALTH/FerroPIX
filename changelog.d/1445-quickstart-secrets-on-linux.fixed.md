- The quickstart starts on Linux with its commands as written. They wrote the
  secret files as `0600`, which the server (uid 65532) could not read. The
  files are now `0644` in a `./secrets` directory only you can open (`0700`).
  In a directory that already holds the files, run
  `chmod 700 secrets && chmod 644 secrets/*`.
