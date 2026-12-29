-- SPDX-FileCopyrightText: Cadasto B.V.
-- SPDX-License-Identifier: BUSL-1.1

-- The end of the number of an authoritative domain that a record is fed under (#1374).
--
-- own_period holds the start and the end its Source states of it, as
-- pix.identifier_period.period does. own_doubt_at is the first moment at which it may be
-- over, own_over_at the moment from which it is over everywhere: they differ for a date
-- without a time zone alone. From own_over_at on the number finds nobody by this record.
--
-- passed_at is when another patient was fed under the number: the record keeps its
-- number, its versions and its link, and the number is the key of a new record. So a
-- number is the key of one record that did not pass it on. No specification governs
-- this: our own design.

ALTER TABLE pix.source_record
    ADD COLUMN IF NOT EXISTS own_period text,
    ADD COLUMN IF NOT EXISTS own_doubt_at timestamptz,
    ADD COLUMN IF NOT EXISTS own_over_at timestamptz,
    ADD COLUMN IF NOT EXISTS passed_at timestamptz,
    ADD CONSTRAINT source_record_passed_check
        CHECK (passed_at IS NULL OR own_over_at IS NOT NULL);

ALTER TABLE pix.source_record DROP CONSTRAINT source_record_identifier_key;
CREATE UNIQUE INDEX source_record_identifier_key
    ON pix.source_record (domain_id, identifier_hmac) WHERE passed_at IS NULL;
CREATE INDEX source_record_passed_idx
    ON pix.source_record (domain_id, identifier_hmac) WHERE passed_at IS NOT NULL;
