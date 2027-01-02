-- SPDX-FileCopyrightText: Cadasto B.V.
-- SPDX-License-Identifier: BUSL-1.1

-- A death that one record of a person states, while another record leads (decision D43, #1420).
--
-- FHIR R4 Patient.deceased[x] is a modifier element, and no value is no statement on the
-- death. A person is shown by one record, so a death another Source stated was not shown.
-- pix.person_served holds it in deceased, empty where the leading record states what is shown.
-- The leading record's date comes first, then another date, then the latest received.
--
-- A death stays when its record is removed or its domain retired (as #1518 has it for one
-- record). A removal closes the link, so pix.death_left keeps the death for the person the record
-- was of, until the record is theirs again and speaks for itself. A record a steward moves was not
-- removed and takes its death along, and an erased one leaves nothing (ON DELETE CASCADE).
--
-- What a master identity states does not come back after a Source took its own report back
-- (D42). No specification says how the records of one person make one Patient: our own design.

ALTER TABLE pix.person_served ADD COLUMN IF NOT EXISTS deceased jsonb;
CREATE INDEX IF NOT EXISTS person_served_deceased_idx ON pix.person_served (person_id)
    WHERE deceased IS NOT NULL;

CREATE TABLE IF NOT EXISTS pix.death_left (
    record_id uuid NOT NULL REFERENCES pix.source_record (id) ON DELETE CASCADE,
    person_id uuid NOT NULL REFERENCES pix.person (id) ON DELETE CASCADE,
    deceased jsonb NOT NULL,
    confidentiality smallint,
    left_at timestamptz NOT NULL DEFAULT now(),
    PRIMARY KEY (person_id, record_id)
);
CREATE INDEX IF NOT EXISTS death_left_record_idx ON pix.death_left (record_id);

-- The deaths that became visible by this file, sent once to each subscription, a message at a
-- time, while nothing else waits for it.
CREATE TABLE IF NOT EXISTS pix.death_load (
    subscription_id uuid PRIMARY KEY REFERENCES pix.subscription (id) ON DELETE CASCADE,
    after_person uuid,
    asked_at timestamptz NOT NULL DEFAULT now(),
    done_at timestamptz
);

-- The death demographics state, NULL when they state none or that the patient lives.
CREATE OR REPLACE FUNCTION pix.death(jsonb) RETURNS jsonb
    LANGUAGE sql IMMUTABLE PARALLEL SAFE
    RETURN CASE WHEN $1 ? 'deceasedDateTime' OR $1->'deceasedBoolean' = 'true' THEN
        jsonb_strip_nulls(jsonb_build_object(
            'deceasedDateTime', $1->'deceasedDateTime',
            '_deceasedDateTime', $1->'_deceasedDateTime',
            'deceasedBoolean', $1->'deceasedBoolean',
            '_deceasedBoolean', $1->'_deceasedBoolean')) END;

-- The demographics with death in place of what they state of one, themselves without it.
CREATE OR REPLACE FUNCTION pix.with_death(demographics jsonb, death jsonb) RETURNS jsonb
    LANGUAGE sql IMMUTABLE PARALLEL SAFE
    RETURN CASE WHEN death IS NULL THEN demographics ELSE
        (demographics - '{deceasedDateTime,_deceasedDateTime,deceasedBoolean,_deceasedBoolean}'::text[])
        || death END;

-- Whether another record of the person reported a death itself and took it back after since.
CREATE OR REPLACE FUNCTION pix.death_taken_back(person uuid, record uuid, since timestamptz) RETURNS boolean
    LANGUAGE sql STABLE
    SET search_path = pg_catalog
AS $$
    SELECT EXISTS (
        SELECT 1 FROM pix.link l
        JOIN pix.source_record r ON r.id = l.record_id
        JOIN pix.source_record_version h ON h.record_id = r.id AND h.version = r.head_version
        WHERE l.person_id = person AND upper_inf(l.valid) AND r.id <> record
          AND h.received_at > since AND pix.death(h.demographics) IS NULL
          AND EXISTS (SELECT 1 FROM pix.source_record_version o
                      WHERE o.record_id = r.id AND pix.death(o.demographics) IS NOT NULL))
$$;

-- The person each of persons was merged into in the end, or themselves.
CREATE OR REPLACE FUNCTION pix.survivors(persons uuid[]) RETURNS uuid[]
    LANGUAGE sql STABLE
    SET search_path = pg_catalog
AS $$
    WITH RECURSIVE up (id, merged_into) AS (
        SELECT p.id, p.merged_into FROM pix.person p WHERE p.id = ANY(persons)
        UNION
        SELECT p.id, p.merged_into FROM up u JOIN pix.person p ON p.id = u.merged_into
    )
    SELECT coalesce(array_agg(u.id ORDER BY u.id), '{}') FROM up u WHERE u.merged_into IS NULL
$$;

-- As 0104_person_of_several_records.sql made it. A death the
-- leading record states anew or no more changes what is shown.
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
        WHERE (o.head_version, o.active, o.removed_at, o.confidentiality)
              IS DISTINCT FROM
              (n.head_version, n.active, n.removed_at, n.confidentiality)
          AND NOT coalesce(
              s.record_id = n.id
              AND o.active = n.active AND o.removed_at IS NOT DISTINCT FROM n.removed_at
              AND o.confidentiality IS NOT DISTINCT FROM n.confidentiality
              AND ov.demographics->'active' IS NOT DISTINCT FROM nv.demographics->'active'
              AND pix.death(ov.demographics) IS NOT DISTINCT FROM pix.death(nv.demographics)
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


-- As 0104_person_of_several_records.sql made it, with the death any record of the person states.
CREATE OR REPLACE FUNCTION pix.serve(persons uuid[]) RETURNS void
    LANGUAGE sql
    SET search_path = pg_catalog
AS $$
    WITH ranked AS (
        SELECT DISTINCT ON (l.person_id) l.person_id, r.id AS record_id, v.demographics,
               y.live,
               max(r.confidentiality) FILTER (WHERE y.live OR y.death IS NOT NULL) OVER every
                   AS confidentiality,
               (array_agg(r.id) FILTER (WHERE d.kind = 'master' AND y.live) OVER every)[1]
                   AS master_id,
               bool_and(coalesce(v.demographics->>'active', 'true') = 'false')
                   FILTER (WHERE y.live) OVER every AS inactive,
               (array_agg(y.death) FILTER (WHERE y.death ? 'deceasedDateTime') OVER every)[1]
                   AS dated,
               (array_agg(y.death) FILTER (WHERE y.death IS NOT NULL) OVER every)[1] AS dead
        FROM unnest(persons) AS asked (id)
        JOIN pix.link l ON l.person_id = asked.id AND upper_inf(l.valid)
        JOIN pix.source_record r ON r.id = l.record_id
        JOIN pix.identifier_domain d ON d.id = r.domain_id
        -- The head version of each record, read through its key whatever the
        -- planner guesses of the array's size.
        CROSS JOIN LATERAL (
            SELECT h.demographics,
                   CASE WHEN d.kind = 'master' THEN (
                       SELECT min(e.received_at) FROM pix.source_record_version e
                       WHERE e.record_id = r.id AND e.version > coalesce((
                           SELECT max(o.version) FROM pix.source_record_version o
                           WHERE o.record_id = r.id
                             AND o.demographics - '{link,generalPractitioner}'::text[]
                                 IS DISTINCT FROM
                                 h.demographics - '{link,generalPractitioner}'::text[]), 0)
                   ) ELSE h.received_at END AS received_at
            FROM pix.source_record_version h
            WHERE h.record_id = r.id AND h.version = r.head_version
        ) AS v
        -- A record of a retired domain shows nothing but the death it states.
        CROSS JOIN LATERAL (
            SELECT d.retired_at IS NULL AS live,
                   CASE WHEN pix.death(v.demographics) IS NOT NULL
                             AND NOT (d.kind = 'master' AND pix.death_taken_back(
                                 l.person_id, r.id, v.received_at))
                        THEN pix.death(v.demographics) END AS death
        ) AS y
        WHERE r.active AND r.removed_at IS NULL
        WINDOW every AS (
            PARTITION BY l.person_id
            ORDER BY y.live DESC, (d.kind = 'authoritative') DESC, v.received_at DESC, r.id
            ROWS BETWEEN UNBOUNDED PRECEDING AND UNBOUNDED FOLLOWING
        )
        ORDER BY l.person_id, y.live DESC, (d.kind = 'authoritative') DESC, v.received_at DESC, r.id
    ),
    chosen AS (
        SELECT k.person_id, k.record_id,
               greatest(k.confidentiality, w.confidentiality) AS confidentiality,
               nullif(k.master_id, k.record_id) AS master_id, k.demographics,
               CASE WHEN k.inactive THEN false END AS active,
               nullif(coalesce(k.dated, CASE WHEN w.deceased ? 'deceasedDateTime'
                                             THEN w.deceased END, k.dead, w.deceased),
                      pix.death(k.demographics)) AS deceased
        FROM ranked k
        -- The deaths of records removed from the person, or from one merged into them. While
        -- there are none at all, this reads no page.
        LEFT JOIN LATERAL (
            WITH RECURSIVE joined (id) AS (
                SELECT k.person_id WHERE (SELECT EXISTS (SELECT 1 FROM pix.death_left))
                UNION ALL
                SELECT p.id FROM joined j JOIN pix.person p ON p.merged_into = j.id
            )
            SELECT e.deceased, e.confidentiality
            FROM joined j JOIN pix.death_left e ON e.person_id = j.id
            WHERE NOT EXISTS (SELECT 1 FROM pix.link b
                              WHERE b.record_id = e.record_id AND upper_inf(b.valid)
                                AND b.person_id = k.person_id)
            ORDER BY e.deceased ? 'deceasedDateTime' DESC, e.left_at DESC, e.record_id
            LIMIT 1
        ) AS w ON true
        WHERE k.live
    ),
    gone AS (
        DELETE FROM pix.person_served s
        WHERE s.person_id = ANY(persons)
          AND NOT EXISTS (SELECT 1 FROM chosen c WHERE c.person_id = s.person_id)
    ),
    served AS (
        INSERT INTO pix.person_served AS s (person_id, record_id, gender, birth, confidentiality,
                                            master_id, active, deceased)
        SELECT c.person_id, c.record_id, c.demographics->>'gender',
               pix.birth_range(c.demographics->>'birthDate'), c.confidentiality,
               c.master_id, c.active, c.deceased
        FROM chosen c
        ON CONFLICT (person_id) DO UPDATE
            SET record_id = excluded.record_id, gender = excluded.gender,
                birth = excluded.birth, confidentiality = excluded.confidentiality,
                master_id = excluded.master_id, active = excluded.active,
                deceased = excluded.deceased
            WHERE (s.record_id, s.gender, s.birth, s.confidentiality, s.master_id, s.active,
                   s.deceased)
                  IS DISTINCT FROM
                  (excluded.record_id, excluded.gender, excluded.birth, excluded.confidentiality,
                   excluded.master_id, excluded.active, excluded.deceased)
    ),
    keys AS (
        SELECT DISTINCT c.person_id, k.field, k.value, k.system
        FROM chosen c, pix.search_keys(c.demographics) k
    ),
    dropped AS (
        DELETE FROM pix.person_search_key o
        WHERE o.person_id = ANY(persons)
          AND NOT EXISTS (
              SELECT 1 FROM keys k
              WHERE k.person_id = o.person_id AND k.field = o.field AND k.value = o.value
                AND k.system IS NOT DISTINCT FROM o.system
          )
    )
    INSERT INTO pix.person_search_key (person_id, field, value, system, folded)
    SELECT k.person_id, k.field, k.value, k.system, pix.folded_key(k.field, k.value)
    FROM keys k
    ON CONFLICT DO NOTHING
$$;


-- A record that is removed leaves its death with the person. Its link is still open here, and
-- the person is served again when it closes.
CREATE OR REPLACE FUNCTION pix.leave_death() RETURNS trigger
    LANGUAGE plpgsql
    SET search_path = pg_catalog
AS $$
BEGIN
    INSERT INTO pix.death_left (record_id, person_id, deceased, confidentiality)
    SELECT NEW.id, l.person_id, pix.death(v.demographics), NEW.confidentiality
    FROM pix.link l
    JOIN pix.identifier_domain d ON d.id = NEW.domain_id
    JOIN pix.source_record_version v ON v.record_id = NEW.id AND v.version = NEW.head_version
    WHERE l.record_id = NEW.id AND upper_inf(l.valid) AND pix.death(v.demographics) IS NOT NULL
      AND NOT (d.kind = 'master' AND pix.death_taken_back(l.person_id, NEW.id, v.received_at))
    ON CONFLICT (person_id, record_id) DO UPDATE
        SET deceased = excluded.deceased, confidentiality = excluded.confidentiality,
            left_at = excluded.left_at;
    RETURN NULL;
END
$$;
CREATE OR REPLACE TRIGGER source_record_death_left AFTER UPDATE OF removed_at ON pix.source_record
    FOR EACH ROW WHEN (OLD.removed_at IS NULL AND NEW.removed_at IS NOT NULL)
    EXECUTE FUNCTION pix.leave_death();

-- A merge and its undo move the deaths left with a person to the one who is shown.
CREATE OR REPLACE FUNCTION pix.serve_deaths_merged() RETURNS trigger
    LANGUAGE plpgsql
    SET search_path = pg_catalog
AS $$
BEGIN
    IF EXISTS (SELECT 1 FROM pix.death_left) THEN
        PERFORM pix.serve(pix.survivors(array_remove(
            ARRAY[NEW.id, OLD.merged_into, NEW.merged_into], NULL)));
    END IF;
    RETURN NULL;
END
$$;
CREATE OR REPLACE TRIGGER person_deaths_merged AFTER UPDATE OF merged_into ON pix.person
    FOR EACH ROW WHEN (OLD.merged_into IS DISTINCT FROM NEW.merged_into)
    EXECUTE FUNCTION pix.serve_deaths_merged();

-- An erased record takes the death it left along.
CREATE OR REPLACE FUNCTION pix.serve_deaths_erased() RETURNS trigger
    LANGUAGE plpgsql
    SET search_path = pg_catalog
AS $$
BEGIN
    IF EXISTS (SELECT 1 FROM erased) THEN
        PERFORM pix.serve(pix.survivors(ARRAY(SELECT DISTINCT e.person_id FROM erased e)));
    END IF;
    RETURN NULL;
END
$$;
CREATE OR REPLACE TRIGGER death_left_erased AFTER DELETE ON pix.death_left
    REFERENCING OLD TABLE AS erased
    FOR EACH STATEMENT EXECUTE FUNCTION pix.serve_deaths_erased();

-- The deaths of the records that are removed now, for the person each was of last.
INSERT INTO pix.death_left (record_id, person_id, deceased, confidentiality, left_at)
SELECT r.id, l.person_id, pix.death(v.demographics), r.confidentiality, r.removed_at
FROM pix.source_record r
JOIN pix.identifier_domain d ON d.id = r.domain_id
JOIN pix.source_record_version v ON v.record_id = r.id AND v.version = r.head_version
CROSS JOIN LATERAL (SELECT o.person_id FROM pix.link o WHERE o.record_id = r.id
                    ORDER BY upper(o.valid) DESC LIMIT 1) AS l
WHERE r.removed_at IS NOT NULL AND pix.death(v.demographics) IS NOT NULL
  AND NOT (d.kind = 'master' AND pix.death_taken_back(l.person_id, r.id, v.received_at))
ON CONFLICT DO NOTHING;

-- The persons of whom a record that does not lead states a death, and those one was left with,
-- a thousand at a time.
DO $$
DECLARE
    persons uuid[];
    batch uuid[];
    place integer := 1;
BEGIN
    SELECT array_agg(DISTINCT f.id ORDER BY f.id) INTO persons
    FROM (SELECT l.person_id AS id
          FROM pix.source_record_version v
          JOIN pix.source_record r ON r.id = v.record_id AND r.head_version = v.version
          JOIN pix.link l ON l.record_id = r.id AND upper_inf(l.valid)
          JOIN pix.person_served s ON s.person_id = l.person_id AND s.record_id <> r.id
          WHERE pix.death(v.demographics) IS NOT NULL
          UNION
          SELECT unnest(pix.survivors(ARRAY(SELECT person_id FROM pix.death_left)))) AS f;
    LOOP
        batch := persons[place:place + 999];
        EXIT WHEN batch IS NULL OR cardinality(batch) = 0;
        PERFORM pix.serve(batch);
        place := place + 1000;
    END LOOP;
END
$$;

INSERT INTO pix.death_load (subscription_id)
SELECT s.id FROM pix.subscription s
WHERE s.deleted_at IS NULL
  AND EXISTS (SELECT 1 FROM pix.person_served p WHERE p.deceased IS NOT NULL)
ON CONFLICT DO NOTHING;
