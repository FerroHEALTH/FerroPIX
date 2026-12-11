- The quickstart (`compose.yaml`) pulls PostgreSQL and its nginx audit sink
  from `ghcr.io/ferrohealth/ferropix-mirror`, the GHCR mirror of the Docker
  Hub images with the same tags and digests, and pulls nothing from Docker
  Hub. The test suite, CI and the kind lane pull from the same mirror, so a
  broken Docker Hub download no longer fails a run.
