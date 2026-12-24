- `ihe-iti` 0.45.3: a `targetIdentifier` of ITI-83 carries what it is for
  (`Identifier.use`), on the client and on the Manager side.
  `CrossReferences::current_in` returns the identifier of a domain that is not
  `old`, and refuses when it cannot tell, so a client can read a patient under
  every identifier and write under the current one. An answer with a use FHIR R4
  does not define is refused. FerroPIX itself states no use yet
