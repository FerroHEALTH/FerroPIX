-- SPDX-FileCopyrightText: Cadasto B.V.
-- SPDX-License-Identifier: BUSL-1.1

-- A settled message holds no patient data (#1351). Its payload names a
-- patient, and nothing reads it once the message was delivered or given up,
-- so it goes with the statement that settles the row (Regulation (EU)
-- 2016/679, Art. 5(1)(e)). The row stays for its retention. A trigger empties
-- it, so no statement that settles a row can leave the payload behind.

ALTER TABLE pix.outbox ALTER COLUMN payload_sealed DROP NOT NULL;

CREATE FUNCTION pix.empty_settled() RETURNS trigger
    LANGUAGE plpgsql
    SET search_path = pg_catalog
AS $$
BEGIN
    NEW.payload_sealed := NULL;
    NEW.without_sealed := NULL;
    RETURN NEW;
END
$$;

CREATE TRIGGER outbox_settled_empty BEFORE INSERT OR UPDATE ON pix.outbox
    FOR EACH ROW WHEN (NEW.delivered_at IS NOT NULL OR NEW.abandoned_at IS NOT NULL)
    EXECUTE FUNCTION pix.empty_settled();

UPDATE pix.outbox SET payload_sealed = NULL, without_sealed = NULL
WHERE delivered_at IS NOT NULL OR abandoned_at IS NOT NULL;

ALTER TABLE pix.outbox ADD CONSTRAINT outbox_payload_check
    CHECK ((payload_sealed IS NOT NULL) = (delivered_at IS NULL AND abandoned_at IS NULL));
