-- SPDX-FileCopyrightText: Cadasto B.V.
-- SPDX-License-Identifier: BUSL-1.1

-- What a source's page shows of each HL7 v2 message it sent (#1134): its
-- lag, the whole seconds from the instant its MSH-7 names to its receipt
-- (NULL when MSH-7 names no offset, since a local time of the sender is no
-- instant), its trigger event (MSH-9.2), the person its record is in
-- afterwards and the HL7 table 0357 code of its first error. None of the
-- four is a value of the patient. A receipt written before this file
-- carries none of them. The lag is kept as a whole number of seconds and
-- the reads go by the primary key's sender prefix, so each ITI-8 message
-- writes no more WAL than its budget holds. No specification
-- governs the receipts: our own design.

ALTER TABLE pix.v2_receipt
    ADD COLUMN lag_seconds integer,
    ADD COLUMN event text,
    ADD COLUMN person_id uuid,
    ADD COLUMN error_code text;
