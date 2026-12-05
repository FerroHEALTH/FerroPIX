- Breaking for a crate user: `ihe-iti` 0.38 requires `ihe-atna` ^0.43.0
  and `fhir-types` 0.9, where 0.37 required ^0.41.0 and 0.8, so a product
  hands `ihe-iti` the `fhir-types` 0.9 R4 resources and the `ihe-atna` 0.43
  audit types it builds. `nl-generic-functions` 0.38 requires `ihe-iti`
  ^0.38.0 and `fhir-types` 0.9. Neither crate changes a call. For one cycle
  the server builds on the published `ihe-iti` 0.37.0 with `ihe-atna` 0.41
  and `fhir-types` 0.8.2, the line `ferrobridge-hl7v2` still builds on, and
  answers nothing differently (#976).
