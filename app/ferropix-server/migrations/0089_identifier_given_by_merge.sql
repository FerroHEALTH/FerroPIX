-- SPDX-FileCopyrightText: Cadasto B.V.
-- SPDX-License-Identifier: BUSL-1.1

-- Which merges gave a record an identifier its Source did not list (#1321,
-- #1326). After a merge the references to the subsumed identifier are the
-- survivor's (ITI TF-2 §3.8.4.2.3, PIXm 3.1.0 §2:3.104.4.2.3), and an undo has
-- to tell those from the ones the Source stated. NULL is one the Source stated.
-- given_at is when the last of the merges was, in microseconds since 1970, so a
-- list a message states later replaces it and an older one does not. A merge is
-- never deleted. No specification governs how it is kept: our own design.

ALTER TABLE pix.carried_identifier
    ADD COLUMN given_by uuid[],
    ADD COLUMN given_at bigint,
    ADD CONSTRAINT carried_identifier_given_check
        CHECK (cardinality(given_by) > 0 AND (given_at IS NULL OR given_by IS NOT NULL));

CREATE INDEX carried_identifier_given_idx ON pix.carried_identifier USING gin (given_by)
    WHERE given_by IS NOT NULL;
