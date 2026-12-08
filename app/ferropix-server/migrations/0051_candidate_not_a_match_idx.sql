-- SPDX-FileCopyrightText: Cadasto B.V.
-- SPDX-License-Identifier: BUSL-1.1

-- The pair index of the steward's not-a-match decisions (#1021). A feed asks
-- whether a pair it would queue was held to be two patients, by the pair's
-- two records. The only index that named the status was the queue's
-- (status, score), so the question read every not-a-match row and filtered
-- them by pair, a cost that grew with the decisions a store holds. The
-- partial index answers it with one probe and holds only the decided rows.
-- No specification governs the review queue: our own design.

CREATE INDEX candidate_not_a_match_pair_idx
    ON pix.candidate (record_a, record_b) WHERE status = 'not-a-match';
