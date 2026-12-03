- Breaking for a crate user: `ihe-iti` 0.36 and `nl-generic-functions` 0.36
  require `ferrohealth-smart` ^0.41, where they required ^0.40, so a
  product hands them a `ferrohealth-smart` 0.41 `OutboundClient` and moves
  to 0.41 with them. `ferrohealth-smart` 0.41 changes no call; its
  `server-tls` feature builds on `ferrohealth-server` 0.16. The server and
  the operator console stay on `ferrohealth-smart` 0.40 and the published
  `ihe-iti` 0.34 until FerroBRIDGE releases `ferrobridge-term` on 0.41
  (#941); nothing they answer changes.
