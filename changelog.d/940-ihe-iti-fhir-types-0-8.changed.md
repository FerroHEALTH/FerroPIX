- Breaking for a crate user: `ihe-iti` 0.35 and `nl-generic-functions` 0.35
  build on `fhir-types` 0.8 and `ihe-atna` 0.40, so the FHIR R4 values they
  take and hand back are `fhir-types` 0.8 values and a product moves to
  `fhir-types` 0.8 with them. In `fhir-types` 0.8 the
  `CodeSystem/$lookup` property contract makes the value of the second
  subproperty level optional and adds `designation`; neither crate reads
  it. The server keeps `ihe-iti` 0.34 and `nl-generic-functions` 0.34 from
  crates.io on `fhir-types` 0.7 until FerroBRIDGE releases its libraries on
  0.8 (#941); nothing it answers changes.
