- Breaking for a crate user: `ihe-iti` 0.37 requires `ihe-atna` ^0.41.0,
  where 0.36 required ^0.40.0, so a product that audits through
  `ehds-logging` 0.41 hands `ihe-iti` the same `ihe_atna::user::OnBehalfOf`
  and `AuditRecorder` types. `nl-generic-functions` 0.37 requires
  `ihe-iti` ^0.37.0. Neither crate changes a call; the server builds on
  `ihe-atna` 0.41 and answers nothing differently.
