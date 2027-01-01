-- SPDX-FileCopyrightText: Cadasto B.V.
-- SPDX-License-Identifier: BUSL-1.1

-- The open and deferred pairs by their second record (#1509). A feed asks whether a steward is
-- still asked about a record, which can be either of a pair, and the pair index begins with the
-- first. No specification governs the review queue: our own design.

CREATE INDEX candidate_open_second_idx
    ON pix.candidate (record_b) WHERE status IN ('open', 'deferred');
