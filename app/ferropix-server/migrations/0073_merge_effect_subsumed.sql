-- SPDX-FileCopyrightText: Cadasto B.V.
-- SPDX-License-Identifier: BUSL-1.1

-- What a Source's merge took from the person merged (#1267). The Source
-- names one record as the duplicate of another (PIXm 3.1.0 §2:3.104.4.2.3),
-- so that record is subsumed and its link closed with none opened on the
-- survivor. Its row names the record that replaced it and its version from
-- before the merge message, which the undo writes again. No specification
-- governs the undo: our own design.

ALTER TABLE pix.merge_effect
    ALTER COLUMN link_opened DROP NOT NULL,
    ADD COLUMN replaced_by uuid REFERENCES pix.source_record (id),
    ADD COLUMN version_before integer,
    ADD CONSTRAINT merge_effect_subsumed_check
        CHECK (num_nulls(link_opened, replaced_by) = 1
               AND num_nulls(link_opened, version_before) = 1);

-- A refused feed of a merged number names the merge that holds it.
CREATE INDEX merge_effect_record_idx ON pix.merge_effect (record_id);

-- The merges a Source made before this file. A merge, the action that
-- resolved the duplicate and the version its message wrote share the time of
-- their transaction, which tells them from every other.
INSERT INTO pix.merge_effect
    (merge_id, record_id, from_person, link_closed, replaced_by, version_before)
SELECT m.id, r.id, m.merged_id, l.id, r.replaced_by, v.version - 1
FROM pix.merge m
JOIN pix.steward_action a ON a.kind = 'resolve-duplicate' AND a.at = m.made_at
JOIN pix.link l
  ON l.ended_by_action = a.id AND l.record_id = a.record_id AND l.person_id = m.merged_id
JOIN pix.source_record r ON r.id = l.record_id AND r.replaced_by IS NOT NULL
JOIN LATERAL (
    SELECT max(w.version) AS version FROM pix.source_record_version w
    WHERE w.record_id = r.id AND w.received_at = m.made_at
) v ON v.version > 1
WHERE m.kind = 'source'
ON CONFLICT (merge_id, record_id) DO NOTHING;
