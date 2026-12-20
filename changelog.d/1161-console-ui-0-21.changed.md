- The console is drawn with FerroUI's `@ferrohealth/ui` 0.21.0 and shows an
  identifier as `•••• 123`, read aloud as "ending in 123". The operator API
  sends an identifier and a pseudonym as `last`, its last three characters
  and never more than half of it, in place of `masked`: a client that read
  `masked` reads `last`.
