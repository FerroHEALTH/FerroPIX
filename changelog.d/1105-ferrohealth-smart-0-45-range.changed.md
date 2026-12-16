- Breaking: `ihe-iti` 0.45.0 and `nl-generic-functions` 0.45.0 take
  `ferrohealth-smart` on any line from 0.42 to 0.45 (`>=0.42.0, <0.46`), and
  `nl-generic-functions` requires `ihe-iti` 0.45, so a product on
  `ferrohealth-smart` 0.45 carries one copy of it. A product moves its pins
  to `=0.45.0`; nothing it calls changes. The server stays on
  `ferrohealth-smart` 0.44 until FerroBRIDGE's `ferrobridge-term`, which takes
  `<0.45`, moves.
