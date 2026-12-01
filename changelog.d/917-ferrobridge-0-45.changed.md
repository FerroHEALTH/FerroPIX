- The HL7 v2 face runs on `ferrobridge-hl7v2` 0.45, with
  `ferrobridge-term` 0.28 and `ferrobridge-validator` 0.29. A failed
  `accept` on the MLLP listener is logged and the listener goes on
  accepting, where it stopped the face. The new `[hl7v2] max_connections`
  (256 by default, above 0) bounds the MLLP connections open at once; a
  connection accepted past it is closed and logged before any byte is read.
