-- SPDX-FileCopyrightText: Cadasto B.V.
-- SPDX-License-Identifier: BUSL-1.1

-- The security labels a person is served with (#1341): each label of the
-- current versions of the records the person is served from, once, so a
-- Source that states none takes none away. FHIR R4 has a server preserve the
-- labels of a write (Resource, meta.security); how those of several Sources
-- are joined is our own design. A version stored before this file holds no
-- label, so there is nothing to compute for it.

ALTER TABLE pix.person_served ADD COLUMN IF NOT EXISTS security jsonb;

-- What the served row and the search keys are made of, the labels included, so
-- a revision that changes a label alone is served.
CREATE OR REPLACE FUNCTION pix.searched(jsonb) RETURNS jsonb
    LANGUAGE sql IMMUTABLE PARALLEL SAFE
    RETURN jsonb_build_object(
        'name', $1->'name', 'address', $1->'address', 'telecom', $1->'telecom',
        'extension', $1->'extension', 'gender', $1->'gender', 'birthDate', $1->'birthDate',
        'security', $1->'meta'->'security'
    );

-- As 0032_person_search.sql made it, with the labels of every record it reads.
CREATE OR REPLACE FUNCTION pix.serve(persons uuid[]) RETURNS void
    LANGUAGE sql
    SET search_path = pg_catalog
AS $$
    WITH held AS (
        SELECT l.person_id, r.id AS record_id, d.kind, v.demographics, v.received_at
        FROM unnest(persons) AS asked (id)
        JOIN pix.link l ON l.person_id = asked.id AND upper_inf(l.valid)
        JOIN pix.source_record r ON r.id = l.record_id
        JOIN pix.identifier_domain d ON d.id = r.domain_id
        -- The head version of each record, read through its key whatever the
        -- planner guesses of the array's size.
        CROSS JOIN LATERAL (
            SELECT h.demographics, h.received_at
            FROM pix.source_record_version h
            WHERE h.record_id = r.id AND h.version = r.head_version
        ) AS v
        WHERE r.active AND r.removed_at IS NULL AND d.retired_at IS NULL
    ),
    labels AS (
        SELECT h.person_id, jsonb_agg(DISTINCT label.coding) AS security
        FROM held h
        CROSS JOIN LATERAL jsonb_array_elements(h.demographics->'meta'->'security')
            AS label (coding)
        GROUP BY h.person_id
    ),
    chosen AS (
        SELECT DISTINCT ON (h.person_id) h.person_id, h.record_id, h.demographics,
               (SELECT a.security FROM labels a WHERE a.person_id = h.person_id) AS security
        FROM held h
        ORDER BY h.person_id, (h.kind = 'authoritative') DESC, h.received_at DESC, h.record_id
    ),
    gone AS (
        DELETE FROM pix.person_served s
        WHERE s.person_id = ANY(persons)
          AND NOT EXISTS (SELECT 1 FROM chosen c WHERE c.person_id = s.person_id)
    ),
    served AS (
        INSERT INTO pix.person_served AS s (person_id, record_id, gender, birth, security)
        SELECT c.person_id, c.record_id, c.demographics->>'gender',
               pix.birth_range(c.demographics->>'birthDate'), c.security
        FROM chosen c
        ON CONFLICT (person_id) DO UPDATE
            SET record_id = excluded.record_id, gender = excluded.gender,
                birth = excluded.birth, security = excluded.security
            WHERE (s.record_id, s.gender, s.birth, s.security)
                  IS DISTINCT FROM
                  (excluded.record_id, excluded.gender, excluded.birth, excluded.security)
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
