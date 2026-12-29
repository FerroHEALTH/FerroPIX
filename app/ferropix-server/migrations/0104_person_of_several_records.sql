-- SPDX-FileCopyrightText: Cadasto B.V.
-- SPDX-License-Identifier: BUSL-1.1

-- What a person shows beside its leading record (decision D42, #1343, #1340).
--
-- A person is shown by one record, and what a master identity alone states was gone
-- when another Source's record led. PMIR 1.6.0 §2:3.93.4.1.3 has the Registry persist
-- the Patient Master Identities, and its Volume 1 §49.1.1.1 make them available in
-- ITI-78. So an element the leading record does not state is shown as the master
-- identity states it: pix.beside joins the two, and master_id names the record of the
-- master domain, empty when the person has none or it leads itself.
--
-- active is false when every record of the person is one its Source calls inactive
-- (FHIR R4 Patient.active, a modifier element), and empty for every other person, so a
-- person nobody says that of pays nothing for either column. No specification says how
-- the records of one person make one Patient: our own design.

ALTER TABLE pix.person_served ADD COLUMN IF NOT EXISTS master_id uuid;
ALTER TABLE pix.person_served ADD COLUMN IF NOT EXISTS active boolean;

-- The element a member of a FHIR JSON object belongs to: the value of a primitive and
-- its extensions under the underscore, and each type of a choice, are one element.
CREATE OR REPLACE FUNCTION pix.element_of(member text) RETURNS text
    LANGUAGE sql IMMUTABLE PARALLEL SAFE STRICT
    RETURN regexp_replace(ltrim(member, '_'), '^(deceased|multipleBirth).*$', '\1');

-- The demographics leading with each element it does not state as master states it. The
-- links to related persons of both stay, and of the extensions of master those of a
-- kind that leading has none of. active is of one record alone and is left out.
CREATE OR REPLACE FUNCTION pix.beside(leading_one jsonb, master jsonb) RETURNS jsonb
    LANGUAGE sql IMMUTABLE PARALLEL SAFE
    SET search_path = pg_catalog
AS $$
    SELECT coalesce((
               SELECT jsonb_object_agg(m.key, m.value) FROM jsonb_each(master) m
               WHERE m.key <> 'active' AND NOT EXISTS (
                   SELECT 1 FROM jsonb_object_keys(leading_one) l
                   WHERE pix.element_of(l) = pix.element_of(m.key))
           ), '{}')
        || leading_one
        || CASE WHEN leading_one ? 'link' AND master ? 'link' THEN jsonb_build_object('link',
               (leading_one->'link') || coalesce((
                   SELECT jsonb_agg(m.link) FROM jsonb_array_elements(master->'link') m (link)
                   WHERE NOT (leading_one->'link') @> jsonb_build_array(m.link)), '[]'))
           ELSE '{}' END
        || CASE WHEN leading_one ? 'extension' AND master ? 'extension' THEN jsonb_build_object(
               'extension',
               (leading_one->'extension') || coalesce((
                   SELECT jsonb_agg(m.held) FROM jsonb_array_elements(master->'extension') m (held)
                   WHERE NOT EXISTS (
                       SELECT 1 FROM jsonb_array_elements(leading_one->'extension') l (held)
                       WHERE l.held->'url' = m.held->'url')), '[]'))
           ELSE '{}' END
$$;

-- As 0094_confidentiality.sql made it, with active among what a revision can change of
-- its person. A person with a master identity beside its leading record is always
-- recomputed, since what the leading record leaves out shows there.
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
              s.record_id = n.id AND s.master_id IS NULL
              AND o.active = n.active AND o.removed_at IS NOT DISTINCT FROM n.removed_at
              AND o.confidentiality IS NOT DISTINCT FROM n.confidentiality
              AND ov.demographics->'active' IS NOT DISTINCT FROM nv.demographics->'active'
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

-- As 0094_confidentiality.sql made it, with the master identity beside the leading
-- record and whether every record is inactive, read from the window it had.
CREATE OR REPLACE FUNCTION pix.serve(persons uuid[]) RETURNS void
    LANGUAGE sql
    SET search_path = pg_catalog
AS $$
    WITH ranked AS (
        SELECT DISTINCT ON (l.person_id) l.person_id, r.id AS record_id, v.demographics,
               max(r.confidentiality) OVER every AS confidentiality,
               (array_agg(r.id) FILTER (WHERE d.kind = 'master') OVER every)[1] AS master_id,
               (array_agg(v.demographics) FILTER (WHERE d.kind = 'master') OVER every)[1]
                   AS master,
               bool_and(coalesce(v.demographics->>'active', 'true') = 'false') OVER every
                   AS inactive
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
        WINDOW every AS (
            PARTITION BY l.person_id
            ORDER BY (d.kind = 'authoritative') DESC, v.received_at DESC, r.id
            ROWS BETWEEN UNBOUNDED PRECEDING AND UNBOUNDED FOLLOWING
        )
        ORDER BY l.person_id, (d.kind = 'authoritative') DESC, v.received_at DESC, r.id
    ),
    chosen AS (
        SELECT k.person_id, k.record_id, k.confidentiality,
               nullif(k.master_id, k.record_id) AS master_id,
               CASE WHEN k.master_id <> k.record_id THEN pix.beside(k.demographics, k.master)
                    ELSE k.demographics END AS demographics,
               CASE WHEN k.inactive THEN false END AS active
        FROM ranked k
    ),
    gone AS (
        DELETE FROM pix.person_served s
        WHERE s.person_id = ANY(persons)
          AND NOT EXISTS (SELECT 1 FROM chosen c WHERE c.person_id = s.person_id)
    ),
    served AS (
        INSERT INTO pix.person_served AS s (person_id, record_id, gender, birth, confidentiality,
                                            master_id, active)
        SELECT c.person_id, c.record_id, c.demographics->>'gender',
               pix.birth_range(c.demographics->>'birthDate'), c.confidentiality,
               c.master_id, c.active
        FROM chosen c
        ON CONFLICT (person_id) DO UPDATE
            SET record_id = excluded.record_id, gender = excluded.gender,
                birth = excluded.birth, confidentiality = excluded.confidentiality,
                master_id = excluded.master_id, active = excluded.active
            WHERE (s.record_id, s.gender, s.birth, s.confidentiality, s.master_id, s.active)
                  IS DISTINCT FROM
                  (excluded.record_id, excluded.gender, excluded.birth, excluded.confidentiality,
                   excluded.master_id, excluded.active)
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

-- The persons a record of a master domain is in, a thousand at a time, and those with a
-- record its Source calls inactive.
DO $$
DECLARE
    after uuid := '00000000-0000-0000-0000-000000000000';
    batch uuid[];
BEGIN
    LOOP
        SELECT array_agg(id ORDER BY id) INTO batch
        FROM (SELECT s.person_id AS id FROM pix.person_served s
              WHERE s.person_id > after AND EXISTS (
                  SELECT 1 FROM pix.link l
                  JOIN pix.source_record r ON r.id = l.record_id
                  JOIN pix.identifier_domain d ON d.id = r.domain_id
                  JOIN pix.source_record_version v
                      ON v.record_id = r.id AND v.version = r.head_version
                  WHERE l.person_id = s.person_id AND upper_inf(l.valid)
                    AND (d.kind = 'master' OR v.demographics->>'active' = 'false'))
              ORDER BY s.person_id LIMIT 1000) AS page;
        EXIT WHEN batch IS NULL;
        PERFORM pix.serve(batch);
        after := batch[array_upper(batch, 1)];
    END LOOP;
END
$$;
