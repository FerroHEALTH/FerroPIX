-- SPDX-FileCopyrightText: Cadasto B.V.
-- SPDX-License-Identifier: BUSL-1.1

-- The second person of a decision that keeps two apart (#1238). A
-- not-a-match and a deferral concern the persons of both records of a pair,
-- so the row names the first record's person in person_id and the other
-- here, and either person's history and trail find it. Every other action
-- concerns one person at most and leaves it empty. The rows made before this
-- file are written once, so they keep naming their candidate alone. No
-- specification governs the trail: our own design.

ALTER TABLE pix.steward_action
    ADD COLUMN second_person_id uuid REFERENCES pix.person (id);

CREATE INDEX steward_action_second_person_idx
    ON pix.steward_action (second_person_id, at DESC)
    WHERE second_person_id IS NOT NULL;
