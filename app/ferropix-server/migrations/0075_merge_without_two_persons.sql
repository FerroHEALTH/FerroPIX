-- SPDX-FileCopyrightText: Cadasto B.V.
-- SPDX-License-Identifier: BUSL-1.1

-- A merge a Source announced that joined no two persons (#1268): the number
-- it subsumed was in the survivor's person already, or the store never held
-- it. The merge is a row like any other, without a merged person, so a
-- steward can undo it. Its effect names the person the number was in, and
-- for a number the store never held neither a person, a link nor a version.
-- PIXm 3.1.0 §2:3.104.4.2 has no message that takes such a merge back: our
-- own design.

ALTER TABLE pix.merge ALTER COLUMN merged_id DROP NOT NULL;

ALTER TABLE pix.merge_effect
    ALTER COLUMN from_person DROP NOT NULL,
    ALTER COLUMN link_closed DROP NOT NULL,
    DROP CONSTRAINT merge_effect_subsumed_check,
    ADD CONSTRAINT merge_effect_subsumed_check CHECK (
        CASE WHEN link_opened IS NULL
             THEN replaced_by IS NOT NULL
                  AND num_nulls(from_person, link_closed, version_before) IN (0, 3)
             ELSE num_nulls(from_person, link_closed) = 0
                  AND num_nonnulls(replaced_by, version_before) = 0
        END);

-- A refused feed of a merged number names the merge that holds it.
CREATE INDEX merge_effect_record_idx ON pix.merge_effect (record_id);

-- The merges of this kind made before this file: each replaced number that no
-- standing merge holds, with the action that first resolved it since a merge
-- of it was last undone. The survivor is the person the number answers now.
WITH RECURSIVE resolved AS (
    SELECT DISTINCT ON (r.id) r.id AS record_id, r.replaced_by, a.id AS action, a.at, a.actor
    FROM pix.source_record r
    JOIN pix.steward_action a ON a.record_id = r.id AND a.kind = 'resolve-duplicate'
    WHERE NOT r.active AND r.replaced_by IS NOT NULL AND r.removed_at IS NULL
      AND NOT EXISTS (SELECT 1 FROM pix.merge_effect e JOIN pix.merge m ON m.id = e.merge_id
                      WHERE e.record_id = r.id AND e.replaced_by IS NOT NULL
                        AND m.reverted_at IS NULL)
      AND a.at > coalesce((SELECT max(m.reverted_at)
                           FROM pix.merge_effect e JOIN pix.merge m ON m.id = e.merge_id
                           WHERE e.record_id = r.id), '-infinity')
    ORDER BY r.id, a.at, a.id
), chain (record_id, at_record, replaced_by, hops) AS (
    SELECT s.record_id, k.id, k.replaced_by, 1
    FROM resolved s JOIN pix.source_record k ON k.id = s.replaced_by
    UNION ALL
    SELECT c.record_id, k.id, k.replaced_by, c.hops + 1
    FROM chain c JOIN pix.source_record k ON k.id = c.replaced_by
    WHERE c.hops < 64
), made AS MATERIALIZED (
    SELECT uuidv7() AS merge_id, s.*, h.person_id AS survivor_id,
           l.id AS link_closed, l.person_id AS from_person,
           (SELECT max(v.version) - 1 FROM pix.source_record_version v
            WHERE v.record_id = s.record_id AND v.received_at = s.at) AS version_before
    FROM resolved s
    JOIN chain c ON c.record_id = s.record_id AND c.replaced_by IS NULL
    JOIN pix.link h ON h.record_id = c.at_record AND upper_inf(h.valid)
    LEFT JOIN pix.link l ON l.record_id = s.record_id AND l.ended_by_action = s.action
), merges AS (
    INSERT INTO pix.merge (id, survivor_id, merged_id, kind, made_by, made_at, xact)
    SELECT merge_id, survivor_id, NULL, 'source', actor, at, NULL FROM made
    WHERE link_closed IS NULL OR version_before >= 1
)
INSERT INTO pix.merge_effect
    (merge_id, record_id, from_person, link_closed, replaced_by, version_before)
SELECT merge_id, record_id, from_person, link_closed, replaced_by,
       CASE WHEN link_closed IS NOT NULL THEN version_before END
FROM made
WHERE link_closed IS NULL OR version_before >= 1;
