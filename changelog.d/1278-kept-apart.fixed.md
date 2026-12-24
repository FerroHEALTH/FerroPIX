- **FerroPIX no longer joins two patients again that a steward took apart.** After a
  steward undid a merge or called a pair two patients, the next message with the
  same number, name and birth date joined them once more, and results of one
  patient went into the other's record again. Such a pair now waits in the review
  queue with the `kept_apart` conflict, and only a steward's link or a source's own
  merge joins it. To find the merges made again, look in **Merges** for a pair that
  has an undone merge and a later one by FerroPIX
