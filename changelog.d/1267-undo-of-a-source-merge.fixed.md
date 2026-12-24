- **Undoing a merge a source sent gives the number back.** After the undo of a
  merge from an ADT^A40, an ITI-104 Resolve Duplicate or an ITI-93 message, the
  merged number answers its own person again, with the name, the identifiers
  and the pseudonym from before the merge, and its source can revise it. Until
  now the undo answered `200` while the number stayed with the other person, so
  results sent under it went on into that person's record. The preview of an
  undo names in `stays` the numbers that arrived during the merge and stay with
  the survivor, and an earlier merge can be undone once a later one is. A
  source that feeds a merged number is still refused, and the ITI-104 and
  ITI-8 refusals now name the merge that a data steward can undo.
  **Merges undone before this release are completed when the server starts,**
  and subscribers are told. Check the records your other systems filed under
  such a number between the merge and this release: FerroPIX does not move
  them.
