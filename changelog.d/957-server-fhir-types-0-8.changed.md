- The server, the operator console and the testkit build on `fhir-types`
  0.8.1 and `ihe-atna` 0.40.0, with FerroBRIDGE's `ferrobridge-term` 0.31,
  `ferrobridge-validator` 0.32 and `ferrobridge-hl7v2` 0.48 and the
  published `ihe-iti` and `nl-generic-functions` 0.35.0, so the lock holds
  one copy of each. They stay on `ferrohealth-smart` 0.40 until
  `ferrobridge-term` moves to 0.41 (#941).
