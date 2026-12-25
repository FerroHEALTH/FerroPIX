- **An ITI-83 answer carries the pseudonyms of merged patients too.** Beside the
  survivor's pseudonym it states that of each patient merged into it, with
  `Identifier.use` `old`, so a system finds the record made before the merge. A
  survivor without a pseudonym still gets one on the first ask. **Before you
  upgrade,** upgrade the systems that read pseudonyms: FerroBRIDGE before v0.0.44 and
  FerroEHR before 6.0.0-rc17 take one pseudonym for a patient, and find no merged
  patient any more. Make sure any other reader takes two identifiers of one domain in
  an answer.
