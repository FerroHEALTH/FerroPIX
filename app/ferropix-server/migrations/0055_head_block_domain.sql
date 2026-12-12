-- SPDX-FileCopyrightText: Cadasto B.V.
-- SPDX-License-Identifier: BUSL-1.1

-- The head's block row keeps its record's identifier domain (#1017), so an
-- ITI-119 match reads each record it blocks with from the row alone, as a
-- feed does since 0049: whether the domain is retired is one probe of the
-- small identifier_domain table, and the record and its open link are read
-- no more. A record never changes domain, so the row is written with it
-- when the record is inserted and never again. The rows are filled a
-- thousand records at a time, as 0049 filled them. No specification governs
-- the blocking: our own design.

ALTER TABLE pix.record_block ADD COLUMN domain_id uuid;

DO $$
DECLARE
    after uuid := '00000000-0000-0000-0000-000000000000';
    batch uuid[];
BEGIN
    LOOP
        SELECT array_agg(record_id ORDER BY record_id) INTO batch
        FROM (SELECT record_id FROM pix.record_block WHERE record_id > after
              ORDER BY record_id LIMIT 1000) AS page;
        EXIT WHEN batch IS NULL;
        UPDATE pix.record_block b
        SET domain_id = r.domain_id
        FROM pix.source_record r
        WHERE r.id = b.record_id AND b.record_id = ANY(batch);
        after := batch[array_upper(batch, 1)];
    END LOOP;
END
$$;

ALTER TABLE pix.record_block ALTER COLUMN domain_id SET NOT NULL;
