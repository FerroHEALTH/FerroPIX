-- SPDX-FileCopyrightText: Cadasto B.V.
-- SPDX-License-Identifier: BUSL-1.1

-- The erasure of a record of a source (#1352, GDPR Art. 17). The history is
-- write-once, and it stays so for every statement but those of pix.erase, which
-- runs as the owner of the schema and sets pix.erasing for its own time. A role
-- that is not the owner gains nothing by setting it.
--
-- An action outlives the record, the person, the pair and the merge it names, so no
-- foreign key ties it to them: each would read the whole trail for every row an
-- erasure deletes, since the trail, which every feed writes, has no index on them.
-- No specification says how an index erases: our own design.

CREATE OR REPLACE FUNCTION pix.refuse_change() RETURNS trigger
    LANGUAGE plpgsql
    SET search_path = pg_catalog
AS $$
BEGIN
    IF TG_LEVEL = 'ROW' AND current_setting('pix.erasing', true) = 'on'
        AND current_user = (SELECT pg_get_userbyid(c.relowner) FROM pg_class c WHERE c.oid = TG_RELID)
    THEN
        IF TG_OP = 'DELETE' THEN
            RETURN OLD;
        END IF;
        RETURN NEW;
    END IF;
    RAISE EXCEPTION 'pix.%: a % is refused, the relation is write-once', TG_TABLE_NAME, lower(TG_OP)
        USING ERRCODE = 'restrict_violation';
END;
$$;

ALTER TABLE pix.steward_action
    DROP CONSTRAINT IF EXISTS steward_action_person_id_fkey,
    DROP CONSTRAINT IF EXISTS steward_action_second_person_id_fkey,
    DROP CONSTRAINT IF EXISTS steward_action_record_id_fkey,
    DROP CONSTRAINT IF EXISTS steward_action_candidate_id_fkey,
    DROP CONSTRAINT IF EXISTS steward_action_merge_id_fkey;

-- A record that is held is not erased (#1360, GDPR Art. 17(3)(e) and 18(1)).
CREATE TABLE pix.record_hold (
    record_id uuid PRIMARY KEY REFERENCES pix.source_record (id),
    case_number text NOT NULL,
    held_by text NOT NULL,
    held_at timestamptz NOT NULL DEFAULT now()
);

-- What was done, without an id of the record or the person (GDPR Art. 5(2)).
CREATE TABLE pix.erasure (
    id uuid PRIMARY KEY DEFAULT uuidv7(),
    at timestamptz NOT NULL DEFAULT now(),
    actor text NOT NULL,
    domain_id uuid NOT NULL REFERENCES pix.identifier_domain (id),
    ground text NOT NULL,
    case_number text NOT NULL,
    records integer NOT NULL,
    persons integer NOT NULL,
    messages integer NOT NULL,
    CONSTRAINT erasure_ground_check CHECK (ground IN ('a', 'b', 'c', 'd', 'e', 'f'))
);

-- Deletes `records` with all that is made of them, and the persons `gone`, whom no
-- other record is left to; `touched` are all the persons the records were ever in.
-- What a link to one of those rests on can come from an erased record, so it loses
-- its evidence and its reason, and the persons that stay are served again.
CREATE OR REPLACE FUNCTION pix.erase(records uuid[], gone uuid[], touched uuid[]) RETURNS void
    LANGUAGE plpgsql
    SECURITY DEFINER
    SET search_path = pg_catalog, pg_temp
    SET pix.erasing = 'on'
AS $$
DECLARE
    stay uuid[] := ARRAY(SELECT t FROM unnest(touched) t WHERE t <> ALL(gone));
    links uuid[];
    merges uuid[];
    pairs uuid[];
BEGIN
    IF EXISTS (SELECT 1 FROM pix.record_hold h WHERE h.record_id = ANY(records)) THEN
        RAISE EXCEPTION 'pix.erase: a record is held' USING ERRCODE = 'restrict_violation';
    END IF;

    links := ARRAY(SELECT l.id FROM pix.link l
                   WHERE l.record_id = ANY(records) OR l.person_id = ANY(gone));
    WITH dropped AS (
        DELETE FROM pix.merge_effect e
        WHERE e.record_id = ANY(records) OR e.replaced_by = ANY(records)
           OR e.from_person = ANY(gone) OR e.link_closed = ANY(links) OR e.link_opened = ANY(links)
        RETURNING e.merge_id
    )
    SELECT coalesce(array_agg(DISTINCT merge_id), '{}') INTO merges FROM dropped;
    -- A merge goes when it took nothing that is left, or joined a person who goes.
    merges := ARRAY(SELECT m.id FROM pix.merge m
                    WHERE m.survivor_id = ANY(gone) OR m.merged_id = ANY(gone)
                       OR (m.id = ANY(merges)
                           AND NOT EXISTS (SELECT 1 FROM pix.merge_effect e WHERE e.merge_id = m.id)));
    DELETE FROM pix.merge_effect WHERE merge_id = ANY(merges);
    DELETE FROM pix.merge WHERE id = ANY(merges);
    UPDATE pix.merge SET reason = NULL, revert_reason = NULL
    WHERE (survivor_id = ANY(touched) OR merged_id = ANY(touched))
      AND (reason IS NOT NULL OR revert_reason IS NOT NULL);

    WITH dropped AS (
        DELETE FROM pix.candidate c
        WHERE c.record_a = ANY(records) OR c.record_b = ANY(records)
        RETURNING c.id
    )
    SELECT coalesce(array_agg(id), '{}') INTO pairs FROM dropped;

    DELETE FROM pix.link WHERE id = ANY(links);
    UPDATE pix.link SET evidence = NULL, reason = NULL
    WHERE person_id = ANY(touched) AND (evidence IS NOT NULL OR reason IS NOT NULL);

    UPDATE pix.steward_action SET
        reason = NULL,
        record_id = CASE WHEN record_id <> ALL(records) THEN record_id END,
        person_id = CASE WHEN person_id <> ALL(gone) THEN person_id END,
        second_person_id = CASE WHEN second_person_id <> ALL(gone) THEN second_person_id END,
        candidate_id = CASE WHEN candidate_id <> ALL(pairs) THEN candidate_id END,
        merge_id = CASE WHEN merge_id <> ALL(merges) THEN merge_id END
    WHERE record_id = ANY(records) OR person_id = ANY(touched) OR second_person_id = ANY(touched)
       OR candidate_id = ANY(pairs) OR merge_id = ANY(merges);

    DELETE FROM pix.shared_number n
    WHERE EXISTS (SELECT 1 FROM pix.carried_identifier c
                  WHERE c.record_id = ANY(records) AND c.domain_id = n.domain_id
                    AND c.identifier_hmac = n.identifier_hmac)
      AND NOT EXISTS (SELECT 1 FROM pix.carried_identifier c
                      WHERE c.record_id <> ALL(records) AND c.domain_id = n.domain_id
                        AND c.identifier_hmac = n.identifier_hmac);
    DELETE FROM pix.identifier_given WHERE record_id = ANY(records);
    DELETE FROM pix.carried_identifier WHERE record_id = ANY(records);
    DELETE FROM pix.record_confidentiality WHERE record_id = ANY(records);
    DELETE FROM pix.record_block WHERE record_id = ANY(records);

    DELETE FROM pix.person_search_key WHERE person_id = ANY(gone);
    DELETE FROM pix.person_served WHERE person_id = ANY(gone);
    PERFORM pix.serve(stay);
    PERFORM pix.touch(stay);

    DELETE FROM pix.source_record_version WHERE record_id = ANY(records);
    DELETE FROM pix.source_record WHERE id = ANY(records);

    UPDATE pix.v2_receipt SET person_id = NULL WHERE person_id = ANY(gone);
    DELETE FROM pix.pseudonym WHERE person_id = ANY(gone);
    DELETE FROM pix.person WHERE id = ANY(gone);
END
$$;

REVOKE ALL ON FUNCTION pix.erase(uuid[], uuid[], uuid[]) FROM PUBLIC;

-- The relations of pix that hold one of `ids`, or a subscription that names one of
-- `numbers`. The columns come from the catalog, so a table made later is read too.
-- Text is not read in the tables that hold a row for each feed: their rows are found
-- by the ids beside it. What is sealed cannot be read here.
CREATE OR REPLACE FUNCTION pix.naming(ids uuid[], numbers text[]) RETURNS SETOF text
    LANGUAGE plpgsql STABLE
    SET search_path = pg_catalog
AS $$
DECLARE
    relation record;
    found boolean;
BEGIN
    FOR relation IN
        SELECT c.relname AS name,
               string_agg(CASE
                   WHEN a.atttypid = 'uuid'::regtype THEN format('t.%I = ANY($1)', a.attname)
                   WHEN a.atttypid = 'uuid[]'::regtype THEN format('t.%I && $1', a.attname)
                   ELSE format('EXISTS (SELECT 1 FROM unnest($1) i
                                        WHERE position(i::text IN t.%I::text) > 0)', a.attname)
               END, ' OR ' ORDER BY a.attnum) AS condition
        FROM pg_class c
        JOIN pg_attribute a ON a.attrelid = c.oid AND a.attnum > 0 AND NOT a.attisdropped
        WHERE c.relnamespace = 'pix'::regnamespace AND c.relkind IN ('r', 'p')
          AND (a.atttypid IN ('uuid'::regtype, 'uuid[]'::regtype)
               OR (a.atttypid IN ('text'::regtype, 'jsonb'::regtype)
                   AND c.relname NOT IN ('source_record', 'source_record_version',
                       'carried_identifier', 'record_block', 'link', 'candidate',
                       'steward_action', 'person_search_key', 'v2_receipt')))
        GROUP BY c.relname ORDER BY c.relname
    LOOP
        EXECUTE format('SELECT EXISTS (SELECT 1 FROM pix.%I t WHERE %s)',
                       relation.name, relation.condition) INTO found USING ids;
        IF found THEN
            RETURN NEXT relation.name;
        END IF;
    END LOOP;
    IF EXISTS (SELECT 1 FROM pix.subscription s, unnest(numbers) n
               WHERE position('|' || n IN s.criteria) > 0
                  OR position(upper('%7C' || n) IN upper(s.criteria)) > 0
                  OR position('|' || n IN s.resource::text) > 0) THEN
        RETURN NEXT 'subscription';
    END IF;
END
$$;
