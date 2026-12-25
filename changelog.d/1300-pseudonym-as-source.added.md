- **A system that holds only a pseudonym finds the others of the same person.** ITI-83
  takes a pseudonym as `sourceIdentifier` when `targetSystem` names its own domain and
  no other, and the client is one the domain names. It answers the current pseudonym and,
  with `use` `old`, those of merged persons, so a reader finds the records made before a
  merge. It never answers a patient number, another domain or a `targetId`, and never
  makes a pseudonym. Every other question with a pseudonym is refused as before (#1300).
