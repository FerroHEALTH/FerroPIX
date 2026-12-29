-- no-transaction
-- SPDX-FileCopyrightText: Cadasto B.V.
-- SPDX-License-Identifier: BUSL-1.1

-- Empties the messages settled before 0091 (#1351), a thousand to a
-- transaction, so a sender or a prune waits for one batch at most and a feed
-- for none, and then validates the constraint, whose scan blocks no write.
-- One statement: PostgreSQL lets a DO block commit only when it is alone. A run
-- that is cut short records nothing and goes on where it was at the next start.

DO $$
DECLARE
    behind uuid := '00000000-0000-0000-0000-000000000000';
    batch uuid[];
BEGIN
    LOOP
        SELECT array_agg(n.id ORDER BY n.id) INTO batch
        FROM (
            SELECT o.id FROM pix.outbox o
            WHERE o.id > behind AND o.payload_sealed IS NOT NULL
              AND (o.delivered_at IS NOT NULL OR o.abandoned_at IS NOT NULL)
            ORDER BY o.id LIMIT 1000
        ) n;
        EXIT WHEN batch IS NULL;
        UPDATE pix.outbox SET payload_sealed = NULL, without_sealed = NULL
        WHERE id = ANY(batch);
        behind := batch[cardinality(batch)];
        COMMIT;
    END LOOP;
    ALTER TABLE pix.outbox VALIDATE CONSTRAINT outbox_payload_check;
END
$$;
