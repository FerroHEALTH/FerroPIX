- A PMIR subscriber or an HL7 v2 consumer that was away for more than about nine
  minutes missed merges, undone merges and other changes for good. FerroPIX gave
  the message up, wrote no new ones while the subscription was in `error`, and
  went on with a later one when it was enabled. Now every message waits until its
  recipient takes it, in order, and changes made meanwhile wait behind it.
  Each `Subscription` states so with the extension
  `https://ferropix.eu/fhir/StructureDefinition/subscription-resumes`.
  `pmir.feed.max_attempts` says when a subscription is in `error`, which the first
  message taken ends. A subscription in `error` at the upgrade gets the message it
  was given up on; the changes made while it was in `error` were never written,
  so read its patients again (ITI-78)
