- Breaking: `ihe-iti` 0.34.0 and `nl-generic-functions` 0.34.0 build on
  `ferrohealth-smart` 0.40, so the `OutboundClient` and the endpoint tables
  their clients are built from are `ferrohealth-smart` 0.40 values, and a
  product moves to `ferrohealth-smart` 0.40 and the `ferrohealth-server` 0.15
  its `server-tls` feature builds on with them. No source of either crate
  changes. The server keeps the published `ihe-iti` 0.33.0 and
  `nl-generic-functions` 0.33.0 until FerroBRIDGE's terminology client moves
  to `ferrohealth-smart` 0.40.
