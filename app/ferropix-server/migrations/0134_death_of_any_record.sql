-- SPDX-FileCopyrightText: Cadasto B.V.
-- SPDX-License-Identifier: BUSL-1.1

-- A death that one record of a person states, while another record leads (decision D43, #1420).
--
-- FHIR R4 Patient.deceased[x] is a modifier element, and no value is no statement on the
-- death. A person is shown by one record, so a death another Source stated was not shown.
-- pix.person_served holds it in deceased: NULL where the leading record states what is shown, and
-- an empty object where that record states a death that another one took back.
-- The leading record's date comes first, then another date, then an authoritative record's word,
-- then the latest received.
--
-- Nothing else is kept: pix.serve reads the last word of each record. A record is of the person
-- its last link names, so one that was removed keeps its death with them, one that is theirs
-- again speaks for itself, one a steward moved takes its death along, and an erased one leaves
-- nothing. A record its Source replaced by another speaks until the survivor says a word itself.
--
-- What a master identity states does not come back after a Source took its own report back
-- (D42). No specification says how the records of one person make one Patient: our own design.

ALTER TABLE pix.person_served ADD COLUMN IF NOT EXISTS deceased jsonb;
CREATE INDEX IF NOT EXISTS person_served_deceased_idx ON pix.person_served (person_id)
    WHERE deceased IS NOT NULL;
-- The records that left a person, and the ones their Source replaced or removed.
CREATE INDEX IF NOT EXISTS link_closed_person_idx ON pix.link (person_id)
    WHERE NOT upper_inf(valid);
CREATE INDEX IF NOT EXISTS source_record_left_idx ON pix.source_record (replaced_by)
    WHERE removed_at IS NOT NULL OR NOT active;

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
-- Whether another record reported a death itself and took it back after record stated its own, while
-- both were of one person. A record is so with each person it was of until it left them, and with
-- the last one for good.
CREATE OR REPLACE FUNCTION pix.death_taken_back(record uuid) RETURNS boolean
    LANGUAGE sql STABLE
    SET search_path = pg_catalog
AS $$
    WITH RECURSIVE joined (id, until) AS (
        SELECT l.person_id, CASE WHEN EXISTS (
            SELECT 1 FROM pix.link n WHERE n.record_id = l.record_id AND lower(n.valid) > lower(l.valid))
            THEN upper(l.valid) ELSE 'infinity' END
        FROM pix.link l WHERE l.record_id = record
        UNION ALL
        SELECT p.id, j.until FROM joined j JOIN pix.person p ON p.merged_into = j.id
    ),
    said (since) AS (
        SELECT min(e.received_at)
        FROM pix.source_record r
        JOIN pix.source_record_version h ON h.record_id = r.id AND h.version = r.head_version
        JOIN pix.source_record_version e ON e.record_id = r.id
        WHERE r.id = record AND e.version > coalesce((
            SELECT max(o.version) FROM pix.source_record_version o
            WHERE o.record_id = r.id
              AND o.demographics - '{link,generalPractitioner}'::text[]
                  IS DISTINCT FROM h.demographics - '{link,generalPractitioner}'::text[]), 0)
    ),
    theirs (record_id, until) AS (
        SELECT l.record_id, j.until
        FROM joined j JOIN pix.link l ON l.person_id = j.id AND upper_inf(l.valid)
        UNION ALL
        SELECT l.record_id, least(j.until, upper(l.valid))
        FROM joined j JOIN pix.link l ON l.person_id = j.id AND NOT upper_inf(l.valid)
    )
    SELECT EXISTS (
        SELECT 1 FROM said s CROSS JOIN theirs t
        CROSS JOIN LATERAL (
            SELECT h.version, h.received_at, h.demographics FROM pix.source_record_version h
            WHERE h.record_id = t.record_id AND h.received_at <= t.until
            ORDER BY h.version DESC LIMIT 1) AS w
        WHERE t.record_id <> record AND w.received_at > s.since AND pix.death(w.demographics) IS NULL
          AND EXISTS (SELECT 1 FROM pix.source_record_version o
                      WHERE o.record_id = t.record_id AND o.version < w.version
                        AND pix.death(o.demographics) IS NOT NULL))
$$;

-- The deaths this file found in a record that no longer speaks: removed, replaced by its Source,
-- or of a retired domain. They were not shown, and a record may have been removed because it was
-- registered under the wrong patient, so none is shown before a steward was asked (#1536). The
-- word of a later version is none of these.
DO $$
BEGIN
    IF to_regclass('pix.death_held') IS NULL THEN
        CREATE TABLE pix.death_held (
            record_id uuid PRIMARY KEY REFERENCES pix.source_record (id) ON DELETE CASCADE,
            version integer NOT NULL
        );
        INSERT INTO pix.death_held (record_id, version)
        SELECT r.id, r.head_version
        FROM pix.source_record r
        JOIN pix.identifier_domain d ON d.id = r.domain_id
        JOIN pix.source_record_version v ON v.record_id = r.id AND v.version = r.head_version
        WHERE (r.removed_at IS NOT NULL OR NOT r.active OR d.retired_at IS NOT NULL)
          AND pix.death(v.demographics) IS NOT NULL;
    END IF;
END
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

-- As 0104_person_of_several_records.sql made it. What the leading record says of a death changes
-- what is shown, and a record replaced by another changes the person of that one too.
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
              AND ov.demographics->'deceasedBoolean'
                  IS NOT DISTINCT FROM nv.demographics->'deceasedBoolean'
              AND pix.searched(ov.demographics) = pix.searched(nv.demographics),
              false
          )
        UNION
        SELECT l.person_id
        FROM after_change n
        JOIN before_change o ON o.id = n.id
        JOIN pix.link l ON l.record_id = coalesce(n.replaced_by, o.replaced_by) AND upper_inf(l.valid)
        WHERE n.replaced_by IS DISTINCT FROM o.replaced_by
    ) INTO persons;
    IF cardinality(persons) > 0 THEN
        PERFORM pix.serve(persons);
        PERFORM pix.touch(persons);
    END IF;
    RETURN NULL;
END
$$;

-- The death of the records that left person: those whose last link names them, or one merged into
-- them, and those their Source replaced by one of theirs, while that one says no word itself. NULL
-- asks for none.
CREATE OR REPLACE FUNCTION pix.death_left(person uuid)
    RETURNS TABLE (deceased jsonb, confidentiality smallint)
    LANGUAGE sql STABLE STRICT ROWS 1
    SET search_path = pg_catalog
AS $$
    WITH RECURSIVE joined (id) AS (
        SELECT person
        UNION ALL
        SELECT p.id FROM joined j JOIN pix.person p ON p.merged_into = j.id
    ),
    spoke (id, head_version, gone, quiet) AS (
        SELECT r.id, r.head_version, t.gone, true
        FROM (
            SELECT l.record_id, false AS gone
            FROM joined j JOIN pix.link l ON l.person_id = j.id AND upper_inf(l.valid)
            UNION ALL
            SELECT l.record_id, true
            FROM joined j JOIN pix.link l ON l.person_id = j.id AND NOT upper_inf(l.valid)
            WHERE NOT EXISTS (SELECT 1 FROM pix.link n WHERE n.record_id = l.record_id
                                AND lower(n.valid) > lower(l.valid))
        ) AS t
        JOIN pix.source_record r ON r.id = t.record_id AND r.active
        UNION ALL
        SELECT r.id, r.head_version, true, s.quiet AND NOT EXISTS (
            SELECT 1 FROM pix.source_record_version o
            WHERE o.record_id = s.id
              AND o.demographics ?| '{deceasedDateTime,deceasedBoolean}'::text[]
              AND (o.version = s.head_version
                   OR o.received_at > (SELECT max(upper(l.valid)) FROM pix.link l
                                       WHERE l.record_id = r.id)))
        FROM spoke s JOIN pix.source_record r ON r.replaced_by = s.id AND NOT r.active
    )
    SELECT pix.death(v.demographics) AS deceased, r.confidentiality
    FROM spoke s
    JOIN pix.source_record r ON r.id = s.id
    JOIN pix.identifier_domain d ON d.id = r.domain_id
    JOIN pix.source_record_version v ON v.record_id = s.id AND v.version = s.head_version
    WHERE s.gone AND s.quiet AND pix.death(v.demographics) IS NOT NULL
      AND NOT EXISTS (SELECT 1 FROM pix.death_held h
                      WHERE h.record_id = s.id AND h.version = s.head_version)
      AND NOT (d.kind = 'master' AND pix.death_taken_back(s.id))
    ORDER BY v.demographics ? 'deceasedDateTime' DESC, (d.kind = 'authoritative') DESC,
             v.received_at DESC, s.id
    LIMIT 1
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
                             AND NOT (d.kind = 'master' AND pix.death_taken_back(r.id))
                             AND NOT (d.retired_at IS NOT NULL AND EXISTS (
                                 SELECT 1 FROM pix.death_held h
                                 WHERE h.record_id = r.id AND h.version = r.head_version))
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
               coalesce(k.dated, CASE WHEN w.deceased ? 'deceasedDateTime' THEN w.deceased END,
                        k.dead, w.deceased) AS deceased
        FROM ranked k
        -- Asked for a person whom a record left, or whose record replaced one, and for nobody
        -- while no record of the store was removed or replaced.
        LEFT JOIN LATERAL pix.death_left(CASE WHEN
            (SELECT EXISTS (SELECT 1 FROM pix.source_record g
                            WHERE g.removed_at IS NOT NULL OR NOT g.active))
            AND (EXISTS (SELECT 1 FROM pix.link l
                         WHERE l.person_id = k.person_id AND NOT upper_inf(l.valid))
                 OR EXISTS (SELECT 1 FROM pix.person p WHERE p.merged_into = k.person_id)
                 OR EXISTS (SELECT 1 FROM pix.link l
                            JOIN pix.source_record g ON g.replaced_by = l.record_id AND NOT g.active
                            WHERE l.person_id = k.person_id AND upper_inf(l.valid)))
            THEN k.person_id END) AS w ON true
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
               c.master_id, c.active,
               CASE WHEN c.deceased IS DISTINCT FROM pix.death(c.demographics)
                    THEN coalesce(c.deceased, '{}') END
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

-- A merge of two persons and its undo move the deaths of the records that left.
CREATE OR REPLACE FUNCTION pix.serve_deaths_merged() RETURNS trigger
    LANGUAGE plpgsql
    SET search_path = pg_catalog
AS $$
BEGIN
    IF EXISTS (SELECT 1 FROM pix.source_record g WHERE g.removed_at IS NOT NULL OR NOT g.active) THEN
        PERFORM pix.serve(pix.survivors(array_remove(
            ARRAY[NEW.id, OLD.merged_into, NEW.merged_into], NULL)));
    END IF;
    RETURN NULL;
END
$$;
CREATE OR REPLACE TRIGGER person_deaths_merged AFTER UPDATE OF merged_into ON pix.person
    FOR EACH ROW WHEN (OLD.merged_into IS DISTINCT FROM NEW.merged_into)
    EXECUTE FUNCTION pix.serve_deaths_merged();

-- The persons of whom a record that does not lead, or a master identity, states a death, a
-- thousand at a time.
DO $$
DECLARE
    persons uuid[];
    batch uuid[];
    place integer := 1;
BEGIN
    SELECT array_agg(DISTINCT l.person_id ORDER BY l.person_id) INTO persons
    FROM pix.source_record_version v
    JOIN pix.source_record r ON r.id = v.record_id AND r.head_version = v.version
    JOIN pix.link l ON l.record_id = r.id AND upper_inf(l.valid)
    JOIN pix.identifier_domain d ON d.id = r.domain_id
    JOIN pix.person_served s ON s.person_id = l.person_id
        AND (s.record_id <> r.id OR d.kind = 'master')
    WHERE pix.death(v.demographics) IS NOT NULL;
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
