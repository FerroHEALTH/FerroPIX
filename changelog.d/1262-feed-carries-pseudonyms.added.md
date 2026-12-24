- **The PMIR feed can carry a patient's pseudonyms to the record store that uses
  them.** Name the store's client in the new list `subscriber_client_ids` of a
  `[[pseudonym_domain]]`, in the operator API or in the console. Its
  subscriptions then get the pseudonym with every change of the patient, when one
  is made, and once those that exist already. Nothing is sent until you name a
  client, and every other subscriber gets the messages it always got. Name a
  client only when its software takes a pseudonym in the feed. **A subscription
  made before this release** carries none until its subscriber enables it again or
  makes a new one, because FerroPIX now keeps which client made it.
