-- SPDX-FileCopyrightText: Cadasto B.V.
-- SPDX-License-Identifier: BUSL-1.1

-- The time each person last changed, which the operator API's person list
-- is ordered by, newest first, through an index (#1132). A person changes
-- when a link of it opens, closes or moves, when a record it holds changes
-- what the person shows (pix.serve recomputes it), and when its status
-- changes. Statement triggers beside the pix.serve triggers of 0032 keep
-- it, writing each person at most once per transaction; a revision that
-- changes nothing the person shows writes nothing, as in 0032. The rows
-- made before this file read their time from the history the links and the
-- versions keep.
--
-- A merge and an outbox row each record the transaction that wrote them, so
-- a merge names exactly the notifications its own transaction wrote. No
-- specification governs either: our own design.

ALTER TABLE pix.person ADD COLUMN changed_at timestamptz;

WITH linked AS (
    SELECT person_id,
           max(greatest(lower(valid), CASE WHEN upper_inf(valid) THEN NULL ELSE upper(valid) END))
               AS at
    FROM pix.link GROUP BY person_id
), fed AS (
    SELECT l.person_id, max(v.received_at) AS at
    FROM pix.link l
    JOIN pix.source_record r ON r.id = l.record_id
    JOIN pix.source_record_version v ON v.record_id = r.id AND v.version = r.head_version
    WHERE upper_inf(l.valid)
    GROUP BY l.person_id
)
UPDATE pix.person p
SET changed_at = greatest(p.created_at, linked.at, fed.at)
FROM linked LEFT JOIN fed USING (person_id)
WHERE linked.person_id = p.id;

UPDATE pix.person SET changed_at = created_at WHERE changed_at IS NULL;

ALTER TABLE pix.person
    ALTER COLUMN changed_at SET DEFAULT now(),
    ALTER COLUMN changed_at SET NOT NULL;

CREATE INDEX person_changed_idx ON pix.person (changed_at DESC, id DESC);

-- Sets the change time of each of persons to the transaction's, unless the
-- transaction already set it.
CREATE FUNCTION pix.touch(persons uuid[]) RETURNS void
    LANGUAGE sql
    SET search_path = pg_catalog
AS $$
    UPDATE pix.person SET changed_at = now()
    WHERE id = ANY(persons) AND changed_at < now()
$$;

-- The persons whose links a statement opened.
CREATE FUNCTION pix.touch_links_opened() RETURNS trigger
    LANGUAGE plpgsql
    SET search_path = pg_catalog
AS $$
BEGIN
    PERFORM pix.touch(ARRAY(SELECT DISTINCT person_id FROM opened));
    RETURN NULL;
END
$$;

-- The persons whose links a statement closed or moved, before and after; a
-- statement that rewrites a link's evidence alone changes no person.
CREATE FUNCTION pix.touch_links_changed() RETURNS trigger
    LANGUAGE plpgsql
    SET search_path = pg_catalog
AS $$
DECLARE
    persons uuid[];
BEGIN
    SELECT ARRAY(
        SELECT o.person_id FROM before_change o JOIN after_change n ON n.id = o.id
        WHERE (o.valid, o.person_id) IS DISTINCT FROM (n.valid, n.person_id)
        UNION
        SELECT n.person_id FROM before_change o JOIN after_change n ON n.id = o.id
        WHERE (o.valid, o.person_id) IS DISTINCT FROM (n.valid, n.person_id)
    ) INTO persons;
    IF cardinality(persons) > 0 THEN
        PERFORM pix.touch(persons);
    END IF;
    RETURN NULL;
END
$$;

-- The persons pix.serve recomputes for a statement on their records: a
-- revision that changes nothing a search or the served row reads changes
-- nothing the person shows, so it neither recomputes nor touches it and
-- runs one statement, as in 0032.
CREATE OR REPLACE FUNCTION pix.serve_records_changed() RETURNS trigger
    LANGUAGE plpgsql
    SET search_path = pg_catalog
AS $$
DECLARE
    persons uuid[];
BEGIN
    SELECT ARRAY(
        SELECT DISTINCT l.person_id
        FROM after_change n
        JOIN before_change o ON o.id = n.id
        JOIN pix.link l ON l.record_id = n.id AND upper_inf(l.valid)
        LEFT JOIN pix.person_served s ON s.person_id = l.person_id
        LEFT JOIN pix.source_record_version ov
            ON ov.record_id = o.id AND ov.version = o.head_version
        LEFT JOIN pix.source_record_version nv
            ON nv.record_id = n.id AND nv.version = n.head_version
        WHERE (o.head_version, o.active, o.removed_at)
              IS DISTINCT FROM (n.head_version, n.active, n.removed_at)
          AND NOT coalesce(
              s.record_id = n.id
              AND o.active = n.active AND o.removed_at IS NOT DISTINCT FROM n.removed_at
              AND pix.searched(ov.demographics) = pix.searched(nv.demographics),
              false
          )
    ) INTO persons;
    IF cardinality(persons) > 0 THEN
        PERFORM pix.serve(persons);
        PERFORM pix.touch(persons);
    END IF;
    RETURN NULL;
END
$$;

-- A person whose status a statement changed.
CREATE FUNCTION pix.touch_person() RETURNS trigger
    LANGUAGE plpgsql
    SET search_path = pg_catalog
AS $$
BEGIN
    NEW.changed_at := now();
    RETURN NEW;
END
$$;

CREATE TRIGGER link_opened_touched AFTER INSERT ON pix.link
    REFERENCING NEW TABLE AS opened
    FOR EACH STATEMENT EXECUTE FUNCTION pix.touch_links_opened();

CREATE TRIGGER link_changed_touched AFTER UPDATE ON pix.link
    REFERENCING OLD TABLE AS before_change NEW TABLE AS after_change
    FOR EACH STATEMENT EXECUTE FUNCTION pix.touch_links_changed();

CREATE TRIGGER person_status_touched BEFORE UPDATE OF status, merged_into ON pix.person
    FOR EACH ROW WHEN ((OLD.status, OLD.merged_into) IS DISTINCT FROM (NEW.status, NEW.merged_into))
    EXECUTE FUNCTION pix.touch_person();

ALTER TABLE pix.merge ADD COLUMN xact xid8;
ALTER TABLE pix.merge ALTER COLUMN xact SET DEFAULT pg_current_xact_id();
ALTER TABLE pix.outbox ADD COLUMN xact xid8;
ALTER TABLE pix.outbox ALTER COLUMN xact SET DEFAULT pg_current_xact_id();
CREATE INDEX outbox_xact_idx ON pix.outbox (xact) WHERE xact IS NOT NULL;
