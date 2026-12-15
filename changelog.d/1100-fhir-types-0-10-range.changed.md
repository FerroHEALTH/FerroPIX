- Breaking: `ihe-iti` 0.44.0 and `nl-generic-functions` 0.44.0 take
  `fhir-types` on the 0.9 or the 0.10 line (`>=0.9.0, <0.11`), and `ihe-iti`
  takes `ihe-atna` on the 0.48 or the 0.49 line (`>=0.48.0, <0.50`), so a
  product on `fhir-types` 0.10, whose `ConceptMap/$translate` response carries
  an `issues` output, and `ihe-atna` 0.49 carries one copy of each.
  `nl-generic-functions` requires `ihe-iti` 0.44. A product moves its pins to
  `=0.44.0`; nothing it calls changes. The server stays on `fhir-types` 0.9
  until FerroBRIDGE's crates it maps HL7 v2 through move to 0.10.
