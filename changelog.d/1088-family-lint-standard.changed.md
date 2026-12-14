- New outbox messages and subscriptions take version 7 UUIDs as their ids,
  so the store's indexes on them stay in insertion order; earlier rows keep
  their ids. `ihe-iti` and `nl-generic-functions` 0.42.3 carry the family
  lint set and change no behaviour.
