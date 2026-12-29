-- SPDX-FileCopyrightText: Cadasto B.V.
-- SPDX-License-Identifier: BUSL-1.1

-- The confidentiality a person is served with (#1341): the strictest code of
-- HL7 v3 Confidentiality any of the records it is served from has, as its place
-- from 0, U, over L, M, N and R to 5, V. FHIR R4 has a server preserve the labels
-- of a write (Resource, meta.security); keeping one kind and joining Sources by
-- the strictest is our own design. A record stored before this file has none.
--
-- pix.source_record holds the code of the record alone, in two bytes: its lookup by
-- an identifier in a store without statistics rests on the width of its row, from
-- which PostgreSQL estimates how many records a domain has. What the code is made of
-- stands in pix.record_confidentiality, which holds a row only for a record with a
-- code, so a feed that states none pays nothing for it: stated is what its Source
-- stated last, and given what the Source's own merges brought (#1356), by the record
-- that was replaced, so an undo takes back what its merge gave. No foreign key names
-- the record, as in 0089_identifier_given.sql.
--
-- The check stays NOT VALID, as in 0044: PostgreSQL enforces it on every row
-- written, and validating it would read every record while feeds wait.

ALTER TABLE pix.source_record ADD COLUMN IF NOT EXISTS confidentiality smallint;
ALTER TABLE pix.source_record ADD CONSTRAINT source_record_confidentiality_check
    CHECK (confidentiality BETWEEN 0 AND 5) NOT VALID;
ALTER TABLE pix.person_served ADD COLUMN IF NOT EXISTS confidentiality smallint;

CREATE TABLE pix.record_confidentiality (
    record_id uuid PRIMARY KEY,
    stated smallint,
    given jsonb NOT NULL DEFAULT '{}',
    CONSTRAINT record_confidentiality_stated_check CHECK (stated BETWEEN 0 AND 5)
);

-- As 0063_person_changed.sql made it, with the confidentiality among what a
-- revision can change of its person.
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

-- As 0032_person_search.sql made it, with the strictest code of the records it
-- reads. The window has the order of the DISTINCT ON, so one sort serves both.
CREATE OR REPLACE FUNCTION pix.serve(persons uuid[]) RETURNS void
    LANGUAGE sql
    SET search_path = pg_catalog
AS $$
    WITH chosen AS (
        SELECT DISTINCT ON (l.person_id) l.person_id, r.id AS record_id, v.demographics,
               max(r.confidentiality) OVER (
                   PARTITION BY l.person_id
                   ORDER BY (d.kind = 'authoritative') DESC, v.received_at DESC, r.id
                   ROWS BETWEEN UNBOUNDED PRECEDING AND UNBOUNDED FOLLOWING
               ) AS confidentiality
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
        ORDER BY l.person_id, (d.kind = 'authoritative') DESC, v.received_at DESC, r.id
    ),
    gone AS (
        DELETE FROM pix.person_served s
        WHERE s.person_id = ANY(persons)
          AND NOT EXISTS (SELECT 1 FROM chosen c WHERE c.person_id = s.person_id)
    ),
    served AS (
        INSERT INTO pix.person_served AS s (person_id, record_id, gender, birth, confidentiality)
        SELECT c.person_id, c.record_id, c.demographics->>'gender',
               pix.birth_range(c.demographics->>'birthDate'), c.confidentiality
        FROM chosen c
        ON CONFLICT (person_id) DO UPDATE
            SET record_id = excluded.record_id, gender = excluded.gender,
                birth = excluded.birth, confidentiality = excluded.confidentiality
            WHERE (s.record_id, s.gender, s.birth, s.confidentiality)
                  IS DISTINCT FROM
                  (excluded.record_id, excluded.gender, excluded.birth, excluded.confidentiality)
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
