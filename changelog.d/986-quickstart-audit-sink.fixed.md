- The compose quickstart runs a development audit sink, `audit-sink`, over
  https under a development CA, and the server sends its audit records
  there. Before, the server kept them in its spool with no repository to
  take them, and after about 30 000 audited requests it refused every
  request with `503`.
