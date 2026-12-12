-- SPDX-FileCopyrightText: Cadasto B.V.
-- SPDX-License-Identifier: BUSL-1.1

-- The open pair index covers the feed's question (#1021). A revision asks,
-- for every pair it scores, whether the pair's open or deferred candidate
-- already holds its score, grade and evidence, and passes such a pair over.
-- The index named only the two records, so each question read the
-- candidate's heap page, about 26 a revision over a store of a million
-- persons and mostly from outside shared buffers. The candidate now keeps
-- the 32-bit hash of its evidence beside it, generated from the evidence so
-- no writer can leave it behind, and the index carries the status, the
-- score, the grade and the hash, so the question reads the index alone. The
-- hash takes four bytes a row where a SHA-256 digest would take 33. Two
-- evidences that share a hash, a score and a grade leave the candidate as it
-- is; the score and grade it holds are the ones the pair scores to. No
-- specification governs the review queue: our own design.

ALTER TABLE pix.candidate
    ADD COLUMN evidence_hash integer GENERATED ALWAYS AS (hashbytea(evidence)) STORED;

CREATE UNIQUE INDEX candidate_open_pair_covering ON pix.candidate (record_a, record_b)
    INCLUDE (status, score, grade, evidence_hash)
    WHERE status IN ('open', 'deferred');

DROP INDEX pix.candidate_one_open_per_pair;

ALTER INDEX pix.candidate_open_pair_covering RENAME TO candidate_one_open_per_pair;
