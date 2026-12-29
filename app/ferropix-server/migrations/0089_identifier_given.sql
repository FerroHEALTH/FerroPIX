-- SPDX-FileCopyrightText: Cadasto B.V.
-- SPDX-License-Identifier: BUSL-1.1

-- Which merges gave a record an identifier its Source did not list (#1321,
-- #1326). After a merge the references to the subsumed identifier are the
-- survivor's (ITI TF-2 §3.8.4.2.3, PIXm 3.1.0 §2:3.104.4.2.3), and an undo has
-- to tell those from the ones the Source stated, which have no row here. A row
-- is of one carried identifier of one version. given_at is when the last of the
-- merges was, in microseconds since 1970, so a list a message states later
-- replaces it and an older one does not. The rows stand beside the carried
-- identifiers, which every feed writes, so a feed that merges nothing pays
-- nothing for them, and for the same reason no foreign key names a table a feed
-- writes: a record, its identifiers and a merge are never deleted. No specification
-- governs how it is kept: our own design.

CREATE TABLE pix.identifier_given (
    carried_id uuid PRIMARY KEY,
    record_id uuid NOT NULL,
    version integer NOT NULL,
    given_by uuid[] NOT NULL,
    given_at bigint,
    CONSTRAINT identifier_given_by_check CHECK (cardinality(given_by) > 0)
);

CREATE INDEX identifier_given_by_idx ON pix.identifier_given USING gin (given_by);

-- The records a surviving record replaced, which the decisions of a steward to
-- keep two patients apart are followed through.
CREATE INDEX merge_effect_replaced_by_idx ON pix.merge_effect (replaced_by)
    WHERE replaced_by IS NOT NULL;
