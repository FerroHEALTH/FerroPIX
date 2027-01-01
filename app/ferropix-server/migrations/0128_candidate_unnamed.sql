-- SPDX-FileCopyrightText: Cadasto B.V.
-- SPDX-License-Identifier: BUSL-1.1

-- The open and deferred pairs that wait because no name tells two children apart (#1509), by
-- either record: a join asks of each patient whether such a question is open. The evidence has
-- its conflicts from the fifth byte on, the fourth counts them, and 9 is `unnamed`
-- (src/store/evidence.rs). The third index finds the pairs an own number answered, which are not
-- asked again. No specification governs the review queue: our own design.

CREATE INDEX IF NOT EXISTS candidate_unnamed_first_idx ON pix.candidate (record_a)
    WHERE status IN ('open', 'deferred')
      AND position('\x09'::bytea IN substring(evidence FROM 5 FOR get_byte(evidence, 3))) > 0;

CREATE INDEX IF NOT EXISTS candidate_unnamed_second_idx ON pix.candidate (record_b)
    WHERE status IN ('open', 'deferred')
      AND position('\x09'::bytea IN substring(evidence FROM 5 FOR get_byte(evidence, 3))) > 0;

CREATE INDEX IF NOT EXISTS candidate_own_number_idx ON pix.candidate (record_a, record_b)
    WHERE status = 'withdrawn' AND reason IS NOT NULL;
