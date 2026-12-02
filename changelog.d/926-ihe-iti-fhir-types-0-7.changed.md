- Breaking for a crate user: `ihe-iti` 0.33 and `nl-generic-functions` 0.33
  build on `fhir-types` 0.7 and `ihe-atna` 0.37, so the FHIR R4 values they
  take and hand back are `fhir-types` 0.7 values and a product moves to
  `fhir-types` 0.7 with them. `fhir-types` 0.7 adds `useSupplement` to the
  `CodeSystem/$validate-code` contract and changes nothing else. The server
  keeps `ihe-iti` 0.32 and `nl-generic-functions` 0.32 from crates.io on
  `fhir-types` 0.6 until FerroBRIDGE releases its libraries on 0.7 (#925);
  nothing it answers changes.
