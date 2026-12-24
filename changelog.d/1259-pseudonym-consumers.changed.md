- **Breaking:** a pseudonymisation domain names every client that reads its
  pseudonyms, `consumer_client_ids`, in place of the one `consumer_client_id`.
  The clinical record and the interface engine in front of it can each ask with
  a client of their own, the first ask of either mints the pseudonym, and the
  audit record names the one that asked. A client named in `reader_client_ids`
  reads a pseudonym that exists and never causes one, so a query over many
  patients leaves nothing behind. A client that is not named still gets none. **Before you upgrade:** write `consumer_client_ids = ["ferroehr"]` where
  your configuration has `consumer_client_id = "ferroehr"`; the old key is
  refused by name. A domain already in the store keeps its client. **For a
  client of the operator API:** the domain, the create and the change hold
  `consumer_client_ids` and `reader_client_ids`, and a change gives both
