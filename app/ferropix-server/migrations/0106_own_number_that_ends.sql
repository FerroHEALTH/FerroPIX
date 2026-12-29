-- SPDX-FileCopyrightText: Cadasto B.V.
-- SPDX-License-Identifier: BUSL-1.1

-- The end of the number of an authoritative domain that a record is fed under (#1374).
--
-- own_period holds the start and the end its Source states of it, as
-- pix.identifier_period.period does. own_doubt_at is the first moment at which it may be
-- over, own_over_at the moment from which it is over everywhere: they differ for a date
-- without a time zone alone. From own_over_at on the number finds nobody by this record.
--
-- former is 0 for the record a number is the key of. When another patient is fed under
-- the number, the record keeps its number, its versions and its link, former becomes its
-- place among those that had the number before, from 1, and a new record gets the 0 and is
-- reissued: whose record a later message under the number means is asked. No specification
-- governs this: our own design.

ALTER TABLE pix.source_record
    ADD COLUMN IF NOT EXISTS own_period text,
    ADD COLUMN IF NOT EXISTS own_doubt_at timestamptz,
    ADD COLUMN IF NOT EXISTS own_over_at timestamptz,
    ADD COLUMN IF NOT EXISTS former integer NOT NULL DEFAULT 0,
    ADD COLUMN IF NOT EXISTS reissued boolean,
    ADD CONSTRAINT source_record_former_check
        CHECK (former = 0 OR (former > 0 AND own_over_at IS NOT NULL));

ALTER TABLE pix.source_record
    DROP CONSTRAINT source_record_identifier_key,
    ADD CONSTRAINT source_record_identifier_key
        UNIQUE (domain_id, identifier_hmac, former);
