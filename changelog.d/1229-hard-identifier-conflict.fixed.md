- **Check your automatic links.** With `[matching] auto_link = true` (off by
  default) the scorer merged two patients on their demographics alone: with
  two different national numbers, with two different genders, and with nothing
  more in common than a family name and a birth date. Twins at one address
  were merged. If you run with `auto_link = true`, look through the merges
  made this way and undo the wrong ones: **Merges** in the console with
  **Kind** set to Probabilistic, or
  `GET /operator/merges?kind=probabilistic`. A pair now links alone only when
  the family name, the first given name and the full birth date are equal, no
  different gender is stated, and no two different numbers stand between the
  two patients; every other pair goes to a steward
- Two patients that hold different identifiers in an `authoritative` domain
  whose type gives a person one (`NI`, `SS`, `JHN`, `HI`) are never joined by
  a feed, also not through another identifier they share, whichever of their
  records holds the number; only a Source's own merge still joins them
- An identifier of an `authoritative` domain that its Source marks as retired
  (`Identifier.use` `old`, an ended `Identifier.period`, or the expiration
  date CX-8 in HL7 v2) no longer links two records and is no longer answered.
  Until now a corrected BSN went on linking its record to the patient the
  wrong number belongs to. A record already stored follows with its next feed
