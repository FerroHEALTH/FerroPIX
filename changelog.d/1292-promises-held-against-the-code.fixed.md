- **Two decisions of an administrator left no `AuditEvent`.** Trying a waiting
  message at once and passing over it (`POST /operator/deliveries/{id}/retry` and
  `/skip`, since v0.0.71) were in the steward trail alone. Each now writes its
  record in the same transaction. For the time before, read
  `GET /operator/actions`: the two kinds, `retry-delivery` and `skip-delivery`,
  have their word in the console now
- **Correct your own security papers if you copied one of these sentences.** The
  book said that a database dump shows no identifier: that holds for a domain with
  `sensitive = true`, the default, and any other identifier is plain in a dump, as
  names, birth dates and addresses are. It said that the PMIR feed reader of
  `ihe-iti` drops every demographic: since 0.45.3 it hands over the name, the
  birth date and the gender. It said that one consumer reads the pseudonyms of a
  domain: since v0.0.71 a domain names several clients
- The deployment page named a session store of the console, `store = "sealed"`,
  that the console refuses: its sessions are in its own memory, so a restart signs
  everyone out
- **After an upgrade to v0.0.73, look for a subscription that belongs to nobody.** The
  notes of v0.0.73 did not say what follows when its subscriber makes a new one instead,
  as FerroBRIDGE and FerroEHR do: both go on, and every change arrives twice. End the old
  one with `POST /operator/subscriptions/{id}/end`, and first wait until
  `GET /operator/deliveries` no longer lists it, since ending it drops the messages that
  still wait. The book has the steps
