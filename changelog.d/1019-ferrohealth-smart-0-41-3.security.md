- The server checks its bearer tokens with `ferrohealth-smart` 0.41.3, which
  reads no JWS segment into a `serde_json::Value` before the signature is
  checked and refuses each compact segment past 16 KiB before decoding it, so
  a caller with no credentials no longer reaches the parse path
  `security/vex/serde-json.openvex.json` judges. The server also builds on
  FerroBRIDGE's `ferrobridge-hl7v2` 0.52.1, `ferrobridge-validator` 0.35.1
  and `ferrobridge-term` 0.34.1. `ihe-iti` and `nl-generic-functions` move to
  0.39.1, because their packaged manifests name the new `ferrohealth-smart`
  dev-dependency; nothing they export changes.
