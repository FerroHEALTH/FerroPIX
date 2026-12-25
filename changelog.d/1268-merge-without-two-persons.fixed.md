- **A merge a source sent can always be undone.** When a source merged a number
  FerroPIX never had, or two numbers that were one person already, there was no
  merge to undo, and the number stayed with the other person for good. Such a
  merge is now listed like any other. Its undo lets a number FerroPIX already
  had stand on its own again, and removes a number it knows from the merge
  alone, so the source's next message adds it as a new patient. In the operator
  API `merged` is absent for such a merge, a revert answers how many
  identifiers it removed in `removed`, and its preview names them in
  `removes`. Merges of this kind made before this release are found when the
  store is migrated.
- **A source that feeds a merged number is told who can help.** The feed is
  refused as before, and the ITI-104 and ITI-8 refusals now name the merge,
  which a data steward can undo.
