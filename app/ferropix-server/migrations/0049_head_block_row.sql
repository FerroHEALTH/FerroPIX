-- SPDX-FileCopyrightText: Cadasto B.V.
-- SPDX-License-Identifier: BUSL-1.1

-- The head's block row keeps what the feed's blocking read filters and
-- scores by (#1021): the head version, whether the record is active and
-- removed, the person its open link names, and the identifiers its head
-- carries, each as the domain's 16 bytes and the 32-byte HMAC, ordered by
-- domain and HMAC (null for a head that carries none). A blocking read then
-- reads one index entry and one row a record, where it read the record, its
-- open link through the link index and the head's identifiers. Every writer
-- of a head, a link, the active flag or removed_at writes the row in the
-- statement it already runs, so the row is never out of step with what it
-- copies. The rows get room for an update on their own page, since every
-- revision moves head_version. The rows are filled a thousand records at a
-- time, so no statement reads the whole store at once. No specification
-- governs the blocking: our own design.

ALTER TABLE pix.record_block
    ADD COLUMN head_version integer NOT NULL DEFAULT 1,
    ADD COLUMN active boolean NOT NULL DEFAULT true,
    ADD COLUMN removed boolean NOT NULL DEFAULT false,
    ADD COLUMN person_id uuid,
    ADD COLUMN carried bytea,
    SET (fillfactor = 85);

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
        SET head_version = r.head_version,
            active = r.active,
            removed = r.removed_at IS NOT NULL,
            person_id = (SELECT l.person_id FROM pix.link l
                         WHERE l.record_id = r.id AND upper_inf(l.valid)),
            carried = (SELECT string_agg(uuid_send(c.domain_id) || c.identifier_hmac, ''::bytea
                                         ORDER BY c.domain_id, c.identifier_hmac)
                       FROM pix.carried_identifier c
                       WHERE c.record_id = r.id AND c.version = r.head_version)
        FROM pix.source_record r
        WHERE r.id = b.record_id AND b.record_id = ANY(batch);
        after := batch[array_upper(batch, 1)];
    END LOOP;
END
$$;

ALTER TABLE pix.record_block
    ALTER COLUMN head_version DROP DEFAULT,
    ALTER COLUMN active DROP DEFAULT,
    ALTER COLUMN removed DROP DEFAULT;
