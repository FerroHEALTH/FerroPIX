- Breaking: the server and the operator console move to `ferrohealth-smart`
  0.40.0, `ferrohealth-server` 0.15.0 and `ferrohealth-session` 0.38.0, and
  the server to the workspace `ihe-iti` and `nl-generic-functions` and
  FerroBRIDGE's `ferrobridge-term` 0.30, `ferrobridge-hl7v2` 0.47 and
  `ferrobridge-validator` 0.31, one copy of each. A handler that runs past
  `[server] request_timeout` answers `503` (RFC 9110 §15.6.4), a `timeout`
  `OperationOutcome` on the FHIR face and the XCPD gateway and an
  `about:blank` problem elsewhere, where it answered `408`; `408` now answers
  only a request whose body had not arrived (RFC 9110 §15.5.9). An issuer
  with `mapping = "ehdsi"` reads a MyHealth@EU contact point's attributes from
  the IHE IUA claims under `extensions.ihe_iua` (IHE IUA §3.71.4.2.2.1.1), as
  `ferrohealth-smart` 0.40 writes them. `ihe-iti` 0.34.1 and
  `nl-generic-functions` 0.34.1 render the same requirement from the
  workspace.
