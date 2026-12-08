- An ITI-104 revision sends 11 statements to the store where it sent 18:
  the version, its identifiers, its head and its steward action are one
  statement, the records of every blocking key are one read, the record's
  person is read with its lock, and the persons are ranked in the statement
  that checks them. An ITI-8 revision sends 12 where it sent 18. A revision
  of unchanged demographics passes over each open candidate it scores the
  same before the insert, so it takes no row lock on it and writes no WAL
  for it: over a block of 27 graded pairs it writes 3,375 bytes of WAL where
  it wrote 4,845. On the 1M-person capacity store, feeds offered at 2,000 a
  second are answered at about 725 to 790 a second where 410 to 545 were,
  and at 500 a second the p99 falls from 470 ms to 64 ms.
