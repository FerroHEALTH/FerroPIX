- The feed's blocking read takes each record's person, active and removed
  flags and the identifiers its current version carries from the head's
  block row, where it read the record's open link and its identifiers
  beside it: a revision over a block of 309 records reads 961 shared
  buffers where it read 1,987, and on the 1M-person capacity store the read
  takes 4.8 ms where it took 13.2. Feeds offered at 2,000 a second are
  answered at about 895 to 925 a second where 610 to 695 were, and at 500 a
  second p99 is 27 ms. `ferropix db migrate` (and `serve`, unless
  `db.migrate = false`) fills the new columns a thousand records at a time.
