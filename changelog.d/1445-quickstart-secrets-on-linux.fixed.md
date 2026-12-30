- The quickstart starts on Linux with its commands as written. They wrote the
  secret files as `0600`, which the server (uid 65532) could not read. The
  files are now `0644` in a `./secrets` directory only you can open (`0700`).
  In a directory where the start failed, run `docker compose down --volumes`
  and then the commands of the page again: the database made its role without
  a password.
- With rootless Podman the quickstart's console step no longer fails: it
  leaves the running services as they are (`--no-recreate`).
