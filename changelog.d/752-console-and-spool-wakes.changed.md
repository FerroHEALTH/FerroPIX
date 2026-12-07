- The server builds on `ferrohealth-telemetry` 0.6.3, whose console writer
  joins the lines queued when it wakes into one write, and on `ihe-atna`
  0.44.1, whose audit spool wakes its writer only when the writer waits
  (#752).
- `ihe-iti` and `nl-generic-functions` 0.39.0 build on `ihe-atna` 0.44, the
  workspace pin this change moves. The perf gate runs `ferrohealth-perf`
  0.27.0.
