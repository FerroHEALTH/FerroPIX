- The server builds on the workspace `ihe-iti` and `nl-generic-functions`,
  `fhir-types` 0.7, `ihe-atna` 0.38.1 and FerroBRIDGE's libraries on 0.7
  (`ferrobridge-hl7v2` 0.46, `ferrobridge-validator` 0.30 and
  `ferrobridge-term` 0.29), so one copy of each is built. The FHIR Feed to
  the audit repository now waits the `Retry-After` an answer names before it
  sends the batch again (RFC 9110 §10.2.3), and the BALP record of an ITI-104
  message the Manager failed to apply carries the outcome of its answer:
  `8` (serious failure) where the server answers a `5xx`, `4` (minor
  failure) for a refusal of the request, and `0` for a removal of an
  identifier the cross-reference does not hold, which answers `200`.
