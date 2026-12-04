- The server and the operator console move to `ferrohealth-smart` 0.41.0,
  `ferrohealth-server` 0.16.1 and `ferrohealth-session` 0.39.0, with
  FerroBRIDGE's `ferrobridge-term` 0.32, `ferrobridge-validator` 0.33 and
  `ferrobridge-hl7v2` 0.49 on `fhir-types` 0.8.2. The server and the
  testkit take the workspace `ihe-iti` and `nl-generic-functions` again,
  so the lock holds one copy of each. Both binaries name their own refusal
  bodies, so the RFC 9457 default of `ferrohealth-server` 0.16 changes
  nothing they answer.
  `ihe-iti` 0.36.2 and `nl-generic-functions` 0.36.2 require `fhir-types`
  ^0.8.2, the workspace pin.
