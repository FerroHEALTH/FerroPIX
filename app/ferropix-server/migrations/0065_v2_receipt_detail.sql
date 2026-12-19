-- SPDX-FileCopyrightText: Cadasto B.V.
-- SPDX-License-Identifier: BUSL-1.1

-- What a source's page shows of each HL7 v2 message it sent (#1134): the
-- time the sender stamped it (MSH-7, with its offset; NULL when MSH-7 names
-- no offset, since a local time of the sender is no instant), its trigger
-- event (MSH-9.2), the person its record is in afterwards and the HL7
-- table 0357 code of its first error. The lag of a message is the time
-- from its MSH-7 to its receipt. None of the four is a value of the
-- patient. A receipt written before this file carries none of them. The
-- reads go by the primary key's sender prefix: an index of their own costs
-- every ITI-8 message more WAL than its budget holds. No specification
-- governs the receipts: our own design.

ALTER TABLE pix.v2_receipt
    ADD COLUMN sent_at timestamptz,
    ADD COLUMN event text,
    ADD COLUMN person_id uuid,
    ADD COLUMN error_code text;
