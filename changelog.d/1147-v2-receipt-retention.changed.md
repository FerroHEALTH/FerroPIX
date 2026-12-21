- The server keeps an HL7 v2 message's receipt for 30 days and deletes the
  older receipts hourly, so the store no longer grows by one row per message
  for as long as it lives. A sender that resends a message within 30 days is
  still acknowledged again without the message being applied twice. The
  migration adds a block range index on a receipt's arrival.
