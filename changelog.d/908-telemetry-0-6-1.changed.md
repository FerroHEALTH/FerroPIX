- The server and the console write their console lines on one writer thread
  over a bounded, lossless channel (`ferrohealth-telemetry` 0.6.1), so no
  request worker waits on the stdout lock; the drain writes every queued line
  before the process ends.
